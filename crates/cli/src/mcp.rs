use super::*;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

fn tool(
    name: &str,
    description: &str,
    properties: Value,
    required: &[&str],
    read_only: bool,
) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": {"type":"object","properties":properties,"required":required,"additionalProperties":false},
        "annotations": {"readOnlyHint":read_only,"destructiveHint":false,"openWorldHint":false}
    })
}

fn tools() -> Vec<Value> {
    let id = json!({"type":"string","description":"Trace ID"});
    let path =
        json!({"type":"string","description":"Exact state path from get_summary or get_event"});
    vec![
        tool("list_traces", "List recorded PHP executions and their IDs.", json!({}), &[], true),
        tool("list_scenarios", "List registered repeatable scenarios and typed inputs.", json!({}), &[], true),
        tool("get_summary", "Get a compact trace summary with changed paths and observed branches.", json!({"id":id}), &["id"], true),
        tool("explain_value", "Get observed writes, call stacks, last source snippet, and the preceding branch for a value. Temporal proximity does not prove causation.", json!({"id":id,"path":path,"limit":{"type":"integer","minimum":1,"maximum":100}}), &["id","path"], true),
        tool("get_event", "Inspect one event, its diff, source location and call stack.", json!({"id":id,"event":{"type":"integer","minimum":0}}), &["id","event"], true),
        tool("compare_runs", "Compare two runs and find the first observed value and branch divergences.", json!({"left":id,"right":id}), &["left","right"], true),
        tool("run_scenario", "Run a registered scenario with validated inputs in a fresh test process.", json!({"scenario":{"type":"string"},"input":{"type":"object"},"parent":id}), &["scenario","input"], false),
        tool("add_note", "Attach an agent observation or interpretation to a recorded event.", json!({"id":id,"event":{"type":"integer","minimum":0},"text":{"type":"string"},"kind":{"type":"string","enum":["observation","interpretation"]}}), &["id","event","text","kind"], false),
        tool("save_experiment", "Add an editable experiment button to a trace with a registered scenario.", json!({"id":id,"title":{"type":"string"},"input":{"type":"object"},"expected":{}}), &["id","title","input"], false),
        tool("get_review_link", "Start or reuse the local viewer and return a link to this trace.", json!({"id":id,"port":{"type":"integer","minimum":1,"maximum":65535}}), &["id"], false),
    ]
}

fn required_string<'a>(args: &'a Value, key: &str) -> Result<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("{key} must be a non-empty string"))
}

fn required_index(args: &Value, key: &str) -> Result<usize> {
    args.get(key)
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .ok_or_else(|| format!("{key} must be a non-negative integer"))
}

fn optional_index(args: &Value, key: &str, default: usize) -> Result<usize> {
    if args.get(key).is_none() {
        Ok(default)
    } else {
        required_index(args, key)
    }
}

fn only(args: &Value, keys: &[&str]) -> Result<()> {
    let object = args.as_object().ok_or("arguments must be an object")?;
    if let Some(key) = object.keys().find(|key| !keys.contains(&key.as_str())) {
        return Err(format!("Unknown argument {key}"));
    }
    Ok(())
}

async fn call(name: &str, args: &Value, dir: &Path, config_path: &Path) -> Result<Value> {
    match name {
        "list_traces" => {
            only(args, &[])?;
            Ok(json!({"traces":list(dir)}))
        }
        "list_scenarios" => {
            only(args, &[])?;
            let configuration = config(config_path)?;
            Ok(
                json!({"scenarios":configuration.scenarios.iter().map(|(name,scenario)|json!({"name":name,"inputs":scenario.inputs})).collect::<Vec<_>>()}),
            )
        }
        "get_summary" => {
            only(args, &["id"])?;
            Ok(summary(&read_trace(dir, required_string(args, "id")?)?))
        }
        "explain_value" => {
            only(args, &["id", "path", "limit"])?;
            let trace = read_trace(dir, required_string(args, "id")?)?;
            explain(
                &trace,
                required_string(args, "path")?,
                optional_index(args, "limit", 20)?,
            )
        }
        "get_event" => {
            only(args, &["id", "event"])?;
            let trace = read_trace(dir, required_string(args, "id")?)?;
            let event = trace
                .events
                .get(required_index(args, "event")?)
                .ok_or("Event does not exist")?;
            let snippet=trace.sources.get(&event.location.file).map(|source| {
                let lines:Vec<_>=source.lines().collect();
                let start=event.location.line.saturating_sub(3) as usize;
                let end=(event.location.line as usize+2).min(lines.len());
                json!({"file":event.location.file,"start_line":start+1,"text":lines.get(start..end).unwrap_or(&[]).join("\n")})
            });
            Ok(json!({"event":event,"source":snippet}))
        }
        "compare_runs" => {
            only(args, &["left", "right"])?;
            Ok(compare(
                &read_trace(dir, required_string(args, "left")?)?,
                &read_trace(dir, required_string(args, "right")?)?,
            ))
        }
        "run_scenario" => {
            only(args, &["scenario", "input", "parent"])?;
            let input = args
                .get("input")
                .filter(|v| v.is_object())
                .ok_or("input must be an object")?
                .clone();
            let parent = args
                .get("parent")
                .map(|_| required_string(args, "parent").map(str::to_owned))
                .transpose()?;
            run(
                dir,
                config_path,
                required_string(args, "scenario")?,
                input,
                parent,
            )
            .await
        }
        "add_note" => {
            only(args, &["id", "event", "text", "kind"])?;
            add_note(
                dir,
                required_string(args, "id")?,
                Note {
                    event: required_index(args, "event")?,
                    text: required_string(args, "text")?.to_owned(),
                    kind: required_string(args, "kind")?.to_owned(),
                },
            )
        }
        "save_experiment" => {
            only(args, &["id", "title", "input", "expected"])?;
            let input = args
                .get("input")
                .filter(|v| v.is_object())
                .ok_or("input must be an object")?
                .clone();
            add_action(
                dir,
                config_path,
                required_string(args, "id")?,
                Action {
                    title: required_string(args, "title")?.to_owned(),
                    input,
                    expected: args.get("expected").cloned(),
                },
            )
        }
        "get_review_link" => {
            only(args, &["id", "port"])?;
            let port = optional_index(args, "port", 9177)?;
            let port = u16::try_from(port).map_err(|_| "port must be 1–65535")?;
            if port == 0 {
                return Err("port must be 1–65535".into());
            }
            open(dir, config_path, required_string(args, "id")?, port).await
        }
        _ => Err(format!("Unknown tool {name}")),
    }
}

fn response(id: Value, result: Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"result":result})
}
fn error(id: Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

pub(super) async fn serve(dir: PathBuf, config_path: PathBuf) -> Result<Value> {
    let stdin = BufReader::new(tokio::io::stdin());
    let mut lines = stdin.lines();
    let mut stdout = tokio::io::stdout();
    let mut initialized = false;
    while let Some(line) = lines.next_line().await.map_err(|e| e.to_string())? {
        if line.len() > 1024 * 1024 {
            let reply = error(Value::Null, -32600, "Request exceeds 1 MiB");
            stdout
                .write_all(format!("{reply}\n").as_bytes())
                .await
                .map_err(|e| e.to_string())?;
            continue;
        }
        let request: Value = match serde_json::from_str(&line) {
            Ok(value) => value,
            Err(_) => {
                let reply = error(Value::Null, -32700, "Invalid JSON");
                stdout
                    .write_all(format!("{reply}\n").as_bytes())
                    .await
                    .map_err(|e| e.to_string())?;
                continue;
            }
        };
        let Some(method) = request.get("method").and_then(Value::as_str) else {
            let reply = error(
                request.get("id").cloned().unwrap_or(Value::Null),
                -32600,
                "Missing method",
            );
            stdout
                .write_all(format!("{reply}\n").as_bytes())
                .await
                .map_err(|e| e.to_string())?;
            continue;
        };
        if request.get("id").is_none() {
            continue;
        }
        let id = request["id"].clone();
        let reply = match method {
            "initialize" => {
                initialized = true;
                response(
                    id,
                    json!({"protocolVersion":"2025-11-25","capabilities":{"tools":{},"resources":{}},
                    "serverInfo":{"name":"tracelens","version":env!("CARGO_PKG_VERSION")},
                    "instructions":"Read the tracelens://agent-guide resource before a review. Start with list_scenarios and run_scenario, inspect get_summary and explain_value, compare a boundary run, add event-linked observations or interpretations, then return get_review_link. Run only registered scenarios. A preceding branch is temporal context, not proven causality."}),
                )
            }
            "ping" => response(id, json!({})),
            _ if !initialized => error(id, -32000, "Initialize the MCP session first"),
            "tools/list" => response(id, json!({"tools":tools()})),
            "resources/list" => response(
                id,
                json!({"resources":[{"uri":"tracelens://agent-guide","name":"TraceLens agent guide","description":"Setup and evidence-based Laravel review workflow","mimeType":"text/markdown","annotations":{"audience":["assistant"],"priority":1.0}}]}),
            ),
            "resources/read" => {
                if request["params"]["uri"] == "tracelens://agent-guide" {
                    response(
                        id,
                        json!({"contents":[{"uri":"tracelens://agent-guide","mimeType":"text/markdown","text":agent::GUIDE}]}),
                    )
                } else {
                    error(id, -32002, "Resource not found")
                }
            }
            "tools/call" => {
                let params = &request["params"];
                let result = match params.get("name").and_then(Value::as_str) {
                    Some(name) => call(name, &params["arguments"], &dir, &config_path).await,
                    None => Err("Missing tool name".into()),
                };
                match result {
                    Ok(data) => response(
                        id,
                        json!({"content":[{"type":"text","text":data.to_string()}],"structuredContent":data,"isError":false}),
                    ),
                    Err(reason) => response(
                        id,
                        json!({"content":[{"type":"text","text":reason}],"isError":true}),
                    ),
                }
            }
            _ => error(id, -32601, "Method not found"),
        };
        stdout
            .write_all(format!("{reply}\n").as_bytes())
            .await
            .map_err(|e| e.to_string())?;
        stdout.flush().await.map_err(|e| e.to_string())?;
    }
    Ok(Value::Null)
}
