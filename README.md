# Packrat

Packrat is a self-hosted inventory manager. It tracks what you own and where it lives by nesting assets, such as Home > Garage > Toolbox > Spanner. Each workspace has its own assets and tags, and roles control who can read, change or delete them.

It has a Rust API (Axum and Postgres) and a web app (Dioxus). The desktop and mobile apps are placeholders.

## Run it

With Docker:

```sh
docker compose up --build
```

Open <http://localhost:3000> and create an account. Data is stored in `./data/postgres`.

## Develop

You need Docker and [just](https://just.systems). `nix develop` provides everything else. Without Nix, install stable Rust with the `wasm32-unknown-unknown` target, the [Dioxus CLI](https://dioxuslabs.com/learn/0.7/getting_started/), the Tailwind CSS 4 CLI and `lsof`.

```sh
docker compose up -d postgres
just dev
```

This starts the API on port 3000 and the web app with live reload. The API applies database migrations when it starts.

| Command | What it does |
|---|---|
| `just run-api` | Runs only the API |
| `just check` | Checks formatting and lints, and builds the web app, as CI does |
| `just test-core` | Runs the API tests; needs Postgres running |
| `just test-ui` | Runs the UI tests |
| `just sqlx-prepare` | Regenerates `.sqlx` after a query or migration changes; needs `sqlx-cli` |

`postman/` has a collection covering the API.

## Configuration

| Variable | Default | Purpose |
|---|---|---|
| `DATABASE_URL` | Required | Postgres connection string |
| `LISTEN_ADDR` | `127.0.0.1:3000` (`0.0.0.0:3000` in the image) | Address the API listens on |
| `PACKRAT_STATIC_UI` | Unset (set in the image) | Directory of the built web app to serve |
| `PACKRAT_SIGNUP_ENABLED` | `true` | Set to `false` to stop new accounts being created |
| `PACKRAT_CORS_ORIGINS` | Unset (the dev server in `just run-api`) | Comma-separated origins allowed to call the API from another site |
| `RUST_LOG` | `info,tower_http=debug` | Log filter |

## Layout

| Path | Contents |
|---|---|
| `crates/packrat_domain` | Domain model, with no IO |
| `crates/packrat_application` | Use cases, and the ports they depend on |
| `crates/packrat_infrastructure` | Postgres adapters and migrations |
| `crates/packrat_api` | HTTP API |
| `crates/packrat_ui` | Separate Cargo workspace for the web, desktop and mobile apps |
