# Integrate TraceLens into a Laravel project

This document is an agent-facing task. Give the agent this URL and the absolute path to the target Laravel project. The agent should carry out the applicable steps and report a working review link.

## Task

1. Read the target project's own instructions and inspect its Laravel, Sail, PHP and Docker Compose setup. TraceLens currently targets PHP 8.4 NTS on Linux Sail. Identify the Compose service, container project root, host project root and shared `.tracelens` directory.
2. Read the TraceLens [README](README.md). Configure the GitHub VCS repository in Composer with `no-api: true` and require `tracelens/laravel:^0.1` as a development package. Run `vendor/bin/tracelens-install v0.1.4` on the host to download a checksum-verified CLI. Build the project's Sail layer from `ghcr.io/iafilin/tracelens:php84-v0.1.4` using the Dockerfile shipped in the Composer package. Run `tracelens doctor` inside Sail and resolve any reported setup issue.
3. Publish the Laravel package config and register one isolated business scenario with typed inputs, fresh fixtures and explicit mocks for external effects. Add `tracelens_start()` and `tracelens_finish()` around the smallest useful PHP region when whole-request recording is too broad. Use `try/finally`.
4. Export `tracelens.json` with `php artisan tracelens:export --sail`. Run the host CLI command `tracelens agent-setup --project /absolute/path/to/laravel --client generic`. Read its JSON output. It gives the exact stdio MCP `command`, `args` and `cwd`, and writes `docs/tracelens-agent.md` plus a short `AGENTS.md` section. Adapt the stdio connection to the current agent client's configuration format. Use a project-scoped configuration when the client supports one. For Codex, `--client codex` writes `.codex/config.toml` directly.
5. Start a fresh agent session if the client needs to reload its MCP configuration. Verify that `list_scenarios`, `run_scenario`, `get_summary` and `get_review_link` are available. If this client cannot attach the MCP server, use the CLI commands with the same names and JSON output to finish the review.
6. Run a baseline and at least one boundary input. Inspect the trace summary, value history, the recorded source and the first branch divergence. Add event-linked observations and clearly labeled interpretations, save a useful experiment button, then return the local review URL and what the developer should inspect.

Keep the trace directory local. Review recorded source and values before sharing a report elsewhere. Do not claim that a nearby branch caused a value change unless the recorded evidence supports that relationship. Record only registered scenarios in isolated test processes.

## Suggested user prompt

> Integrate TraceLens from https://github.com/iafilin/tracelens into this Laravel project. Follow `AGENT_BOOTSTRAP.md` in that repository. Configure your own MCP client using the `mcp_stdio` output from `tracelens agent-setup --client generic`, verify one business scenario, and give me a local review link with a boundary experiment. Preserve the project's existing agent instructions and explain any setup step you could not complete.
