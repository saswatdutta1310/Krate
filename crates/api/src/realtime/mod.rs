use std::convert::Infallible;
use std::time::Duration;

use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::sse::{Event, KeepAlive, Sse};
use futures_util::stream::{self, Stream};
use serde::{Deserialize, Serialize};
use sqlx::postgres::PgListener;
use sqlx::{PgConnection, PgPool};
use tokio::sync::broadcast;
use uuid::Uuid;

use crate::auth::AuthUser;
use crate::catalog::MoneyDto;
use crate::crates::{load_crate_detail, load_crate_summary};
use crate::error::ApiError;
use crate::state::AppState;

const CRATE_EVENTS_CHANNEL: &str = "crate_events";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CrateEventPayload {
    pub crate_id: Uuid,
    pub version: i32,
    pub state: String,
    pub authorized_seats: i64,
    pub current_unit_price: MoneyDto,
    pub event_type: String,
}

#[derive(Clone)]
pub struct RealtimeHub {
    sender: broadcast::Sender<CrateEventPayload>,
}

impl RealtimeHub {
    pub fn start(pool: PgPool) -> Self {
        let (sender, _) = broadcast::channel(512);
        let tx = sender.clone();

        tokio::spawn(async move {
            loop {
                match PgListener::connect_with(&pool).await {
                    Ok(mut listener) => {
                        if listener.listen(CRATE_EVENTS_CHANNEL).await.is_err() {
                            tokio::time::sleep(Duration::from_millis(500)).await;
                            continue;
                        }
                        while let Ok(notification) = listener.recv().await {
                            if let Ok(payload) =
                                serde_json::from_str::<CrateEventPayload>(notification.payload())
                            {
                                let _ = tx.send(payload);
                            }
                        }
                    }
                    Err(_) => {
                        tokio::time::sleep(Duration::from_millis(500)).await;
                    }
                }
            }
        });

        Self { sender }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<CrateEventPayload> {
        self.sender.subscribe()
    }
}

pub async fn notify_crate_updated(conn: &mut PgConnection, crate_id: Uuid) -> Result<(), ApiError> {
    let summary = load_crate_summary(conn, crate_id).await?;
    let payload = CrateEventPayload {
        crate_id: summary.id,
        version: summary.version,
        state: summary.state,
        authorized_seats: summary.authorized_seats,
        current_unit_price: summary.current_unit_price,
        event_type: "crate.updated".to_string(),
    };
    let json = serde_json::to_string(&payload)
        .map_err(|_| ApiError::internal("failed to serialize crate notification"))?;

    sqlx::query("SELECT pg_notify($1, $2)")
        .bind(CRATE_EVENTS_CHANNEL)
        .bind(json)
        .execute(&mut *conn)
        .await
        .map_err(|_| ApiError::internal("failed to emit crate notification"))?;

    Ok(())
}

fn to_sse_event(payload: &CrateEventPayload) -> Event {
    let data = serde_json::to_string(payload).unwrap_or_else(|_| "{}".to_string());
    Event::default()
        .id(payload.version.to_string())
        .event(payload.event_type.clone())
        .data(data)
}

pub async fn stream_crate_events(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Path(crate_id): Path<Uuid>,
    headers: HeaderMap,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, ApiError> {
    let last_event_id: Option<i32> = headers
        .get("last-event-id")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|s| s.parse::<i32>().ok());

    // Subscribe before reading snapshot so no transition is missed between snapshot and stream.
    let rx = state.realtime.subscribe();

    let mut conn = state
        .pool
        .acquire()
        .await
        .map_err(|_| ApiError::internal("failed to acquire db connection"))?;
    let crate_demo_id: Option<Uuid> =
        sqlx::query_scalar("SELECT demo_id FROM crates WHERE id = $1")
            .bind(crate_id)
            .fetch_optional(&mut *conn)
            .await
            .map_err(|_| ApiError::internal("failed to check crate scope"))?
            .flatten();
    if crate_demo_id != auth_user.demo_id {
        return Err(ApiError::not_found("CRATE_NOT_FOUND", "Crate not found."));
    }
    let detail = load_crate_detail(&mut conn, crate_id).await?;
    let is_member =
        detail.host_id == auth_user.id || detail.seats.iter().any(|s| s.user_id == auth_user.id);
    if !is_member {
        return Err(ApiError::forbidden(
            "FORBIDDEN",
            "You do not have access to this crate.",
        ));
    }

    let initial_payload = match last_event_id {
        Some(last_ver) if last_ver >= detail.version => None,
        _ => Some(CrateEventPayload {
            crate_id: detail.id,
            version: detail.version,
            state: detail.state,
            authorized_seats: detail.authorized_seats,
            current_unit_price: detail.current_unit_price,
            event_type: "crate.updated".to_string(),
        }),
    };

    let last_sent_version = initial_payload
        .as_ref()
        .map(|p| p.version)
        .or(last_event_id)
        .unwrap_or(0);

    let pool = state.pool.clone();

    let event_stream = stream::unfold(
        (rx, initial_payload, last_sent_version, pool, crate_id),
        |(mut rx, mut initial, mut last_ver, pool, crate_id)| async move {
            if let Some(payload) = initial.take() {
                return Some((
                    Ok::<Event, Infallible>(to_sse_event(&payload)),
                    (rx, None, last_ver, pool, crate_id),
                ));
            }

            loop {
                match rx.recv().await {
                    Ok(payload) => {
                        if payload.crate_id == crate_id && payload.version > last_ver {
                            last_ver = payload.version;
                            return Some((
                                Ok(to_sse_event(&payload)),
                                (rx, None, last_ver, pool, crate_id),
                            ));
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        if let Ok(mut conn) = pool.acquire().await {
                            if let Ok(summary) = load_crate_summary(&mut conn, crate_id).await {
                                if summary.version > last_ver {
                                    last_ver = summary.version;
                                    let payload = CrateEventPayload {
                                        crate_id: summary.id,
                                        version: summary.version,
                                        state: summary.state,
                                        authorized_seats: summary.authorized_seats,
                                        current_unit_price: summary.current_unit_price,
                                        event_type: "crate.updated".to_string(),
                                    };
                                    return Some((
                                        Ok(to_sse_event(&payload)),
                                        (rx, None, last_ver, pool, crate_id),
                                    ));
                                }
                            }
                        }
                    }
                    Err(broadcast::error::RecvError::Closed) => return None,
                }
            }
        },
    );

    Ok(Sse::new(event_stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15))))
}
