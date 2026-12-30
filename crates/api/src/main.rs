use api::config::Config;
use api::state::AppState;
use domain::Money;
use psp::authorize_request_amount;
use sqlx::postgres::PgPoolOptions;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config = Config::from_env()?;
    let pool = PgPoolOptions::new()
        .max_connections(10)
        .connect(&config.database_url)
        .await?;

    sqlx::migrate!("../../migrations").run(&pool).await?;
    println!(
        "{}",
        serde_json::json!({ "level": "info", "event": "db.migrated" })
    );

    let sample = Money::try_new(0, "USD")?;
    let _ = authorize_request_amount(&sample);

    let addr = config.api_addr;
    let state = AppState::new(pool.clone(), config);
    let bg_state = state.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(15));
        loop {
            interval.tick().await;
            let _ = api::crates::expire_abandoned_holds(
                &bg_state.pool,
                i64::try_from(domain::crate_sm::IN_FLIGHT_GRACE_SECONDS).unwrap_or(60),
            )
            .await;
            let _ = api::crates::worker::run_deadline_and_capture_tick(&bg_state).await;
            let _ = api::demo::cleanup_expired_demo_sessions(&bg_state.pool).await;
        }
    });
    let app = api::build_router(state);

    let listener = tokio::net::TcpListener::bind(addr).await?;
    println!(
        "{}",
        serde_json::json!({ "level": "info", "event": "api.listening", "addr": addr.to_string() })
    );
    axum::serve(listener, app).await?;
    Ok(())
}
