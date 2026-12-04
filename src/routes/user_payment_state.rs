use crate::models::user_payment_state::{self, UserPaymentStateInput};
use crate::AppState;
use actix_web::{web, HttpResponse};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use uuid::Uuid;

// Timestamps arrive as ISO-8601 strings (e.g. "2025-01-01T00:00:00.000Z").
// Create (POST) and update (PUT) take the same body.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Body {
    user_id: Uuid,
    sku: String,
    provider_product_id: String,
    provider_price_id: String,
    customer_id: String,
    plan: String,
    paid_at: String,
    expires_at: String,
    refunded_at: Option<String>,
}

fn parse_dt(s: &str) -> actix_web::Result<DateTime<Utc>> {
    // Columns are TIMESTAMPTZ — parse as DateTime<Utc>.
    chrono::DateTime::parse_from_rfc3339(s)
        .map(|dt| dt.with_timezone(&Utc))
        .or_else(|_| {
            chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f")
                .or_else(|_| chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S"))
                .map(|ndt| ndt.and_utc())
        })
        .map_err(actix_web::error::ErrorBadRequest)
}

fn parse_opt_dt(s: Option<&str>) -> actix_web::Result<Option<DateTime<Utc>>> {
    match s.filter(|s| !s.trim().is_empty()) {
        Some(s) => parse_dt(s).map(Some),
        None => Ok(None),
    }
}

/// The writable fields of a create/update body, timestamps parsed (400 on a bad one).
fn input_from(body: &Body) -> actix_web::Result<UserPaymentStateInput<'_>> {
    Ok(UserPaymentStateInput {
        user_id: body.user_id,
        sku: &body.sku,
        provider_product_id: &body.provider_product_id,
        provider_price_id: &body.provider_price_id,
        customer_id: &body.customer_id,
        plan: &body.plan,
        paid_at: parse_dt(&body.paid_at)?,
        expires_at: parse_dt(&body.expires_at)?,
        refunded_at: parse_opt_dt(body.refunded_at.as_deref())?,
    })
}

async fn get_by_id(
    state: web::Data<AppState>,
    path: web::Path<Uuid>,
) -> actix_web::Result<HttpResponse> {
    let row = user_payment_state::get_by_id(&state.pool, path.into_inner())
        .await
        .map_err(actix_web::error::ErrorInternalServerError)?;

    Ok(match row {
        Some(r) => HttpResponse::Ok().json(r),
        None => HttpResponse::NoContent().finish(),
    })
}

async fn get_by_user_id(
    state: web::Data<AppState>,
    path: web::Path<Uuid>,
) -> actix_web::Result<HttpResponse> {
    let rows = user_payment_state::get_by_user_id(&state.pool, path.into_inner())
        .await
        .map_err(actix_web::error::ErrorInternalServerError)?;

    Ok(HttpResponse::Ok().json(rows))
}

async fn get_by_user_id_and_sku(
    state: web::Data<AppState>,
    path: web::Path<(Uuid, String)>,
) -> actix_web::Result<HttpResponse> {
    let (user_id, sku) = path.into_inner();
    let rows = user_payment_state::get_by_user_id_and_sku(&state.pool, user_id, &sku)
        .await
        .map_err(actix_web::error::ErrorInternalServerError)?;

    Ok(HttpResponse::Ok().json(rows))
}

async fn create(
    state: web::Data<AppState>,
    body: web::Json<Body>,
) -> actix_web::Result<HttpResponse> {
    let input = input_from(&body)?;

    let saved = user_payment_state::create(&state.pool, &input)
        .await
        .map_err(actix_web::error::ErrorInternalServerError)?;

    Ok(HttpResponse::Created().json(saved))
}

async fn update(
    state: web::Data<AppState>,
    path: web::Path<Uuid>,
    body: web::Json<Body>,
) -> actix_web::Result<HttpResponse> {
    let input = input_from(&body)?;

    let saved = user_payment_state::update(&state.pool, path.into_inner(), &input)
        .await
        .map_err(actix_web::error::ErrorInternalServerError)?;

    Ok(HttpResponse::Ok().json(saved))
}

pub fn configure(cfg: &mut web::ServiceConfig) {
    // CRITICAL: specific paths before the /{id} wildcard — actix-web matches in order.
    cfg.route(
        "/api/userPaymentState/byUserIdAndSku/{userId}/{sku}",
        web::get().to(get_by_user_id_and_sku),
    )
    .route(
        "/api/userPaymentState/byUserId/{userId}",
        web::get().to(get_by_user_id),
    )
    .route("/api/userPaymentState/{id}", web::get().to(get_by_id))
    .route("/api/userPaymentState", web::post().to(create))
    .route("/api/userPaymentState/{id}", web::put().to(update));
}
