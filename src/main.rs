use std::net::SocketAddr;

use axum::ServiceExt;
use wallet_system_api::config::Config;
use wallet_system_api::state::AppState;
use wallet_system_api::{connect, init_tracing, routes, MIGRATOR};

#[tokio::main]
async fn main() {
    dotenvy::dotenv().ok();
    init_tracing();

    let config = Config::from_env().unwrap_or_else(|e| {
        eprintln!("configuration error: {e}");
        std::process::exit(1);
    });
    if config.mpesa.is_none() {
        tracing::warn!("M-Pesa variables are not fully set; /api/mpesa endpoints will answer 503");
    }
    let pool = connect(&config.database_url).await.unwrap_or_else(|e| {
        eprintln!("database connection failed: {e}");
        std::process::exit(1);
    });
    if config.run_migrations {
        MIGRATOR.run(&pool).await.unwrap_or_else(|e| {
            eprintln!("migration failed: {e}");
            std::process::exit(1);
        });
    }

    let port = config.port;
    let app = routes::app(AppState::new(pool, config));
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", port))
        .await
        .expect("bind port");
    tracing::info!("listening on port {port}");
    axum::serve(
        listener,
        ServiceExt::<axum::extract::Request>::into_make_service_with_connect_info::<SocketAddr>(app),
    )
    .with_graceful_shutdown(shutdown())
    .await
    .expect("server error");
}

async fn shutdown() {
    let ctrl_c = async { tokio::signal::ctrl_c().await.ok() };
    #[cfg(unix)]
    let term = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            s.recv().await;
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! { _ = ctrl_c => {}, _ = term => {} }
    tracing::info!("shutting down");
}
