# TraceLens

TraceLens records PHP execution between two markers and opens a local review page with a timeline, value diffs, source navigation, agent comments and repeatable experiments.

The recorder uses a C bridge to Zend and a Rust core. The CLI and local HTTP server are Rust. The browser UI is bundled into the CLI and needs no Node runtime.

**For an AI agent installing TraceLens into another project:** give it the target project path and [AGENT_BOOTSTRAP.md](AGENT_BOOTSTRAP.md). The bootstrap task tells it how to inspect Sail, install the package, connect its own MCP client, verify a scenario and return a review link.

## Try the delivery review

Requirements are Rust, PHP 8.4 NTS with development headers, phpize, a C compiler and Python 3. Local development is also tested with PHP 8.5 on macOS.

```sh
bash scripts/build.sh
python3 scripts/demo.py
```

Open the URL printed by the demo. Select **5 000 ₽ · на пороге**, then **Запустить эксперимент**. The report compares the new execution with the original and opens the delivery condition through **Первое расхождение веток**.

The example deliberately uses a strict greater-than comparison for a business rule that says delivery is free starting at 5,000 RUB. Money is represented as integer kopecks.

## Record a region

Load the extension into the PHP process executing your application. Disable OPcache and JIT in the recording profile.

```php
tracelens_start('checkout');

try {
    $result = $service->checkout($input);
} finally {
    $traceId = tracelens_finish();
}
```

Recordings are written to `.tracelens/` by default. Set `TRACELENS_DIR` to an absolute project-local directory to use the same storage from CLI and HTTP workers. Each request can have one active recording. A nested start or an end without an active recording returns null. Sequential recordings are supported.

The public PHP markers are `tracelens_start()`, `tracelens_finish()`, and `tracelens_last_id()`. The older `debugger_*` names remain available as compatibility aliases.

The extension captures locals, arguments and raw reachable object properties without invoking getters or serialization hooks. Object identities use weak references, so recording does not keep application objects alive. Arrays preserve copy-on-write, PHP reference aliases have recording-local identities, and cycles are represented explicitly.

Two writes on one source line appear separately when Zend executes them as separate operations. Smart-branch comparisons retain their actual successor operation. Effects inside a PHP function point to that function. Effects within native functions are observed at their PHP boundary.

## CLI

All commands emit JSON. Paths are stable keys from the captured state, using JSON Pointer escaping within their segments. NUL bytes use `~2`; a non-UTF-8 key is encoded as `~b` followed by its hexadecimal bytes. Binary values carry base64 data.

```sh
target/release/tracelens doctor
target/release/tracelens agent-setup --project /absolute/path/to/laravel --client generic
target/release/tracelens list
target/release/tracelens scenarios
target/release/tracelens summary TRACE_ID
target/release/tracelens explain TRACE_ID 'frames/1/vars/result/shipping'
target/release/tracelens show TRACE_ID
target/release/tracelens show TRACE_ID --step 12
target/release/tracelens history TRACE_ID 'frames/1/vars/result/shipping'
target/release/tracelens jump TRACE_ID 'frames/1/vars/result/shipping' --to last
target/release/tracelens jump TRACE_ID 'frames/1/vars/result/shipping' --to created
target/release/tracelens note TRACE_ID --event 12 --kind observation --text 'This branch selected paid delivery.'
target/release/tracelens action TRACE_ID --title 'At the threshold' --input '{"subtotal":500000}'
target/release/tracelens run delivery --input '{"subtotal":500000}' --parent TRACE_ID
target/release/tracelens compare ORIGINAL_ID EXPERIMENT_ID
target/release/tracelens open TRACE_ID
```

Use `--dir` and `--config` to select storage and the trusted project scenario registry. `serve --port 9177` keeps the local viewer in the foreground. `open` starts it when needed and prints a URL.

The viewer listens on 127.0.0.1. Its local session token is passed in the link fragment and then sent in the Authorization header. Trace API responses and scenario execution require that token. Keep the token when sharing a link with another browser on your machine.

## Laravel Sail

The repository root is a Composer VCS package. Install the adapter in each Laravel project, then download the matching host CLI from the GitHub release. The installer verifies the release checksum and places the executable in the project's `.tracelens/bin` directory.

```sh
composer config repositories.tracelens '{"type":"vcs","url":"https://github.com/iafilin/tracelens.git","no-api":true}'
composer require --dev 'tracelens/laravel:^0.1'
vendor/bin/tracelens-install v0.1.4
```

Build the small Sail layer from the published multiarch PHP 8.4 NTS image. This copies the native extension and CLI into your existing Sail base image; it does not compile Rust or C. The Sail base image (`sail-8.4/app`) must exist locally first.

```sh
docker build -f vendor/tracelens/laravel/docker/Sail.Dockerfile \
  --build-arg SAIL_IMAGE=sail-8.4/app \
  --build-arg TRACELENS_IMAGE=ghcr.io/iafilin/tracelens:php84-v0.1.4 \
  -t tracelens:sail vendor/tracelens/laravel
```

Set your development Compose service image to `tracelens:sail` and recreate that service. The layer installs the extension for CLI and FPM, the Rust CLI, and an OPcache/JIT-disabled recording profile. Keep the original application volume mapping. Then publish and export the Laravel scenario configuration:

```sh
php artisan vendor:publish --tag=tracelens
php artisan tracelens:export --sail
./.tracelens/bin/tracelens agent-setup --project "$PWD"
```

Use the equivalent `sail composer` and `sail artisan` commands when Composer and PHP run inside the container. Run `agent-setup` on the host with the downloaded host CLI. It preserves existing project guidance and adds a TraceLens block to `AGENTS.md` (or `AGENTS.override.md` when present) and copies the full guide to `docs/tracelens-agent.md`. The default `--client codex` also configures `.codex/config.toml`; `--client generic` instead returns a portable `mcp_stdio` connection object for another agent to configure. The Composer package provides the Laravel adapter; the native recorder comes from the Sail image.

The exported registry defaults to the Compose service `laravel.test` and container project root `/var/www/html`. Set `service` and `container_root` in `tracelens.json` to match your Compose project. Run the host Rust CLI in the project directory. It passes the input and isolated database paths through `docker compose exec`. For a custom Compose project name, set `COMPOSE_PROJECT_NAME`.

```sh
docker compose exec -T laravel.test tracelens doctor
./.tracelens/bin/tracelens run delivery --input '{"subtotal":500000}'
./.tracelens/bin/tracelens open TRACE_ID
```

The host viewer reads recordings from the shared project volume. Ordinary HTTP recordings also use that directory through `TRACELENS_DIR` in the PHP service environment.

### Build from source

If a host platform or Sail image is outside the published set, clone the matching release and use `cargo build --locked --release`, `docker/Dockerfile`, and `docker/Sail.Dockerfile` as described by their build arguments. Published CLI assets cover Linux and macOS on `amd64` and `arm64`; the GHCR recording image covers Linux `amd64` and `arm64` with PHP 8.4 NTS.

## Repeatable Laravel scenarios

A scenario has typed inputs, a fixture callback and an execution callback. Register it in `config/tracelens.php`. The published example is immediately runnable. `Scenario::http(...)` executes a Laravel HTTP request with a JSON body. `Scenario::artisan(...)` runs a registered Artisan command and captures its exit code and output.

Each experiment gets a fresh PHP process, a private SQLite database and temporary directory. The adapter checks testing mode and uncached configuration, replaces configured database connections before the fixture, and uses in-memory cache/session drivers, synchronous queues, Mail and Notification fakes. Laravel HTTP requests must be explicitly faked by the fixture. Add fixture handling for any other clients or external systems your scenario uses.

All scenario definitions and commands come from the trusted project registry. A browser action only selects a registered scenario and supplies validated inputs. Expected results are exact JSON matches. Editing an action's inputs clears its expectation for that run.

For a large HTTP or Artisan workflow, pass `automaticRecording: false` to the scenario factory and put markers around the business operation you want to inspect. The adapter obtains the completed region through `tracelens_last_id()` and fails if the scenario did not finish a new recording. Whole-framework recordings can reach the recording budgets and are explicitly marked incomplete. The saved source belongs to the recorded execution. The viewer reports when the working file has changed.

## Recording limits and interpretation

Defaults are 20,000 retained events, a 32 MiB recording budget, 12 levels of value traversal, 10,000 captured nodes per snapshot and 4 KiB per string. The byte budget has a 4 KiB minimum. Configure the event and byte budgets with `TRACELENS_MAX_EVENTS` and `TRACELENS_MAX_BYTES`. Incomplete coverage is visible in the report.

Captured fields whose paths contain password, passwd, secret, token, authorization, cookie or api_key are redacted before persistence. Add comma-separated lower-case names with `TRACELENS_REDACT`. Environment/server superglobals are redacted. Source code is included verbatim, so source literals remain present in a local report.

Values from completed calls remain available as their last observed state and are labeled as such. Fields present at the beginning have an unknown earlier creation location. Diff navigation describes the captured prefix if a budget was reached.

Fiber switches, generator suspension, inaccessible native object state and truncated data mark the trace incomplete. Abrupt OS termination can prevent finalization. A normal PHP shutdown finalizes an unfinished recording as incomplete.

Comparison aligns source operations, call ancestry and occurrence. It reports first value divergence, first branch divergence and final differences. Unmatched operations, changed source or incomplete recordings make comparison partial. Comments are labeled as agent observations or interpretations and remain separately editable.

Internal variable injection remains a follow-up capability. This version supports changed scenario inputs, the JSON CLI and the local MCP server.

## Measured recording cost

On local macOS with PHP 8.5, the supplied 1,000-iteration fixture took a median of 0.054 seconds without the extension, 0.075 seconds with the extension loaded, and 1.397 seconds while recording, across five runs. These process-level measurements include PHP startup. Each active trace was about 2 MiB. Active recording remains expensive in this prototype, so keep markers around the business operation being reviewed. The benchmark script produces fresh measurements for another machine.

## Verification

```sh
cargo test --locked
php -n -d extension=extension/build/modules/tracelens.so tests/native.php
python3 tests/cli.py
python3 tests/install.py
python3 tests/mcp.py
python3 tests/api.py
python3 scripts/benchmark.py
bash scripts/test-laravel.sh
docker build --target test -f docker/Dockerfile -t tracelens:test .
docker build --platform linux/amd64 --target test -f docker/Dockerfile -t tracelens:test-amd64 .
```

Browser acceptance uses `tests/browser.cjs` with Playwright. Set `PLAYWRIGHT_MODULE` and optionally `PLAYWRIGHT_EXECUTABLE` for an existing installation. It verifies the real experiment button, expectation feedback and navigation to the divergent source condition.

## AI agent connection

For Codex, run `tracelens agent-setup --project /absolute/path/to/laravel` after exporting `tracelens.json`, then start a new agent session in that trusted project. Codex reads its project `AGENTS.md` and `.codex/config.toml`; the MCP connection starts the CLI as a stdio server. The server also advertises `tracelens://agent-guide` as a read-only resource and points to it in its initialization instructions. MCP clients decide whether to load resources automatically, so the project instructions are the reliable starting point for Codex.

For another MCP client, run `tracelens agent-setup --project /absolute/path/to/laravel --client generic`. Its JSON result contains the exact stdio command, arguments and working directory. Have the agent adapt these values to its client's MCP configuration and verify the tools. The paths must be absolute. The generic result does not edit Codex configuration. The following example applies to clients that use an `mcpServers` JSON object; other clients use their own configuration format.

```json
{
  "mcpServers": {
    "tracelens": {
      "command": "/absolute/path/to/laravel/.tracelens/bin/tracelens",
      "args": ["--dir", "/absolute/path/to/laravel/.tracelens", "--config", "/absolute/path/to/laravel/tracelens.json", "mcp"]
    }
  }
}
```

The stdio server speaks MCP `2025-11-25`. It launches no PHP process until the agent calls `run_scenario`. At that point it uses the registered scenario in `tracelens.json`, including Sail when configured. The agent can list scenarios and traces, request compact summaries and evidence for a value, inspect an event, compare runs, attach comments, save experiment buttons, and obtain a local review link. MCP tool errors return readable messages so the agent can correct its arguments. The CLI exposes the same analysis through `scenarios`, `summary`, `explain`, `show`, `compare`, `note`, `action`, `run`, and `open`.

Agent instructions are in [packages/laravel/AGENT_GUIDE.md](packages/laravel/AGENT_GUIDE.md).
