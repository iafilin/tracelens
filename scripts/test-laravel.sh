#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
project_root="$PWD"
if [[ -n "${TRACELENS_COMPOSER_PHAR:-}" ]]; then
    composer_command=(php "$TRACELENS_COMPOSER_PHAR")
else
    composer_command=(composer)
fi
if [[ ! -f examples/laravel/artisan ]]; then
    "${composer_command[@]}" create-project laravel/laravel examples/laravel '^12.0' --no-interaction --prefer-dist
fi
cd examples/laravel
"${composer_command[@]}" config repositories.tracelens '{"type":"path","url":"../../packages/laravel","options":{"symlink":true}}'
"${composer_command[@]}" require --dev tracelens/laravel:@dev --no-interaction
cd "$project_root"
php tests/setup-laravel.php
php examples/laravel/artisan tracelens:export
python3 tests/laravel.py
