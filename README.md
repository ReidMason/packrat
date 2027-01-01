# Packrat

Packrat is a self-hosted inventory manager. It tracks what you own and where it lives by nesting assets, such as Home > Garage > Toolbox > Spanner. Each workspace has its own assets and tags, and roles control who can read, change or delete them.

It has a Rust API (Axum and Postgres) and a web app (Dioxus). The desktop and mobile apps are placeholders.

## Set it up

You need Docker with Compose, on an amd64 machine.

1. Make a folder for Packrat and save this in it as `compose.yml`:

   ```yaml
   services:
     packrat:
       image: ghcr.io/reidmason/packrat:edge
       restart: unless-stopped
       environment:
         DATABASE_URL: postgres://packrat:${POSTGRES_PASSWORD}@postgres:5432/packrat?sslmode=disable
         PACKRAT_SIGNUP_ENABLED: ${PACKRAT_SIGNUP_ENABLED:-true}
         PACKRAT_MODEL_URL: ${PACKRAT_MODEL_URL:-}
         PACKRAT_MODEL_NAME: ${PACKRAT_MODEL_NAME:-}
         PACKRAT_MODEL_API_KEY: ${PACKRAT_MODEL_API_KEY:-}
         PACKRAT_MODEL_TIMEOUT_SECONDS: ${PACKRAT_MODEL_TIMEOUT_SECONDS:-}
       ports:
         - "3000:3000"
       depends_on:
         postgres:
           condition: service_healthy

     postgres:
       image: postgres:18
       restart: unless-stopped
       environment:
         POSTGRES_USER: packrat
         POSTGRES_PASSWORD: ${POSTGRES_PASSWORD:?Set POSTGRES_PASSWORD in .env}
         POSTGRES_DB: packrat
       volumes:
         - ./data/postgres:/var/lib/postgresql
       healthcheck:
         test: ["CMD-SHELL", "pg_isready -U packrat -d packrat"]
         interval: 2s
         timeout: 5s
         retries: 10

     # Optional, see "Suggestions from a model"
     model:
       image: ollama/ollama:0.40.26
       restart: unless-stopped
       profiles: ["model"]
       volumes:
         - ./data/ollama:/root/.ollama
   ```

2. Create a `.env` file next to it with a long database password. Use only letters and numbers, as it goes in a URL:

   ```sh
   POSTGRES_PASSWORD=changeme
   ```

3. Start it:

   ```sh
   docker compose up -d
   ```

4. Open <http://localhost:3000> and create your account.

5. To stop anyone else signing up, add `PACKRAT_SIGNUP_ENABLED=false` to `.env` and run `docker compose up -d` again.

Data is stored in `./data/postgres`. Packrat serves plain HTTP, so put it behind a reverse proxy with HTTPS before exposing it to the internet.

To update, run `docker compose pull packrat && docker compose up -d`. Database migrations are applied when it starts.

## Suggestions from a model

Packrat can suggest an asset's name, description, tags and whether it is a container. This is off until you connect a model behind an OpenAI-style chat API, such as [Ollama](https://ollama.com), llama.cpp or vLLM. The model must support image input to read photos, and replies that follow a JSON schema.

Use the largest model your server can run well. We recommend `qwen3-vl:8b-instruct`; if that is too slow or too big, try `qwen3-vl:4b-instruct` or `qwen3-vl:2b-instruct`.

Docker Compose has an optional Ollama service called `model`. To use it, add this to the `.env` file next to `compose.yml`:

```sh
COMPOSE_PROFILES=model
PACKRAT_MODEL_URL=http://model:11434/v1
PACKRAT_MODEL_NAME=qwen3-vl:8b-instruct
```

Then start everything and download the model:

```sh
docker compose up -d
docker compose exec model ollama pull qwen3-vl:8b-instruct
```

To use a model server you already run, leave out `COMPOSE_PROFILES` and set the URL to match.

Photos added to the inbox are filled in by the model in the background, one at a time across the whole server. Drafts can be edited, approved or discarded without waiting for it.

The model server does not have to run all the time. While Packrat can't reach it, drafts wait in the inbox for as long as it takes. Packrat checks every 30 seconds and carries on once the server is back. It does the same if the server answers 401, 403 or 404, and the inbox asks people to have you check the settings.

If the model is running but takes too long, or its answer can't be used, Packrat tries that draft again after 1, 5, 15, 60 and 240 minutes. After that the draft is marked failed, and people can retry it, or everything that failed in the inbox at once. The server log says what went wrong. A draft that was being filled in when a server crashed goes back in the queue about a minute after a server is running again, which counts as one attempt.

Models are stored in `./data/ollama`.

### Several things in one photo

To catalogue a whole drawer at once, lay the things out with a gap between them, choose "Add new asset", then "From photos" and "Several things", then select the photo and upload it. The model finds the things in it, and Packrat replaces the photo with one draft per thing, each showing only its own part of the photo. The model then fills in each draft as usual.

- Leave gaps. Things that overlap or sit close together may be missed, or show up in each other's pictures.
- Lay things the right way up, as each picture keeps the way its thing was lying. A draft's photo can be rotated afterwards.
- Identical things become one draft, whose description says how many there are.
- One photo makes at most 30 drafts. If nothing is found, or Packrat can't cut the photo up, the whole photo becomes one draft.
- The original photo is deleted once it is split.
- A photo of ten things needs eleven requests, one after another, so it can take a while.

This needs a model that gives boxes as left, top, right, bottom on a scale of 0 to 1000, which is what Qwen3-VL does. We recommend it: `qwen3-vl:8b-instruct` worked well in a trial of things laid out with gaps. A model that uses another format may crop the wrong area without any error.

These photos share the queue with drafts. They wait for the model and are tried again in the same way, and people can retry one that failed.

### Tags for existing assets

"Suggest tags" on the Browse page has the model look at every asset in the workspace, including those that already have tags. This happens in the background, one asset at a time, after anything waiting in the inbox. Each asset needs one request, so a large workspace can take a while. Stopping keeps the suggestions that are ready.

Assets only get the tags people accept. Tags the workspace doesn't have yet are marked as new and are not selected to begin with. Dismissed tags may be suggested again the next time every asset is checked.

Assets wait for the model and are tried again in the same way as drafts. Checking every asset again retries any that failed.

### What is sent

Each request to the model server contains only:

- the photo, or the name and description someone has typed or saved
- for a photo of several things, first the whole photo by itself, then the part showing each thing by itself
- Packrat's fixed instructions, the model name and the API key, if you set one

User details, workspace names, tags, containers and locations are never sent. If a suggested tag matches one you already have, apart from capitals, Packrat uses yours. Requests go only to `PACKRAT_MODEL_URL`; redirects are not followed.

## Connect an AI assistant

Packrat has a built-in MCP server at `/mcp`, so an assistant such as [Claude Code](https://code.claude.com/docs/en/mcp) can use your inventory. There is nothing to set up on the server.

1. Open Packrat at an address the assistant's computer can reach, such as `http://192.168.1.5:3000`. The command in step 3 uses this address.
2. On the Account page, create an access token. "View only" lets the assistant look things up. "View and edit" lets it make changes too.
3. Copy the command and run it in a terminal on the assistant's computer. It looks like this:

   ```sh
   claude mcp add --transport http --scope user packrat "http://192.168.1.5:3000/mcp" --header "Authorization: Bearer packrat_..."
   ```

4. Run `claude mcp list` to check that it connects.

Other MCP clients work too if they support Streamable HTTP and custom headers. Give them the same address and `Authorization` header.

The token is shown only once. It works in every workspace you belong to, never allows more than you can do yourself, and lasts until you revoke it on the Account page. Signing out does not affect it. To replace one, run `claude mcp remove --scope user packrat` before adding the new one.

Plain HTTP sends the token unencrypted, so anyone who can watch the network can copy it. Use plain HTTP only on a network you trust, and HTTPS everywhere else.

## Develop

You need Docker and [just](https://just.systems). `nix develop` provides everything else. Without Nix, install stable Rust with the `wasm32-unknown-unknown` target, the [Dioxus CLI](https://dioxuslabs.com/learn/0.7/getting_started/), the Tailwind CSS 4 CLI and `lsof`.

```sh
docker compose up -d postgres
just dev
```

This starts the API on port 3000 and the web app with live reload. The API applies database migrations when it starts.

To build and run the whole thing in Docker instead, use `docker compose up --build`.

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
| `PACKRAT_MODEL_URL` | Unset | Base URL of an OpenAI-style API, such as `http://localhost:11434/v1`. Set it with `PACKRAT_MODEL_NAME` to turn on suggestions |
| `PACKRAT_MODEL_NAME` | Unset | Model to use, such as `qwen3-vl:8b-instruct` |
| `PACKRAT_MODEL_API_KEY` | Unset | Sent to the model server as a bearer token |
| `PACKRAT_MODEL_TIMEOUT_SECONDS` | `120` | How long to wait for a suggestion |
| `RUST_LOG` | `info,tower_http=debug,rmcp=warn` | Log filter |

## Layout

| Path | Contents |
|---|---|
| `crates/packrat_domain` | Domain model, with no IO |
| `crates/packrat_application` | Use cases, and the ports they depend on |
| `crates/packrat_infrastructure` | Postgres and model adapters, and migrations |
| `crates/packrat_api` | HTTP API and MCP server |
| `crates/packrat_ui` | Separate Cargo workspace for the web, desktop and mobile apps |
