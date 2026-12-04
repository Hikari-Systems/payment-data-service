mod config;
mod models;
mod routes;

use actix_web::web;
use hs_utils::middleware::ApiKey;

pub struct AppState {
    pub pool: sqlx::PgPool,
}

#[tracing::instrument(skip_all, name = "db.migrate.transfer_knex_state", fields(db.system.name = "postgresql"))]
async fn transfer_knex_state(pool: &sqlx::PgPool) -> anyhow::Result<()> {
    const FINAL_KNEX_MIGRATION: &str = "202504181501_customerid";

    let knex_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (
            SELECT 1 FROM information_schema.tables
            WHERE table_schema = 'public' AND table_name = 'knex_migrations'
        )",
    )
    .fetch_one(pool)
    .await?;

    if !knex_exists {
        return Ok(());
    }

    let fully_migrated: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM knex_migrations WHERE name LIKE $1)")
            .bind(format!("{}%", FINAL_KNEX_MIGRATION))
            .fetch_one(pool)
            .await?;

    if !fully_migrated {
        anyhow::bail!(
            "knex_migrations table exists but the final migration ({}) is not present. \
             The TypeScript service has not finished migrating this database. \
             Bring the TS service up to complete migrations before switching to Rust.",
            FINAL_KNEX_MIGRATION
        );
    }

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS _sqlx_migrations (
            version        BIGINT PRIMARY KEY,
            description    TEXT NOT NULL,
            installed_on   TIMESTAMPTZ NOT NULL DEFAULT NOW(),
            success        BOOL NOT NULL,
            checksum       BYTEA NOT NULL,
            execution_time BIGINT NOT NULL
        )",
    )
    .execute(pool)
    .await?;

    let already_done: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM _sqlx_migrations WHERE version = 1)")
            .fetch_one(pool)
            .await?;

    if already_done {
        return Ok(());
    }

    let migrator = sqlx::migrate!("./migrations");
    let baseline = migrator
        .migrations
        .iter()
        .find(|m| m.version == 1)
        .expect("baseline migration (0001) not found in embedded migrator");

    sqlx::query(
        "INSERT INTO _sqlx_migrations
             (version, description, installed_on, success, checksum, execution_time)
         VALUES ($1, $2, NOW(), true, $3, 0)",
    )
    .bind(baseline.version)
    .bind(baseline.description.as_ref())
    .bind(baseline.checksum.as_ref())
    .execute(pool)
    .await?;

    tracing::info!(
        "Knex → sqlx migration state transferred: baseline (v{}) marked as applied",
        baseline.version
    );
    Ok(())
}

async fn index() -> impl actix_web::Responder {
    actix_web::HttpResponse::Ok()
        .content_type("text/html; charset=utf-8")
        .body(include_str!("../static/index.html"))
}

#[derive(serde::Deserialize)]
struct HealthQuery {
    deps: Option<String>,
}

/// `GET /healthcheck` → `OK` (cheap liveness probe the Docker HEALTHCHECK
/// subcommand hits). `?deps=true` additionally runs `SELECT 1` against the
/// database, returning 503 when the pool is unhealthy.
async fn healthcheck(
    state: actix_web::web::Data<AppState>,
    q: actix_web::web::Query<HealthQuery>,
) -> actix_web::HttpResponse {
    let want_deps = matches!(q.deps.as_deref(), Some("true") | Some("1"));
    if !want_deps {
        return actix_web::HttpResponse::Ok().body("OK");
    }
    match sqlx::query("SELECT 1").fetch_one(&state.pool).await {
        Ok(_) => actix_web::HttpResponse::Ok().body("OK"),
        Err(e) => {
            tracing::error!("healthcheck db query failed: {e}");
            actix_web::HttpResponse::ServiceUnavailable().body("db down")
        }
    }
}

/// Every route. `/healthcheck` and the root page stay open (the Docker HEALTHCHECK probe sends
/// no key); everything under `/api` needs `X-Api-Key` to equal `server.apiKey`, or 401. An
/// empty key lets `/api` through (with a warning), so the code can deploy before the secret.
/// A non-empty scope, so it doesn't swallow 404s the way `web::scope("")` would.
fn configure_app(cfg: &mut web::ServiceConfig, api_key: &str) {
    cfg.route("/healthcheck", web::get().to(healthcheck))
        .route("/", web::get().to(index))
        .service(
            web::scope("/api")
                .wrap(ApiKey(api_key.to_string()))
                .configure(routes::configure),
        );
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cfg = config::load().expect("Failed to load config");

    hs_utils::healthcheck::check_subcommand(cfg.server.port);

    // Replaces logging::init (it installs the same stdout layer). Held for the
    // whole of main: dropping it flushes the span and metric exporters.
    let otel = hs_utils::otel::init(&cfg.log.level, &cfg.otel)?;

    if cfg.server.api_key.trim().is_empty() {
        tracing::warn!("server.apiKey is empty: /api is unauthenticated");
    }

    let pool = hs_utils::db::build_pool(&cfg.db).await?;
    transfer_knex_state(&pool).await?;
    sqlx::migrate!("./migrations").run(&pool).await?;

    let state = web::Data::new(AppState { pool });
    let port = cfg.server.port;
    let api_key = cfg.server.api_key.clone();

    let served = hs_utils::server::run(port, move || {
        actix_web::App::new()
            .app_data(state.clone())
            // A span per request, named by route template, continuing the
            // caller's trace; also request duration and in-flight metrics.
            .wrap(hs_utils::otel::actix_trace())
            .configure(|c| configure_app(c, &api_key))
    })
    .await;

    // actix stops on SIGTERM / SIGINT; flush what the exporters hold before exiting.
    flush_otel(otel).await;
    served
}

/// Seconds the exporters get to flush at shutdown, inside `docker stop`'s 10 s grace period.
const OTEL_FLUSH_SECS: u64 = 5;

/// Drop the otel guard (which flushes the span and metric exporters) under a deadline, so an
/// unreachable endpoint cannot hold the process past `docker stop`'s grace period.
async fn flush_otel(otel: hs_utils::otel::OtelGuard) {
    let flush_started = std::time::Instant::now();
    let flushed = tokio::time::timeout(
        std::time::Duration::from_secs(OTEL_FLUSH_SECS),
        tokio::task::spawn_blocking(move || drop(otel)),
    )
    .await;
    if flushed.is_err() {
        tracing::warn!(
            shutdown.otel_flush_ms = flush_started.elapsed().as_millis(),
            shutdown.otel_flush_timed_out = true,
            "shutdown complete, but the otel flush hit its deadline and spans were dropped"
        );
    } else {
        tracing::info!(
            shutdown.otel_flush_ms = flush_started.elapsed().as_millis(),
            shutdown.otel_flush_timed_out = false,
            "shutdown complete"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use actix_web::{http::StatusCode, test, App};

    const KEY: &str = "test-key";

    /// A pool that never connects: every request below is answered (401, or 400/404 from the
    /// extractors) before a handler reaches the database.
    fn state() -> web::Data<AppState> {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy_with(sqlx::postgres::PgConnectOptions::new());
        web::Data::new(AppState { pool })
    }

    async fn status(api_key: &str, req: test::TestRequest) -> StatusCode {
        let app = test::init_service(
            App::new()
                .app_data(state())
                .configure(|c| configure_app(c, api_key)),
        )
        .await;
        test::call_service(&app, req.to_request()).await.status()
    }

    /// A request the handlers reject without touching the DB (Path<Uuid> fails → 404), so
    /// anything but 401 means the key check let it through.
    fn api_get() -> test::TestRequest {
        test::TestRequest::get().uri("/api/paymentEvent/not-a-uuid")
    }

    #[actix_web::test]
    async fn api_without_a_key_is_401() {
        assert_eq!(status(KEY, api_get()).await, StatusCode::UNAUTHORIZED);
    }

    #[actix_web::test]
    async fn api_with_the_wrong_key_is_401() {
        let req = api_get().insert_header(("X-Api-Key", "wrong"));
        assert_eq!(status(KEY, req).await, StatusCode::UNAUTHORIZED);
        let req = test::TestRequest::post()
            .uri("/api/userPaymentState")
            .insert_header(("X-Api-Key", "wrong"))
            .set_json(serde_json::json!({}));
        assert_eq!(status(KEY, req).await, StatusCode::UNAUTHORIZED);
    }

    #[actix_web::test]
    async fn api_with_the_right_key_reaches_the_routes() {
        let req = api_get().insert_header(("X-Api-Key", KEY));
        assert_eq!(status(KEY, req).await, StatusCode::NOT_FOUND);
        // An invalid body is a 400 from the handler's extractor, so the route is reached.
        let req = test::TestRequest::post()
            .uri("/api/userPaymentState")
            .insert_header(("X-Api-Key", KEY))
            .set_json(serde_json::json!({}));
        assert_eq!(status(KEY, req).await, StatusCode::BAD_REQUEST);
        // PUT on a path GET also uses still routes to the PUT handler (400: eventData isn't JSON).
        let req = test::TestRequest::put()
            .uri("/api/paymentEvent/00000000-0000-0000-0000-000000000001")
            .insert_header(("X-Api-Key", KEY))
            .set_json(serde_json::json!({"providerEventId": "evt", "eventData": "{not json"}));
        assert_eq!(status(KEY, req).await, StatusCode::BAD_REQUEST);
    }

    #[actix_web::test]
    async fn an_empty_key_leaves_api_open() {
        assert_eq!(status("", api_get()).await, StatusCode::NOT_FOUND);
    }

    #[actix_web::test]
    async fn healthcheck_and_root_page_need_no_key() {
        let req = test::TestRequest::get().uri("/healthcheck");
        assert_eq!(status(KEY, req).await, StatusCode::OK);
        let req = test::TestRequest::get().uri("/");
        assert_eq!(status(KEY, req).await, StatusCode::OK);
    }
}
