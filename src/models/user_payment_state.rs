//! `user_payment_state`: what a user has paid for (sku, plan, provider ids) and until when.

use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::PgPool;
use uuid::Uuid;

#[derive(sqlx::FromRow, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UserPaymentState {
    pub id: Uuid,
    pub user_id: Uuid,
    pub sku: String,
    pub provider_product_id: String,
    pub provider_price_id: String,
    pub paid_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub created_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
    pub refunded_at: Option<DateTime<Utc>>,
    pub customer_id: String,
    pub plan: String,
}

/// Every column `UserPaymentState` reads, in place of `SELECT *` / `RETURNING *` (a `*` statement's
/// cached plan breaks on old instances mid-deploy when a migration changes the table).
/// When a migration adds a column to `user_payment_state`, add it here and to `UserPaymentState` in the same change.
const USER_PAYMENT_STATE_COLUMNS: &str = "id, user_id, sku, provider_product_id, provider_price_id, paid_at, expires_at, created_at, updated_at, refunded_at, customer_id, plan";

/// The writable fields of a row, as `create` and `update` store them (timestamps already parsed).
pub struct UserPaymentStateInput<'a> {
    pub user_id: Uuid,
    pub sku: &'a str,
    pub provider_product_id: &'a str,
    pub provider_price_id: &'a str,
    pub customer_id: &'a str,
    pub plan: &'a str,
    pub paid_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub refunded_at: Option<DateTime<Utc>>,
}

/// The row with this id, or `None`.
#[tracing::instrument(skip_all, name = "db.user_payment_state.get_by_id", fields(db.system.name = "postgresql"))]
pub async fn get_by_id(pool: &PgPool, id: Uuid) -> sqlx::Result<Option<UserPaymentState>> {
    // Not SELECT *: USER_PAYMENT_STATE_COLUMNS must stay in sync with user_payment_state's full column list (cached-plan breakage mid-deploy).
    sqlx::query_as::<_, UserPaymentState>(sqlx::AssertSqlSafe(format!(
        "SELECT {USER_PAYMENT_STATE_COLUMNS} FROM user_payment_state WHERE id = $1"
    )))
    .bind(id)
    .fetch_optional(pool)
    .await
}

/// Every row for this user, newest first.
#[tracing::instrument(skip_all, name = "db.user_payment_state.get_by_user_id", fields(db.system.name = "postgresql"))]
pub async fn get_by_user_id(pool: &PgPool, user_id: Uuid) -> sqlx::Result<Vec<UserPaymentState>> {
    // Not SELECT *: USER_PAYMENT_STATE_COLUMNS must stay in sync with user_payment_state's full column list (cached-plan breakage mid-deploy).
    sqlx::query_as::<_, UserPaymentState>(sqlx::AssertSqlSafe(format!(
        "SELECT {USER_PAYMENT_STATE_COLUMNS} FROM user_payment_state WHERE user_id = $1 ORDER BY created_at DESC"
    )))
    .bind(user_id)
    .fetch_all(pool)
    .await
}

/// Every row for this user and sku, newest first.
#[tracing::instrument(skip_all, name = "db.user_payment_state.get_by_user_id_and_sku", fields(db.system.name = "postgresql"))]
pub async fn get_by_user_id_and_sku(
    pool: &PgPool,
    user_id: Uuid,
    sku: &str,
) -> sqlx::Result<Vec<UserPaymentState>> {
    // Not SELECT *: USER_PAYMENT_STATE_COLUMNS must stay in sync with user_payment_state's full column list (cached-plan breakage mid-deploy).
    sqlx::query_as::<_, UserPaymentState>(sqlx::AssertSqlSafe(format!(
        "SELECT {USER_PAYMENT_STATE_COLUMNS} FROM user_payment_state WHERE user_id = $1 AND sku = $2 ORDER BY created_at DESC"
    )))
    .bind(user_id)
    .bind(sku)
    .fetch_all(pool)
    .await
}

/// Insert a new row (fresh id, `created_at = NOW()`) and return the stored row.
#[tracing::instrument(skip_all, name = "db.user_payment_state.create", fields(db.system.name = "postgresql"))]
pub async fn create(
    pool: &PgPool,
    input: &UserPaymentStateInput<'_>,
) -> sqlx::Result<UserPaymentState> {
    // Not RETURNING *: USER_PAYMENT_STATE_COLUMNS must stay in sync with user_payment_state's full column list (cached-plan breakage mid-deploy).
    sqlx::query_as::<_, UserPaymentState>(sqlx::AssertSqlSafe(format!(
        "INSERT INTO user_payment_state
         (id, user_id, sku, provider_product_id, provider_price_id,
          customer_id, plan, paid_at, expires_at, refunded_at, created_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, NOW()) RETURNING {USER_PAYMENT_STATE_COLUMNS}"
    )))
    .bind(Uuid::new_v4())
    .bind(input.user_id)
    .bind(input.sku)
    .bind(input.provider_product_id)
    .bind(input.provider_price_id)
    .bind(input.customer_id)
    .bind(input.plan)
    .bind(input.paid_at)
    .bind(input.expires_at)
    .bind(input.refunded_at)
    .fetch_one(pool)
    .await
}

/// Overwrite every writable field of the row (`updated_at = NOW()`) and return the stored row.
/// `Err(RowNotFound)` when no row has this id.
#[tracing::instrument(skip_all, name = "db.user_payment_state.update", fields(db.system.name = "postgresql"))]
pub async fn update(
    pool: &PgPool,
    id: Uuid,
    input: &UserPaymentStateInput<'_>,
) -> sqlx::Result<UserPaymentState> {
    // Not RETURNING *: USER_PAYMENT_STATE_COLUMNS must stay in sync with user_payment_state's full column list (cached-plan breakage mid-deploy).
    sqlx::query_as::<_, UserPaymentState>(sqlx::AssertSqlSafe(format!(
        "UPDATE user_payment_state
         SET user_id = $1, sku = $2, provider_product_id = $3,
             provider_price_id = $4, customer_id = $5, plan = $6,
             paid_at = $7, expires_at = $8, refunded_at = $9,
             updated_at = NOW()
         WHERE id = $10 RETURNING {USER_PAYMENT_STATE_COLUMNS}"
    )))
    .bind(input.user_id)
    .bind(input.sku)
    .bind(input.provider_product_id)
    .bind(input.provider_price_id)
    .bind(input.customer_id)
    .bind(input.plan)
    .bind(input.paid_at)
    .bind(input.expires_at)
    .bind(input.refunded_at)
    .bind(id)
    .fetch_one(pool)
    .await
}
