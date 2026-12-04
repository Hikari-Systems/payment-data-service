use crate::models::payment_event;
use crate::AppState;
use actix_web::{web, HttpResponse};
use serde::Deserialize;
use uuid::Uuid;

// eventData arrives as a JSON-encoded string — the TS client does JSON.stringify before sending.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateBody {
    provider_event_id: String,
    event_data: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpdateBody {
    provider_event_id: String,
    event_data: String,
}

async fn get_by_id(
    state: web::Data<AppState>,
    path: web::Path<Uuid>,
) -> actix_web::Result<HttpResponse> {
    let row = payment_event::get_by_id(&state.pool, path.into_inner())
        .await
        .map_err(actix_web::error::ErrorInternalServerError)?;

    Ok(match row {
        Some(e) => HttpResponse::Ok().json(e),
        None => HttpResponse::NoContent().finish(),
    })
}

async fn create(
    state: web::Data<AppState>,
    body: web::Json<CreateBody>,
) -> actix_web::Result<HttpResponse> {
    let event_data: serde_json::Value =
        serde_json::from_str(&body.event_data).map_err(actix_web::error::ErrorBadRequest)?;

    let saved = payment_event::create(&state.pool, &body.provider_event_id, &event_data)
        .await
        .map_err(actix_web::error::ErrorInternalServerError)?;

    Ok(HttpResponse::Created().json(saved))
}

async fn update(
    state: web::Data<AppState>,
    path: web::Path<Uuid>,
    body: web::Json<UpdateBody>,
) -> actix_web::Result<HttpResponse> {
    let event_data: serde_json::Value =
        serde_json::from_str(&body.event_data).map_err(actix_web::error::ErrorBadRequest)?;

    let saved = payment_event::update(
        &state.pool,
        path.into_inner(),
        &body.provider_event_id,
        &event_data,
    )
    .await
    .map_err(actix_web::error::ErrorInternalServerError)?;

    Ok(HttpResponse::Ok().json(saved))
}

pub fn configure(cfg: &mut web::ServiceConfig) {
    cfg.route("/api/paymentEvent/{id}", web::get().to(get_by_id))
        .route("/api/paymentEvent", web::post().to(create))
        .route("/api/paymentEvent/{id}", web::put().to(update));
}
