//! Scheduled job: re-checks STK pushes whose callback never arrived.
//! Run from cron / a platform scheduler: `reconcile-mpesa`.

use wallet_system_api::config::Config;
use wallet_system_api::mpesa::MpesaService;
use wallet_system_api::state::AppState;
use wallet_system_api::{connect, init_tracing};

#[tokio::main]
async fn main() {
    dotenvy::dotenv().ok();
    init_tracing();
    let config = Config::from_env().unwrap_or_else(|e| {
        eprintln!("configuration error: {e}");
        std::process::exit(1);
    });
    let batch = config.mpesa_reconcile_batch_size;
    let pool = connect(&config.database_url).await.unwrap_or_else(|e| {
        eprintln!("database connection failed: {e}");
        std::process::exit(1);
    });
    let state = AppState::new(pool.clone(), config);
    let service = MpesaService::new(pool, state.config.clone(), state.http.clone());
    match service.reconcile_pending_payments(batch).await {
        Ok(summary) => {
            println!("{}", serde_json::to_string(&summary).unwrap_or_default());
            if summary.errors > 0 {
                std::process::exit(1);
            }
        }
        Err(e) => {
            eprintln!("M-Pesa reconciliation failed: {e}");
            std::process::exit(1);
        }
    }
}
