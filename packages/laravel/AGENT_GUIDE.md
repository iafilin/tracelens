# Review a change with TraceLens

## Connection checklist

This guide is copied into the Laravel project by the host CLI command `tracelens agent-setup --project /absolute/path/to/laravel`. That command also adds project guidance to `AGENTS.md`. Its default `--client codex` writes the stdio MCP server to `.codex/config.toml`; `--client generic` returns a portable `mcp_stdio` object so another agent can configure its own client. Start a new agent session if configuration is loaded at startup. If the tools are missing, check the configured CLI path and `tracelens.json` from `php artisan tracelens:export --sail`. Re-run `agent-setup` after moving or rebuilding the host CLI. For Codex, the project must also be trusted.

The Composer adapter and native PHP recorder are separate pieces. `composer config repositories.tracelens '{"type":"vcs","url":"https://github.com/iafilin/tracelens.git","no-api":true}'` followed by `composer require --dev 'tracelens/laravel:^0.1'` installs the adapter. Run `vendor/bin/tracelens-install v0.1.4` on the host for the CLI and build `docker/Sail.Dockerfile` from the package directory using `TRACELENS_IMAGE=ghcr.io/iafilin/tracelens:php84-v0.1.4` for the ready-built extension. Run `tracelens doctor` inside Sail before recording.

## Review workflow

1. Inspect the project's Sail configuration and scenario registry. Run `tracelens doctor` in the PHP environment used for recording. Check PHP NTS, extension loading, OPcache/JIT configuration and writable shared trace storage.
2. Select a reproducible business scenario. Use integer minor units for monetary inputs. Prepare fresh fixtures and explicit mocks for external services.
3. Put `tracelens_start('label')` and `tracelens_finish()` around the smallest useful region, using finally to finalize when an exception propagates. Record the original input with `tracelens run`, or reproduce an ordinary request for a read-only report.
4. Read `summary` first, then use `explain` on the field relevant to the change. Inspect the event and saved source before writing a comment. A preceding branch shows temporal context and does not by itself prove causation.
5. Attach concise comments using `tracelens note`. Every comment references a real event ID. Label a statement `observation` when events show it directly. Label business interpretations and inferred causality `interpretation`. Do not claim an unrecorded operand or branch was observed.
6. Add boundary experiments with `tracelens action`. Each action supplies validated scenario inputs. Include an expected JSON result only when the business requirement establishes it.
7. Run at least one experiment and inspect first value divergence, first branch divergence and the final result. Confirm the fixture is reset by running the same input again.
8. Return the URL from `tracelens open TRACE_ID` and explain the specific business behavior to inspect. Include any incomplete coverage or unmet expectation.
9. Remove temporary source markers when they are not part of the desired change. Reports retain the recorded source and identify subsequent working-file changes.

Trace and scenario files are local development artifacts. Review recorded source before moving a report outside the machine, because source literals are preserved.

## MCP workflow

The agent can use the TraceLens stdio server with these tools: `list_scenarios`, `list_traces`, `get_summary`, `explain_value`, `get_event`, `run_scenario`, `compare_runs`, `add_note`, `save_experiment`, and `get_review_link`.

A practical review starts with `list_scenarios`, then `run_scenario` on the original input. Use `get_summary` to find changed fields, `explain_value` for the value under review, and `get_event` to inspect the recorded diff and source. Run a boundary input with `parent` set to the original trace ID, then call `compare_runs`. Attach verified facts as `observation` and business reasoning as `interpretation`. Save useful inputs as experiment buttons and give the developer the link from `get_review_link`.
