# syntax=docker/dockerfile:1

ARG RUST_VERSION=1

FROM node:22-bookworm AS tailwind

WORKDIR /repo/crates/packrat_ui/packages/ui

COPY crates/packrat_ui/packages/ui/package.json crates/packrat_ui/packages/ui/package-lock.json ./
RUN npm ci

COPY crates/packrat_ui/packages/ui/input.css ./
COPY crates/packrat_ui/packages/ui/src ./src
COPY crates/packrat_ui/packages/web ../web
COPY crates/packrat_ui/packages/desktop ../desktop
COPY crates/packrat_ui/packages/mobile ../mobile

RUN npm run build

# The prebuilt dx binary needs a newer glibc than bookworm has.
FROM rust:${RUST_VERSION}-trixie AS ui-builder

ARG DIOXUS_CLI_VERSION=0.7.7

RUN apt-get update && apt-get install -y --no-install-recommends \
    build-essential \
    ca-certificates \
    curl \
    git \
    libssl-dev \
    pkg-config \
    && rm -rf /var/lib/apt/lists/*

RUN rustup target add wasm32-unknown-unknown

RUN set -eu; \
    archive="dx-$(uname -m)-unknown-linux-gnu"; \
    cd /tmp; \
    for file in "${archive}.tar.gz" "${archive}.sha256"; do \
        curl -fsSLO "https://github.com/DioxusLabs/dioxus/releases/download/v${DIOXUS_CLI_VERSION}/${file}"; \
    done; \
    sha256sum --check --ignore-missing "${archive}.sha256"; \
    tar -xzf "${archive}.tar.gz" -C /usr/local/bin; \
    rm "${archive}.tar.gz" "${archive}.sha256"; \
    dx --version

WORKDIR /repo/crates/packrat_ui

COPY crates/packrat_ui/ ./

RUN mkdir -p packages/ui/assets
COPY --from=tailwind /repo/crates/packrat_ui/packages/ui/assets/tailwind.css ./packages/ui/assets/tailwind.css

ENV CARGO_TARGET_DIR=/target

# The cached target outlives this checkout, so refresh mtimes or cargo can reuse another checkout's build.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,id=packrat-ui-target,target=/target,sharing=locked \
    find . -type f -exec touch {} + \
    && rm -rf /target/dx/web/release/web/public \
    && dx build --release --debug-symbols=false -p web \
    && cp -r /target/dx/web/release/web/public /ui

FROM rust:${RUST_VERSION}-bookworm AS api-builder

WORKDIR /app

RUN apt-get update && apt-get install -y --no-install-recommends libssl-dev pkg-config \
    && rm -rf /var/lib/apt/lists/*

COPY Cargo.toml Cargo.lock ./
COPY .sqlx ./.sqlx
COPY crates/packrat_domain ./crates/packrat_domain
COPY crates/packrat_application ./crates/packrat_application
COPY crates/packrat_infrastructure ./crates/packrat_infrastructure
COPY crates/packrat_api ./crates/packrat_api

ENV CARGO_TARGET_DIR=/target
ENV SQLX_OFFLINE=true
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,id=packrat-api-target,target=/target,sharing=locked \
    find . -type f -exec touch {} + \
    && cargo build --release --locked -p packrat_api \
    && cp /target/release/packrat_api /packrat_api

FROM debian:bookworm-slim AS runtime

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --no-create-home --uid 65532 packrat

COPY --from=api-builder /packrat_api /usr/local/bin/packrat_api
COPY --from=ui-builder --chown=65532:65532 /ui /srv/packrat/ui

ARG VERSION

ENV LISTEN_ADDR=0.0.0.0:3000
ENV PACKRAT_STATIC_UI=/srv/packrat/ui

USER 65532:65532

EXPOSE 3000

ENTRYPOINT ["/usr/local/bin/packrat_api"]
