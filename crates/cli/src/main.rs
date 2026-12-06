mod agent;
mod mcp;
use axum::{
    extract::{DefaultBodyLimit, Path as UrlPath, State as AppState},
    http::{HeaderMap, StatusCode},
    response::Html,
    routing::{get, post},
    Json, Router,
};
use clap::{Parser, Subcommand};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
};
use tracelens_core::{
    atomic_json, compare, directory, new_id, private_directory, read_trace, valid_id,
};

type Result<T> = std::result::Result<T, String>;
type ApiResult = std::result::Result<Json<Value>, (StatusCode, String)>;

#[derive(Parser)]
#[command(version, about = "Record, review and experiment with PHP execution")]
struct Cli {
    #[arg(long, global = true)]
    dir: Option<PathBuf>,
    #[arg(long, global = true, default_value = "tracelens.json")]
    config: PathBuf,
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Commands,
}
#[derive(Subcommand)]
enum Commands {
    Doctor,
    AgentSetup {
        #[arg(long, default_value = ".")]
        project: PathBuf,
        #[arg(long, default_value = "codex", value_parser = ["codex", "generic"])]
        client: String,
    },
    Scenarios,
    Summary {
        id: String,
    },
    Explain {
        id: String,
        path: String,
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    Mcp,
    List,
    Show {
        id: String,
        #[arg(long)]
        step: Option<usize>,
    },
    History {
        id: String,
        path: String,
    },
    Jump {
        id: String,
        path: String,
        #[arg(long, default_value = "last")]
        to: String,
    },
    Note {
        id: String,
        #[arg(long)]
        event: usize,
        #[arg(long)]
        text: String,
        #[arg(long, default_value = "interpretation")]
        kind: String,
    },
    Action {
        id: String,
        #[arg(long)]
        title: String,
        #[arg(long)]
        input: String,
        #[arg(long)]
        expected: Option<String>,
    },
    Run {
        scenario: String,
        #[arg(long, default_value = "{}")]
        input: String,
        #[arg(long)]
        parent: Option<String>,
    },
    Compare {
        left: String,
        right: String,
    },
    Open {
        id: String,
        #[arg(long, default_value_t = 9177)]
        port: u16,
    },
    Serve {
        #[arg(long, default_value_t = 9177)]
        port: u16,
    },
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Scenario {
    program: String,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    inputs: BTreeMap<String, Input>,
    #[serde(default = "timeout_default")]
    timeout_seconds: u64,
}
fn timeout_default() -> u64 {
    60
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Input {
    #[serde(rename = "type")]
    kind: String,
    default: Value,
    min: Option<i64>,
    max: Option<i64>,
}
#[derive(Clone, Default, Deserialize)]
struct Config {
    #[serde(default)]
    runtime: String,
    #[serde(default = "default_service")]
    service: String,
    #[serde(default = "default_container_root")]
    container_root: String,
    #[serde(default)]
    scenarios: BTreeMap<String, Scenario>,
}

fn default_service() -> String {
    "laravel.test".into()
}
fn default_container_root() -> String {
    "/var/www/html".into()
}

#[derive(Clone)]
struct Server {
    dir: PathBuf,
    config: PathBuf,
    token: String,
    port: u16,
    runner: Arc<tokio::sync::Semaphore>,
}

#[derive(Deserialize, Serialize)]
struct Note {
    event: usize,
    text: String,
    kind: String,
}
#[derive(Deserialize, Serialize)]
struct Action {
    title: String,
    input: Value,
    expected: Option<Value>,
}

fn private_log(path: &Path) -> Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.create(true).truncate(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(path).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o600))
            .map_err(|e| e.to_string())?;
    }
    Ok(file)
}

fn parse_json(text: &str) -> Result<Value> {
    serde_json::from_str(text).map_err(|e| format!("Invalid JSON: {e}"))
}
fn config(path: &Path) -> Result<Config> {
    serde_json::from_slice(&fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?)
        .map_err(|e| e.to_string())
}
fn files(dir: &Path, suffix: &str) -> Vec<PathBuf> {
    let mut paths: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|p| {
            p.is_file()
                && p.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .ends_with(suffix)
        })
        .collect();
    paths.sort();
    paths
}
fn list(dir: &Path) -> Value {
    Value::Array(files(dir, ".json").iter().filter_map(|path| {
        let id = path.file_stem()?.to_str()?;
        let trace = read_trace(dir, id).ok()?;
        Some(json!({"id":trace.id,"label":trace.label,"status":trace.status,"events":trace.events.len(),"scenario":trace.scenario,"parent":trace.parent}))
    }).rev().collect())
}
fn attachments(dir: &Path, id: &str, kind: &str) -> Vec<Value> {
    files(&dir.join(format!("{id}.{kind}")), ".json")
        .iter()
        .filter_map(|p| {
            let mut value: Value = serde_json::from_slice(&fs::read(p).ok()?).ok()?;
            value["id"] = json!(p.file_stem()?.to_str()?);
            Some(value)
        })
        .collect()
}
fn add_note(dir: &Path, id: &str, note: Note) -> Result<Value> {
    let trace = read_trace(dir, id)?;
    if note.event >= trace.events.len() {
        return Err("Event does not exist".into());
    }
    if !["observation", "interpretation"].contains(&note.kind.as_str()) {
        return Err("Kind must be observation or interpretation".into());
    }
    if note.text.len() > 20000 || note.text.trim().is_empty() {
        return Err("Note must contain 1–20000 bytes".into());
    }
    let note_id = new_id();
    atomic_json(&dir.join(format!("{id}.notes/{note_id}.json")), &note)?;
    Ok(json!({"id":note_id}))
}
fn add_action(dir: &Path, config_path: &Path, id: &str, action: Action) -> Result<Value> {
    let trace = read_trace(dir, id)?;
    let name = trace.scenario.ok_or("Trace has no registered scenario")?;
    let configuration = config(config_path)?;
    let scenario = configuration
        .scenarios
        .get(&name)
        .ok_or("Scenario is not registered")?;
    validated_input(scenario, &action.input)?;
    if action.title.trim().is_empty() || action.title.len() > 200 {
        return Err("Action title must contain 1–200 bytes".into());
    }
    let action_id = new_id();
    atomic_json(&dir.join(format!("{id}.actions/{action_id}.json")), &action)?;
    Ok(json!({"id":action_id}))
}
fn validated_input(scenario: &Scenario, input: &Value) -> Result<Value> {
    let supplied = input.as_object().ok_or("Inputs must be a JSON object")?;
    for name in supplied.keys() {
        if !scenario.inputs.contains_key(name) {
            return Err(format!("Unknown input {name}"));
        }
    }
    let mut result = serde_json::Map::new();
    for (name, field) in &scenario.inputs {
        let value = supplied.get(name).unwrap_or(&field.default);
        let valid = match field.kind.as_str() {
            "integer" => value.as_i64().is_some_and(|v| {
                field.min.is_none_or(|m| v >= m) && field.max.is_none_or(|m| v <= m)
            }),
            "string" => value.is_string(),
            "boolean" => value.is_boolean(),
            _ => return Err(format!("Unsupported input type {}", field.kind)),
        };
        if !valid {
            return Err(format!("Invalid value for {name}"));
        }
        result.insert(name.clone(), value.clone());
    }
    Ok(Value::Object(result))
}
fn redact(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for (key, value) in map {
                let lower = key.to_ascii_lowercase();
                let extra = std::env::var("TRACELENS_REDACT").unwrap_or_default();
                if [
                    "password",
                    "passwd",
                    "secret",
                    "token",
                    "authorization",
                    "cookie",
                    "api_key",
                ]
                .iter()
                .any(|k| lower.contains(k))
                    || extra
                        .split(',')
                        .filter(|v| !v.is_empty())
                        .any(|k| lower.contains(k))
                {
                    *value = json!({"type":"redacted"});
                } else {
                    redact(value);
                }
            }
        }
        Value::Array(values) => {
            for value in values {
                redact(value);
            }
        }
        _ => {}
    }
}

async fn run(
    dir: &Path,
    config_path: &Path,
    name: &str,
    input: Value,
    parent: Option<String>,
) -> Result<Value> {
    let configuration = config(config_path)?;
    let scenario = configuration
        .scenarios
        .get(name)
        .ok_or("Scenario is not registered")?;
    let input = validated_input(scenario, &input)?;
    if let Some(id) = &parent {
        let parent_trace = read_trace(dir, id)?;
        if parent_trace.scenario.as_deref() != Some(name) {
            return Err("Parent uses another scenario".into());
        }
    }
    private_directory(dir)?;
    let absolute_dir = fs::canonicalize(dir).map_err(|e| e.to_string())?;
    let run_dir = absolute_dir.join(format!(".run-{}", new_id()));
    fs::create_dir(&run_dir).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&run_dir, fs::Permissions::from_mode(0o700))
            .map_err(|e| e.to_string())?;
    }
    let result_file = run_dir.join("result.json");
    let database = run_dir.join("database.sqlite");
    fs::write(&database, []).map_err(|e| e.to_string())?;
    let log_file = private_log(&run_dir.join("output.log"))?;
    let project = fs::canonicalize(
        config_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new(".")),
    )
    .map_err(|e| e.to_string())?;
    let container_path = |path: &Path| -> Result<String> {
        if configuration.runtime == "sail" {
            let relative = path
                .strip_prefix(&project)
                .map_err(|_| "Sail trace storage must be inside the project")?;
            Ok(format!(
                "{}/{}",
                configuration.container_root.trim_end_matches('/'),
                relative.display()
            ))
        } else {
            Ok(path.display().to_string())
        }
    };
    let environment = BTreeMap::from([
        ("TRACELENS_DIR", container_path(&absolute_dir)?),
        ("TRACELENS_INPUT", input.to_string()),
        ("TRACELENS_RESULT_FILE", container_path(&result_file)?),
        ("TRACELENS_SCENARIO", name.to_string()),
        ("TRACELENS_PARENT", parent.clone().unwrap_or_default()),
        ("TRACELENS_RUN_DIR", container_path(&run_dir)?),
        ("APP_ENV", "testing".into()),
        ("DB_CONNECTION", "sqlite".into()),
        ("DB_DATABASE", container_path(&database)?),
        ("DB_URL", String::new()),
        ("DATABASE_URL", String::new()),
        ("CACHE_STORE", "array".into()),
        ("SESSION_DRIVER", "array".into()),
        ("QUEUE_CONNECTION", "sync".into()),
        ("MAIL_MAILER", "array".into()),
    ]);
    let mut command = if configuration.runtime == "sail" {
        let mut command = tokio::process::Command::new("docker");
        command.args(["compose", "exec", "-T"]);
        for (key, value) in &environment {
            command.args(["-e", &format!("{key}={value}")]);
        }
        command
            .arg(&configuration.service)
            .arg("timeout")
            .arg(format!("{}s", scenario.timeout_seconds.clamp(1, 600)))
            .arg(&scenario.program)
            .args(&scenario.args);
        command
    } else {
        let mut command = tokio::process::Command::new(&scenario.program);
        command.args(&scenario.args).envs(&environment);
        command
    };
    command
        .current_dir(&project)
        .stdin(Stdio::null())
        .stdout(log_file.try_clone().map_err(|e| e.to_string())?)
        .stderr(log_file)
        .kill_on_drop(true);
    let status = match tokio::time::timeout(
        std::time::Duration::from_secs(scenario.timeout_seconds.clamp(1, 600)),
        command.status(),
    )
    .await
    {
        Ok(status) => status.map_err(|e| e.to_string()),
        Err(_) => Err("Scenario timed out".into()),
    };
    let result = (|| {
        if !status?.success() {
            return Err(format!(
                "Scenario failed; inspect {}",
                run_dir.join("output.log").display()
            ));
        }
        let result_bytes =
            fs::read(&result_file).map_err(|_| "Scenario did not write TRACELENS_RESULT_FILE")?;
        let envelope: Value = serde_json::from_slice(&result_bytes).map_err(|e| e.to_string())?;
        let id = envelope["trace_id"]
            .as_str()
            .ok_or("Scenario did not return trace_id")?;
        let mut trace = read_trace(&absolute_dir, id)?;
        if trace.scenario.as_deref() != Some(name)
            || trace.parent.as_deref().filter(|s| !s.is_empty()) != parent.as_deref()
        {
            return Err("Scenario returned a trace from another run".into());
        }
        trace.parent = parent.clone();
        trace.input = input;
        trace.result = envelope["result"].clone();
        redact(&mut trace.input);
        redact(&mut trace.result);
        atomic_json(&absolute_dir.join(format!("{id}.json")), &trace)?;
        if let Some(parent_id) = &parent {
            for path in files(&absolute_dir.join(format!("{parent_id}.actions")), ".json") {
                if let Some(filename) = path.file_name() {
                    let action: Action =
                        serde_json::from_slice(&fs::read(&path).map_err(|e| e.to_string())?)
                            .map_err(|e| e.to_string())?;
                    atomic_json(
                        &absolute_dir.join(format!("{id}.actions")).join(filename),
                        &action,
                    )?;
                }
            }
        }
        let comparison = parent
            .as_ref()
            .map(|p| read_trace(&absolute_dir, p).map(|base| compare(&base, &trace)))
            .transpose()?;
        Ok(json!({"id":id,"status":trace.status,"result":trace.result,"comparison":comparison}))
    })();
    if result.is_ok() {
        let _ = fs::remove_dir_all(&run_dir);
    }
    result
}

fn authorized(
    headers: &HeaderMap,
    state: &Server,
) -> std::result::Result<(), (StatusCode, String)> {
    let bearer = format!("Bearer {}", state.token);
    if headers.get("authorization").and_then(|v| v.to_str().ok()) != Some(bearer.as_str()) {
        return Err((
            StatusCode::UNAUTHORIZED,
            "Missing local session token".into(),
        ));
    }
    let allowed = [
        format!("http://127.0.0.1:{}", state.port),
        format!("http://localhost:{}", state.port),
    ];
    if let Some(origin) = headers.get("origin") {
        if !allowed
            .iter()
            .any(|v| Some(v.as_str()) == origin.to_str().ok())
        {
            return Err((StatusCode::FORBIDDEN, "Origin is not allowed".into()));
        }
    }
    Ok(())
}
fn api_error(error: String) -> (StatusCode, String) {
    (StatusCode::BAD_REQUEST, error)
}
async fn api_list(AppState(state): AppState<Server>, headers: HeaderMap) -> ApiResult {
    authorized(&headers, &state)?;
    Ok(Json(list(&state.dir)))
}
async fn api_trace(
    AppState(state): AppState<Server>,
    headers: HeaderMap,
    UrlPath(id): UrlPath<String>,
) -> ApiResult {
    authorized(&headers, &state)?;
    let trace = read_trace(&state.dir, &id).map_err(api_error)?;
    let configuration = config(&state.config).unwrap_or_default();
    let project = state
        .config
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let changed_sources: Vec<_> = trace
        .sources
        .iter()
        .filter(|(path, original)| {
            let local = if configuration.runtime == "sail" {
                Path::new(path)
                    .strip_prefix(&configuration.container_root)
                    .map(|p| project.join(p))
                    .unwrap_or_else(|_| PathBuf::from(path))
            } else {
                PathBuf::from(path)
            };
            fs::read_to_string(local).ok().as_ref() != Some(original)
        })
        .map(|(path, _)| path)
        .collect();
    Ok(Json(
        json!({"trace":trace,"notes":attachments(&state.dir,&id,"notes"),"actions":attachments(&state.dir,&id,"actions"),"changed_sources":changed_sources}),
    ))
}
async fn api_note(
    AppState(state): AppState<Server>,
    headers: HeaderMap,
    UrlPath(id): UrlPath<String>,
    Json(note): Json<Note>,
) -> ApiResult {
    authorized(&headers, &state)?;
    add_note(&state.dir, &id, note).map(Json).map_err(api_error)
}
#[derive(Deserialize)]
struct Experiment {
    action: Option<String>,
    input: Value,
}
async fn api_run(
    AppState(state): AppState<Server>,
    headers: HeaderMap,
    UrlPath(id): UrlPath<String>,
    Json(experiment): Json<Experiment>,
) -> ApiResult {
    authorized(&headers, &state)?;
    let _permit = state
        .runner
        .clone()
        .try_acquire_owned()
        .map_err(|_| (StatusCode::CONFLICT, "Another scenario is running".into()))?;
    let trace = read_trace(&state.dir, &id).map_err(api_error)?;
    let name = trace
        .scenario
        .ok_or_else(|| api_error("Trace has no scenario".into()))?;
    let mut expected = None;
    if let Some(action_id) = &experiment.action {
        if !valid_id(action_id) {
            return Err(api_error("Invalid action".into()));
        }
        let action: Action = serde_json::from_slice(
            &fs::read(state.dir.join(format!("{id}.actions/{action_id}.json")))
                .map_err(|e| api_error(e.to_string()))?,
        )
        .map_err(|e| api_error(e.to_string()))?;
        if action.input == experiment.input {
            expected = action.expected;
        }
    }
    let mut result = run(&state.dir, &state.config, &name, experiment.input, Some(id))
        .await
        .map_err(api_error)?;
    result["expected"] = json!(expected);
    result["expectation_met"] = expected
        .map(|v| json!(v == result["result"]))
        .unwrap_or(Value::Null);
    Ok(Json(result))
}
async fn api_compare(
    AppState(state): AppState<Server>,
    headers: HeaderMap,
    UrlPath((left, right)): UrlPath<(String, String)>,
) -> ApiResult {
    authorized(&headers, &state)?;
    let left = read_trace(&state.dir, &left).map_err(api_error)?;
    let right = read_trace(&state.dir, &right).map_err(api_error)?;
    Ok(Json(compare(&left, &right)))
}

async fn serve(dir: PathBuf, config: PathBuf, port: u16) -> Result<()> {
    let mut random = [0u8; 32];
    fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut random))
        .map_err(|e| e.to_string())?;
    let saved: Option<Value> = fs::read(dir.join("server.json"))
        .ok()
        .and_then(|v| serde_json::from_slice(&v).ok());
    let token = saved
        .as_ref()
        .and_then(|v| v["token"].as_str())
        .filter(|s| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit()))
        .map(str::to_owned)
        .unwrap_or_else(|| random.iter().map(|b| format!("{b:02x}")).collect());
    let state = Server {
        dir: dir.clone(),
        config,
        token: token.clone(),
        port,
        runner: Arc::new(tokio::sync::Semaphore::new(1)),
    };
    let app = Router::new()
        .route(
            "/",
            get(|| async { Html(include_str!("../../../web/index.html")) }),
        )
        .route(
            "/app.js",
            get(|| async {
                (
                    [(axum::http::header::CONTENT_TYPE, "text/javascript")],
                    include_str!("../../../web/app.js"),
                )
            }),
        )
        .route(
            "/style.css",
            get(|| async {
                (
                    [(axum::http::header::CONTENT_TYPE, "text/css")],
                    include_str!("../../../web/style.css"),
                )
            }),
        )
        .route("/api/traces", get(api_list))
        .route("/api/traces/{id}", get(api_trace))
        .route("/api/traces/{id}/notes", post(api_note))
        .route("/api/traces/{id}/run", post(api_run))
        .route("/api/compare/{left}/{right}", get(api_compare))
        .layer(DefaultBodyLimit::max(64 * 1024))
        .with_state(state);
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
        .await
        .map_err(|e| e.to_string())?;
    atomic_json(
        &dir.join("server.json"),
        &json!({"port":port,"token":token,"pid":std::process::id()}),
    )?;
    println!("http://127.0.0.1:{port}/#token={token}");
    axum::serve(listener, app).await.map_err(|e| e.to_string())
}
async fn open(dir: &Path, config: &Path, id: &str, port: u16) -> Result<Value> {
    read_trace(dir, id)?;
    let server_path = dir.join("server.json");
    let mut server: Option<Value> = fs::read(&server_path)
        .ok()
        .and_then(|v| serde_json::from_slice(&v).ok());
    // A small authenticated request verifies that saved server metadata still belongs to a live instance.
    fn live(server: &Value) -> bool {
        use std::io::Write;
        let Some(port) = server["port"].as_u64() else {
            return false;
        };
        let Some(token) = server["token"].as_str() else {
            return false;
        };
        let Ok(mut stream) = std::net::TcpStream::connect_timeout(
            &format!("127.0.0.1:{port}").parse().unwrap(),
            std::time::Duration::from_millis(300),
        ) else {
            return false;
        };
        let _ = stream.set_read_timeout(Some(std::time::Duration::from_millis(300)));
        let request = format!("GET /api/traces HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n");
        if stream.write_all(request.as_bytes()).is_err() {
            return false;
        }
        let mut response = [0u8; 64];
        stream
            .read(&mut response)
            .ok()
            .is_some_and(|n| String::from_utf8_lossy(&response[..n]).starts_with("HTTP/1.1 200"))
    }
    if !server.as_ref().is_some_and(live) {
        private_directory(dir)?;
        let log = private_log(&dir.join("server.log"))?;
        let mut command =
            std::process::Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
        command
            .arg("--dir")
            .arg(dir)
            .arg("--config")
            .arg(config)
            .arg("serve")
            .arg("--port")
            .arg(port.to_string())
            .stdin(Stdio::null())
            .stdout(log.try_clone().map_err(|e| e.to_string())?)
            .stderr(log);
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        let mut child = command.spawn().map_err(|e| e.to_string())?;
        server = None;
        for _ in 0..50 {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            if child.try_wait().map_err(|e| e.to_string())?.is_some() {
                return Err("Viewer exited; inspect server.log".into());
            }
            let candidate: Option<Value> = fs::read(&server_path)
                .ok()
                .and_then(|v| serde_json::from_slice(&v).ok());
            if candidate.as_ref().is_some_and(live) {
                server = candidate;
                break;
            }
        }
    }
    let server = server.ok_or("Viewer did not become ready")?;
    Ok(
        json!({"url":format!("http://127.0.0.1:{}/#trace={id}&token={}",server["port"],server["token"].as_str().unwrap_or(""))}),
    )
}

fn summary(trace: &tracelens_core::Trace) -> Value {
    let mut changed: Vec<_> = trace
        .history
        .iter()
        .filter_map(|(path, entry)| {
            entry
                .last
                .map(|event| json!({"path":path,"last_event":event,"writes":entry.events.len()}))
        })
        .collect();
    changed.sort_by(|a, b| b["writes"].as_u64().cmp(&a["writes"].as_u64()));
    changed.truncate(50);
    let branches: Vec<_> = trace.events.iter().filter(|event| event.location.branch)
        .take(30).map(|event| json!({"event":event.id,"file":event.location.file,"line":event.location.line,
            "function":event.location.function,"next":event.next.as_ref().map(|next|json!({"file":next.file,"line":next.line,"offset":next.offset}))})).collect();
    json!({"id":trace.id,"label":trace.label,"status":trace.status,"warnings":trace.warnings,
        "scenario":trace.scenario,"input":trace.input,"result":trace.result,"events":trace.events.len(),
        "changed_fields":changed,"branch_events":branches,
        "truncated_summary":trace.history.len()>50 || trace.events.iter().filter(|event|event.location.branch).count()>30})
}

fn explain(trace: &tracelens_core::Trace, path: &str, limit: usize) -> Result<Value> {
    let history = trace.history.get(path).ok_or("Path was not captured")?;
    let total = history.events.len();
    let recent: Vec<_> = history.events.iter().rev().take(limit.min(100)).rev().filter_map(|id|trace.events.get(*id))
        .map(|event| json!({"event":event.id,"location":event.location,"before":event.changes.iter().find(|c|c.path==path).and_then(|c|c.before.as_ref()),
            "after":event.changes.iter().find(|c|c.path==path).and_then(|c|c.after.as_ref()),"stack":event.stack})).collect();
    let last_event = history.last.and_then(|id| trace.events.get(id));
    let preceding_branch = last_event
        .and_then(|write| {
            trace.events[..write.id].iter().rev().find(|event| {
                event.location.branch
                    && event
                        .stack
                        .iter()
                        .any(|frame| write.stack.iter().any(|other| frame.frame == other.frame))
            })
        })
        .map(|event| json!({"event":event.id,"location":event.location,"next":event.next}));
    let source = last_event.and_then(|event|trace.sources.get(&event.location.file).map(|text|(event,text)))
        .map(|(event,text)| {
            let lines: Vec<_> = text.lines().collect();
            let start = event.location.line.saturating_sub(3) as usize;
            let end = (event.location.line as usize + 2).min(lines.len());
            json!({"file":event.location.file,"start_line":start+1,"text":lines.get(start..end).unwrap_or(&[]).join("\n")})
        });
    Ok(
        json!({"trace_id":trace.id,"path":path,"current_value":trace.final_state.get(path),
        "existed_at_start":history.existed_at_start,"created_event":history.created,
        "last_event":history.last,"total_changes":total,"changes":recent,
        "preceding_observed_branch":preceding_branch,"last_write_source":source,
        "interpretation":"The preceding branch is temporal context, not proven causal dependence."}),
    )
}

async fn execute(cli: Cli) -> Result<Value> {
    let dir = cli.dir.unwrap_or_else(directory);
    match cli.command {
        Commands::Doctor => {
            let output = std::process::Command::new("php").args(["-r", "echo json_encode(['php'=>PHP_VERSION,'nts'=>!PHP_ZTS,'extension'=>extension_loaded('tracelens'),'opcache_cli'=>ini_get('opcache.enable_cli'),'opcache'=>ini_get('opcache.enable'),'jit'=>ini_get('opcache.jit')]);"]).output().map_err(|e|e.to_string())?;
            let mut info = parse_json(&String::from_utf8_lossy(&output.stdout))?;
            let probe = dir.join(format!(".probe-{}", new_id()));
            let writable = fs::create_dir_all(&dir)
                .and_then(|_| fs::write(&probe, []))
                .is_ok();
            let _ = fs::remove_file(probe);
            info["writable"] = json!(writable);
            info["target_php"] = json!("8.4 NTS");
            info["ready"] = json!(
                writable
                    && info["extension"] == true
                    && info["nts"] == true
                    && info["php"].as_str().is_some_and(|v| v.starts_with("8.4."))
                    && info["opcache"] == "0"
            );
            Ok(info)
        }
        Commands::AgentSetup { project, client } => agent::setup(&project, &client),
        Commands::List => Ok(list(&dir)),
        Commands::Scenarios => {
            let configuration = config(&cli.config)?;
            Ok(
                json!({"scenarios":configuration.scenarios.iter().map(|(name,scenario)|json!({"name":name,"inputs":scenario.inputs})).collect::<Vec<_>>()}),
            )
        }
        Commands::Summary { id } => Ok(summary(&read_trace(&dir, &id)?)),
        Commands::Explain { id, path, limit } => explain(&read_trace(&dir, &id)?, &path, limit),
        Commands::Mcp => unreachable!("handled by main"),
        Commands::Show { id, step } => {
            let trace = read_trace(&dir, &id)?;
            if let Some(index) = step {
                serde_json::to_value(trace.events.get(index).ok_or("Event does not exist")?)
                    .map_err(|e| e.to_string())
            } else {
                serde_json::to_value(trace).map_err(|e| e.to_string())
            }
        }
        Commands::History { id, path } => {
            let trace = read_trace(&dir, &id)?;
            let history = trace.history.get(&path).ok_or("Path was not captured")?;
            Ok(
                json!({"path":path,"history":history,"events":history.events.iter().map(|i|&trace.events[*i]).collect::<Vec<_>>()}),
            )
        }
        Commands::Jump { id, path, to } => {
            let trace = read_trace(&dir, &id)?;
            let history = trace.history.get(&path).ok_or("Path was not captured")?;
            let event = match to.as_str() {
                "last" => history.last,
                "created" => history.created,
                _ => return Err("--to must be last or created".into()),
            };
            Ok(
                json!({"event":event.map(|i|&trace.events[i]),"existed_at_start":history.existed_at_start}),
            )
        }
        Commands::Note {
            id,
            event,
            text,
            kind,
        } => add_note(&dir, &id, Note { event, text, kind }),
        Commands::Action {
            id,
            title,
            input,
            expected,
        } => add_action(
            &dir,
            &cli.config,
            &id,
            Action {
                title,
                input: parse_json(&input)?,
                expected: expected.map(|s| parse_json(&s)).transpose()?,
            },
        ),
        Commands::Run {
            scenario,
            input,
            parent,
        } => run(&dir, &cli.config, &scenario, parse_json(&input)?, parent).await,
        Commands::Compare { left, right } => Ok(compare(
            &read_trace(&dir, &left)?,
            &read_trace(&dir, &right)?,
        )),
        Commands::Open { id, port } => open(&dir, &cli.config, &id, port).await,
        Commands::Serve { port } => {
            serve(dir, cli.config, port).await?;
            Ok(Value::Null)
        }
    }
}
#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    if matches!(&cli.command, Commands::Mcp) {
        if let Err(error) = mcp::serve(cli.dir.unwrap_or_else(directory), cli.config).await {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    match execute(cli).await {
        Ok(value) => println!("{}", serde_json::to_string_pretty(&value).unwrap()),
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    }
}
