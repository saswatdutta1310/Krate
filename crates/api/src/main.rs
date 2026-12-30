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

    let sample = Money::try_new(0, "USD")?;
    let _ = authorize_request_amount(&sample);

    let addr = config.api_addr;
    let state = AppState::new(pool, config);
    let app = api::build_router(state);

    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, app).await?;
    Ok(())
}
