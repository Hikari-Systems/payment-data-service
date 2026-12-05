//! `payment_event`: a logged payment-processor webhook event, with its payload as JSONB.

use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::PgPool;
use uuid::Uuid;

#[derive(sqlx::FromRow, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PaymentEvent {
    pub id: Uuid,
    pub provider_event_id: String,
    #[sqlx(json)]
    pub event_data: serde_json::Value,
    pub created_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
}

/// Every column `PaymentEvent` reads, in place of `SELECT *` / `RETURNING *` (a `*` statement's
/// cached plan breaks on old instances mid-deploy when a migration changes the table).
/// When a migration adds a column to `payment_event`, add it here and to `PaymentEvent` in the same change.
const PAYMENT_EVENT_COLUMNS: &str = "id, provider_event_id, event_data, created_at, updated_at";

/// The event with this id, or `None`.
#[tracing::instrument(skip_all, name = "db.payment_event.get_by_id", fields(db.system.name = "postgresql"))]
pub async fn get_by_id(pool: &PgPool, id: Uuid) -> sqlx::Result<Option<PaymentEvent>> {
    // Not SELECT *: PAYMENT_EVENT_COLUMNS must stay in sync with payment_event's full column list (cached-plan breakage mid-deploy).
    sqlx::query_as::<_, PaymentEvent>(sqlx::AssertSqlSafe(format!(
        "SELECT {PAYMENT_EVENT_COLUMNS} FROM payment_event WHERE id = $1"
    )))
    .bind(id)
    .fetch_optional(pool)
    .await
}

/// Insert a new event (fresh id, `created_at = NOW()`) and return the stored row.
#[tracing::instrument(skip_all, name = "db.payment_event.create", fields(db.system.name = "postgresql"))]
pub async fn create(
    pool: &PgPool,
    provider_event_id: &str,
    event_data: &serde_json::Value,
) -> sqlx::Result<PaymentEvent> {
    // Not RETURNING *: PAYMENT_EVENT_COLUMNS must stay in sync with payment_event's full column list (cached-plan breakage mid-deploy).
    sqlx::query_as::<_, PaymentEvent>(sqlx::AssertSqlSafe(format!(
        "INSERT INTO payment_event (id, provider_event_id, event_data, created_at)
         VALUES ($1, $2, $3, NOW()) RETURNING {PAYMENT_EVENT_COLUMNS}"
    )))
    .bind(Uuid::new_v4())
    .bind(provider_event_id)
    .bind(sqlx::types::Json(event_data))
    .fetch_one(pool)
    .await
}

/// Overwrite the event's provider id and payload (`updated_at = NOW()`) and return the stored
/// row. `Err(RowNotFound)` when no row has this id.
#[tracing::instrument(skip_all, name = "db.payment_event.update", fields(db.system.name = "postgresql"))]
pub async fn update(
    pool: &PgPool,
    id: Uuid,
    provider_event_id: &str,
    event_data: &serde_json::Value,
) -> sqlx::Result<PaymentEvent> {
    // Not RETURNING *: PAYMENT_EVENT_COLUMNS must stay in sync with payment_event's full column list (cached-plan breakage mid-deploy).
    sqlx::query_as::<_, PaymentEvent>(sqlx::AssertSqlSafe(format!(
        "UPDATE payment_event
         SET provider_event_id = $1, event_data = $2, updated_at = NOW()
         WHERE id = $3 RETURNING {PAYMENT_EVENT_COLUMNS}"
    )))
    .bind(provider_event_id)
    .bind(sqlx::types::Json(event_data))
    .bind(id)
    .fetch_one(pool)
    .await
}
