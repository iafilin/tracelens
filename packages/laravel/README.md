# TraceLens for Laravel

This development package registers repeatable scenarios for the TraceLens PHP extension and Rust CLI. PHP 8.4 NTS with the TraceLens extension is required.

After installing this Composer package, run `vendor/bin/tracelens-install v0.1.4` from the Laravel project root to download the host CLI. Build `docker/Sail.Dockerfile` from this package directory with `TRACELENS_IMAGE=ghcr.io/iafilin/tracelens:php84-v0.1.4` to copy the ready-built extension into Sail.

Publish the sample scenario with `php artisan vendor:publish --tag=tracelens`, then export the CLI registry with `php artisan tracelens:export --sail`. Set the exported Compose service name and container project root to match the application.

Use `Scenario::http` for JSON HTTP requests and `Scenario::artisan` for Artisan commands. Every scenario supplies fresh fixtures and explicit mocks. Pass `automaticRecording: false` when the application contains its own start/end markers around the business operation.

The included [agent guide](AGENT_GUIDE.md) describes recording, analysis, comments, experiments and the review link.

After `php artisan tracelens:export --sail`, run the host CLI's `tracelens agent-setup --project /absolute/path/to/laravel`. It installs project guidance and a Codex MCP server configuration without replacing existing agent instructions. For another agent, pass `--client generic` to receive the stdio connection details as JSON. The repository's `AGENT_BOOTSTRAP.md` gives an agent the complete installation task.
