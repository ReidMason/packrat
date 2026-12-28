# UI workspace commands
mod ui "./crates/packrat_ui/packages/ui/justfile"

db_url := "postgres://packrat:packrat@localhost:5432/packrat?sslmode=disable"

default:
    @just --list

# Formatting, lints and the web app build. CI runs this same command.
[group('tests')]
check: _check-core _check-ui

_check-core:
    cargo fmt --all --check
    SQLX_OFFLINE=true cargo clippy --workspace --all-targets --locked -- -D warnings

_check-ui: ui::tailwind-build
    cargo fmt --manifest-path crates/packrat_ui/Cargo.toml --all --check
    cargo clippy --manifest-path crates/packrat_ui/Cargo.toml -p web -p ui -p api --target wasm32-unknown-unknown --locked -- -D warnings
    cargo build --manifest-path crates/packrat_ui/Cargo.toml -p web --target wasm32-unknown-unknown --locked

# Run tests from the packrat CORE workspace
[group('tests')]
test-core *args:
    #!/usr/bin/env bash
    export DATABASE_URL="{{db_url}}"
    cargo test --workspace --exclude packrat_ui {{args}}

# Run tests from the packrat UI workspace
[group('tests')]
test-ui *args:
    #!/usr/bin/env bash
    set -euo pipefail
    just ui tailwind-build
    cargo test --manifest-path crates/packrat_ui/Cargo.toml --workspace {{args}}

# Generate an HTML code coverage report using tarpaulin
[group('tests')]
coverage:
    #!/usr/bin/env bash
    export DATABASE_URL="{{db_url}}"
    cargo tarpaulin --workspace --timeout 300 --out Html --output-dir coverage


_require-api-port-free:
    #!/usr/bin/env bash
    set -euo pipefail

    listen_addr="${LISTEN_ADDR:-127.0.0.1:3000}"
    port="${listen_addr##*:}"
    if listeners="$(lsof -nP -iTCP:"$port" -sTCP:LISTEN)"; then
        echo "Port $port is already in use:" >&2
        echo "$listeners" >&2
        exit 1
    fi

# HTTP API (Axum). Needs Postgres (e.g. `docker compose up -d postgres`).
[group('api')]
run-api: _require-api-port-free
    #!/usr/bin/env bash
    set -euo pipefail

    export DATABASE_URL="{{db_url}}"
    export LISTEN_ADDR="${LISTEN_ADDR:-127.0.0.1:3000}"
    export SQLX_OFFLINE="${SQLX_OFFLINE:-true}"
    # `dx serve` hosts the web app on its own origin.
    export PACKRAT_CORS_ORIGINS="${PACKRAT_CORS_ORIGINS-http://localhost:8080,http://127.0.0.1:8080}"
    cargo run -p packrat_api

# Run both the API and the UI - args are [web, desktop, android]
[group('fullstack-dev')]
dev platform="web": _require-api-port-free
    #!/usr/bin/env bash
    set -euo pipefail

    echo "Starting API..."
    # Own process group, so cleanup reaches cargo and the API as well as just.
    set -m
    just run-api &
    api_pid=$!
    set +m

    cleanup() {
        echo "Shutting down stack..."
        kill -- -"$api_pid" 2>/dev/null || true
        wait "$api_pid" 2>/dev/null || true
    }
    trap cleanup EXIT INT TERM

    echo "Starting UI for {{platform}}..."
    just ui serve-{{platform}}

[group('database')]
sqlx-prepare:
    #!/usr/bin/env bash
    set -euo pipefail
    export PATH="${HOME}/.cargo/bin:${PATH}"
    export DATABASE_URL="{{db_url}}"
    cargo sqlx migrate run --source crates/packrat_infrastructure/migrations
    cargo sqlx prepare --workspace --database-url "$DATABASE_URL" -- --all-targets
    (cd crates/packrat_infrastructure && cargo sqlx prepare --database-url "$DATABASE_URL" -- --all-targets)

# Run this once to build a 'phone'
[group('mobile')]
emulator-create:
    avdmanager create avd --name phone --package 'system-images;android-34;google_apis;x86_64'

# dx serve mobile seems to run this for you so not need most of the time
[group('mobile')]
emulator-run:
    emulator -avd phone -skin 720x1280 -noaudio -no-snapshot-load -no-snapshot
