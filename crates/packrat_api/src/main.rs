use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use packrat_api::{
    AppState, ModelVars, QueueWorker, build_app, parse_flag, parse_model, parse_origins,
};
use packrat_application::DetailSuggestionPort;
use packrat_infrastructure::{
    BlockingPasswordHasher, BlockingPhotoEditor, ChatApiModel, PostgresAccessTokens,
    PostgresAssetCommand, PostgresAssetQuery, PostgresAuthorizationQuery, PostgresInbox,
    PostgresReadiness, PostgresTags, PostgresTenantCommand, PostgresTenantQuery,
    PostgresUserCommand, PostgresUserQuery, PostgresUserSessionCommand, PostgresUserSessionQuery,
    connect_pool, run_migrations,
};

/// Must stay below Docker's default 10-second stop timeout.
const DRAIN_TIMEOUT: Duration = Duration::from_secs(8);

fn static_ui_dir() -> Option<PathBuf> {
    std::env::var("PACKRAT_STATIC_UI").ok().and_then(|s| {
        let p = PathBuf::from(s);
        if p.is_dir() && p.join("index.html").is_file() {
            Some(p)
        } else {
            tracing::warn!(
                path = %p.display(),
                "PACKRAT_STATIC_UI is set but is not a directory with index.html; serving API routes only"
            );
            None
        }
    })
}

fn setting(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

async fn shutdown_signal() {
    let interrupt = async {
        tokio::signal::ctrl_c()
            .await
            .expect("failed to listen for SIGINT");
    };

    #[cfg(unix)]
    let terminate = async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("failed to listen for SIGTERM")
            .recv()
            .await;
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = interrupt => {}
        () = terminate => {}
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
                tracing_subscriber::EnvFilter::new("info,tower_http=debug,rmcp=warn")
            }),
        )
        .init();

    let database_url = std::env::var("DATABASE_URL")?;
    let listen = std::env::var("LISTEN_ADDR").unwrap_or_else(|_| "127.0.0.1:3000".into());

    let signup_enabled = parse_flag(
        "PACKRAT_SIGNUP_ENABLED",
        setting("PACKRAT_SIGNUP_ENABLED").as_deref(),
        true,
    )?;
    let cors_origins = parse_origins(
        "PACKRAT_CORS_ORIGINS",
        setting("PACKRAT_CORS_ORIGINS").as_deref(),
    )?;

    let model = parse_model(ModelVars {
        url: setting("PACKRAT_MODEL_URL"),
        name: setting("PACKRAT_MODEL_NAME"),
        api_key: setting("PACKRAT_MODEL_API_KEY"),
        timeout_seconds: setting("PACKRAT_MODEL_TIMEOUT_SECONDS"),
    })?
    .map(ChatApiModel::new)
    .transpose()?
    .map(|model| Arc::new(model) as Arc<dyn DetailSuggestionPort>);

    let pool = connect_pool(&database_url).await?;
    run_migrations(&pool).await?;

    let static_ui = static_ui_dir();

    let tags = Arc::new(PostgresTags::new(pool.clone()));
    let inbox = Arc::new(PostgresInbox::new(pool.clone()));
    let access_tokens = Arc::new(PostgresAccessTokens::new(pool.clone()));
    let state = AppState {
        readiness: Arc::new(PostgresReadiness::new(pool.clone())),
        command: Arc::new(PostgresAssetCommand::new(pool.clone())),
        query: Arc::new(PostgresAssetQuery::new(pool.clone())),
        user_command: Arc::new(PostgresUserCommand::new(pool.clone())),
        user_query: Arc::new(PostgresUserQuery::new(pool.clone())),
        user_session_command: Arc::new(PostgresUserSessionCommand::new(pool.clone())),
        user_session_query: Arc::new(PostgresUserSessionQuery::new(pool.clone())),
        access_token_command: access_tokens.clone(),
        access_token_query: access_tokens,
        tenant_command: Arc::new(PostgresTenantCommand::new(pool.clone())),
        tenant_query: Arc::new(PostgresTenantQuery::new(pool.clone())),
        authorization: Arc::new(PostgresAuthorizationQuery::new(pool)),
        tag_command: tags.clone(),
        tag_query: tags,
        draft_command: inbox.clone(),
        draft_query: inbox.clone(),
        group_photo_command: inbox.clone(),
        group_photo_query: inbox.clone(),
        tag_review_command: inbox.clone(),
        tag_review_query: inbox.clone(),
        queue: inbox.clone(),
        photo_query: inbox,
        photo_editor: Arc::new(BlockingPhotoEditor),
        password_hasher: Arc::new(BlockingPasswordHasher::new(
            std::thread::available_parallelism().map_or(1, usize::from),
        )),
        model,
        signup_enabled,
    };

    let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
    let worker = tokio::spawn(QueueWorker::new(&state).run(stop_rx));

    let app = build_app(state, static_ui, cors_origins);

    let listener = tokio::net::TcpListener::bind(&listen).await?;
    tracing::info!("listening on http://{}", listen);

    let (draining_tx, draining_rx) = tokio::sync::oneshot::channel();
    let stop_worker = stop_tx.clone();
    let shutdown = async move {
        shutdown_signal().await;
        tracing::info!("shutdown signal received, finishing in-flight requests");
        let _ = draining_tx.send(());
        stop_worker.send_replace(true);
    };
    let drain_deadline = async move {
        if draining_rx.await.is_err() {
            std::future::pending::<()>().await;
        }
        tokio::time::sleep(DRAIN_TIMEOUT).await;
    };

    let serve = async move {
        let result = axum::serve(listener, app)
            .with_graceful_shutdown(shutdown)
            .await;
        stop_tx.send_replace(true);
        if let Err(err) = worker.await {
            tracing::error!(error = %err, "the draft worker ended early");
        }
        result
    };

    tokio::select! {
        result = serve => result?,
        () = drain_deadline => {
            tracing::warn!("drain timeout reached, dropping remaining requests");
        }
    }

    Ok(())
}
