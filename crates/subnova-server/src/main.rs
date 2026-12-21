#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

use subnova_core::{generate_session_token, AppConfig};
use subnova_db::Database;
use subnova_server::state::AppState;
use subnova_server::build_router;
use tokio::net::TcpListener;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info".into()),
        )
        .init();

    let token = std::env::var("SUBNOVA_SESSION_TOKEN")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(generate_session_token);

    let config = AppConfig::load(Some(token.clone()));
    config.ensure_dirs()?;
    let db = Database::open(&config.db_path())?;
    let state = AppState::new(config, db.clone(), None, true);
    let shutdown_token = state.shutdown_token.clone();
    let shutdown_state = state.clone();
    let app = build_router(state);

    let port = std::env::var("SUBNOVA_PORT")
        .ok()
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(8765);
    let addr = format!("127.0.0.1:{port}");
    let listener = TcpListener::bind(&addr).await?;
    let local_addr = listener.local_addr()?;
    tracing::info!("SubNova Server listening on http://{local_addr}");

    axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            let _ = tokio::signal::ctrl_c().await;
            tracing::info!("Shutdown signal received, draining server...");
            shutdown_token.cancel();
            let cancelled_tasks = shutdown_state.task_registry.cancel_all().await;
            tracing::info!("Cancelled {cancelled_tasks} registered background tasks");
            if let Ok(jobs) = shutdown_state.batch_runner.list_jobs().await {
                for j in jobs {
                    if matches!(
                        j.status,
                        subnova_core::BatchJobStatus::Running
                            | subnova_core::BatchJobStatus::Paused
                    ) {
                        let _ = shutdown_state.batch_runner.cancel_batch(&j.id).await;
                    }
                }
            }
        })
        .await?;
    if let Err(e) = db.checkpoint_truncate() {
        tracing::warn!("WAL checkpoint on shutdown failed: {e}");
    }
    Ok(())
}
