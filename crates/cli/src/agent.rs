use super::*;

pub(super) const GUIDE: &str = include_str!("../../../packages/laravel/AGENT_GUIDE.md");
const AGENTS_START: &str = "<!-- TraceLens agent guidance: start -->";
const AGENTS_END: &str = "<!-- TraceLens agent guidance: end -->";
const MCP_START: &str = "# TraceLens MCP: start";
const MCP_END: &str = "# TraceLens MCP: end";

fn upsert_block(existing: &str, start: &str, end: &str, block: &str) -> Result<String> {
    match (existing.find(start), existing.find(end)) {
        (None, None) => {
            let mut output = existing.trim_end().to_owned();
            if !output.is_empty() {
                output.push_str("\n\n");
            }
            output.push_str(block);
            output.push('\n');
            Ok(output)
        }
        (Some(begin), Some(finish)) if finish > begin => {
            let after = finish + end.len();
            Ok(format!(
                "{}{}{}",
                &existing[..begin],
                block,
                &existing[after..]
            ))
        }
        _ => Err(format!("Unbalanced generated block markers: {start}")),
    }
}

fn read_optional(path: &Path) -> Result<String> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(format!("Cannot read {}: {error}", path.display())),
    }
}

pub(super) fn setup(project: &Path, client: &str) -> Result<Value> {
    let project = project
        .canonicalize()
        .map_err(|e| format!("Project directory does not exist: {e}"))?;
    if !project.is_dir() {
        return Err("--project must be a directory".into());
    }
    let registry = project.join("tracelens.json");
    if !registry.is_file() {
        return Err(
            "tracelens.json is missing; run php artisan tracelens:export --sail first".into(),
        );
    }
    let binary = std::env::current_exe()
        .and_then(|path| path.canonicalize())
        .map_err(|e| format!("Cannot locate TraceLens CLI: {e}"))?;
    let config_file = project.join(".codex/config.toml");
    let config_before = if client == "codex" {
        let text = read_optional(&config_file)?;
        if text.contains("[mcp_servers.tracelens]") && !text.contains(MCP_START) {
            return Err(
                "Existing [mcp_servers.tracelens] is not managed by TraceLens; review it manually"
                    .into(),
            );
        }
        Some(text)
    } else {
        None
    };
    let agents_file = if project.join("AGENTS.override.md").is_file() {
        project.join("AGENTS.override.md")
    } else {
        project.join("AGENTS.md")
    };
    let agents_before = read_optional(&agents_file)?;
    let agents_block = format!(
        "{AGENTS_START}\n## TraceLens review\n\nFor PHP business-flow reviews, read `docs/tracelens-agent.md` before using TraceLens. Use its MCP tools for recorded evidence, comparisons, notes and the local review link.\n{AGENTS_END}"
    );
    let agents_after = upsert_block(&agents_before, AGENTS_START, AGENTS_END, &agents_block)?;
    let args = json!([
        "--dir",
        project.join(".tracelens").to_string_lossy(),
        "--config",
        registry.to_string_lossy(),
        "mcp"
    ]);
    let mcp = json!({"transport":"stdio","command":binary,"args":args,"cwd":project});
    let config_after = if let Some(before) = config_before {
        let mcp_block = format!(
            "{MCP_START}\n[mcp_servers.tracelens]\ncommand = {}\nargs = {}\ncwd = {}\n{MCP_END}",
            json!(binary.to_string_lossy()),
            args,
            json!(project.to_string_lossy())
        );
        Some(upsert_block(&before, MCP_START, MCP_END, &mcp_block)?)
    } else {
        None
    };
    let guide_file = project.join("docs/tracelens-agent.md");
    fs::create_dir_all(guide_file.parent().unwrap()).map_err(|e| e.to_string())?;
    fs::write(&guide_file, GUIDE).map_err(|e| e.to_string())?;
    fs::write(&agents_file, agents_after).map_err(|e| e.to_string())?;
    if let Some(config_after) = config_after {
        fs::create_dir_all(config_file.parent().unwrap()).map_err(|e| e.to_string())?;
        fs::write(&config_file, config_after).map_err(|e| e.to_string())?;
    }
    let connection_step = if client == "codex" {
        "Open a new Codex session in the trusted project"
    } else {
        "Connect mcp_stdio using this agent client's MCP configuration and reload the client"
    };
    Ok(
        json!({"project":project,"client":client,"agent_instructions":agents_file,"guide":guide_file,"codex_mcp_config":if client == "codex" {Some(config_file)} else {None},"mcp_server":"tracelens","mcp_stdio":mcp,
        "next_steps":["Read the generated guide", connection_step, "Verify list_scenarios and run_scenario"]}),
    )
}
