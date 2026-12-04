# CLAUDE.md — payment-data-service-rs

Guidance for AI assistants working on this codebase.

---

## What this service does

Logs and retrieves Stripe (or other payment processor) webhook events and user payment state.
Exposes a REST API over PostgreSQL. No S3, no external HTTP calls, no file I/O beyond the database.
This is a Rust/actix-web rewrite of the original TypeScript/Express/Knex service and must remain a drop-in replacement (all API endpoints, JSON keys, and response shapes are identical).

---

## Codebase map

```
src/
  main.rs                         — startup: config load, pool build, Knex→sqlx state transfer, migrations, server bind
  config.rs                       — AppConfig loader: config.json → /sandbox/config.json overlay → env vars
  routes/                         — actix handlers: parse the request, call a model fn, shape the response (no SQL)
    mod.rs                        — registers all route groups
    payment_event.rs              — payment event CRUD; eventData arrives as a JSON string
    user_payment_state.rs         — user payment state CRUD; byUserId/byUserIdAndSku; ISO-8601 timestamp parsing
  models/                         — entities and all their SQL (sqlx, HTTP-agnostic); one `db.<entity>.<op>` span per fn
    payment_event.rs              — PaymentEvent row + PAYMENT_EVENT_COLUMNS; eventData as JSONB
    user_payment_state.rs         — UserPaymentState row + USER_PAYMENT_STATE_COLUMNS; UserPaymentStateInput
migrations/
  0001_baseline.sql               — both tables consolidated, IF NOT EXISTS throughout
config.json                       — default config baked into the image
static/
  index.html                      — embedded via include_str! at compile time
```

---

## Critical implementation decisions

### Config loading (`config.rs`)
**Do not use the `config` crate.** It normalises JSON keys to lowercase, which breaks `camelCase` fields. Config is loaded via `hs_utils::config::load_layered_value()`:
1. `/app/config.json` if present, else `config.json` in the working directory (baked defaults)
2. `${CONFIG_PATH:-/sandbox}/config.json` (deep-merged overlay; ignored if absent, a startup error if malformed)
3. Env vars with `__` separator, exact camelCase path segments (e.g. `db__host`, `log__level`)
4. `[SECRET]:/path` indirections resolved last, so an env override can carry one (e.g. `server__apiKey=[SECRET]:/run/secrets/…`)

### API key (`server.apiKey`)
Everything under `/api` sits in a `web::scope("/api")` wrapped in `hs_utils::middleware::ApiKey` (see `configure_app` in `main.rs`): a request whose `X-Api-Key` header doesn't equal `server.apiKey` gets 401. `/healthcheck` and `/` stay open (the Docker HEALTHCHECK sends no key). An empty key (the committed default) leaves `/api` open and logs a warning at startup, so the code can deploy before the fleet secret has the key. There are no third-party callers (no Stripe webhook route): the controller receives webhooks and calls this service, so it must send `X-Api-Key`.

### Shared utilities (`hs_utils` v0.2.2)
All shared infrastructure comes from `hs-utils-rs` via `git+tag` reference — never a path dep. Modules used:
- `hs_utils::config` — config loading helpers (`prepare_config`, `apply_env_overrides`, `deep_merge`)
- `hs_utils::db` — `DbConfig` struct, `build_pool()`
- `hs_utils::healthcheck` — `check_subcommand(port)` (stdlib TCP, no curl in container)
- `hs_utils::logging` — `init(level)`
- `hs_utils::middleware` — `timing()` middleware
- `hs_utils::server` — `run(port, factory)`

### Knex → sqlx state transfer (`main.rs: transfer_knex_state`)
On first boot against a Knex-migrated database, `transfer_knex_state(&pool)` runs before `sqlx::migrate!().run()`:

1. If `knex_migrations` table does not exist → fresh DB, do nothing (sqlx runs baseline normally).
2. If `knex_migrations` exists but the final TS migration (`202504181501_customerid`) is absent → bail with error.
3. Otherwise: `CREATE TABLE IF NOT EXISTS _sqlx_migrations (...)`, then insert a synthetic row for version 1 using the **checksum extracted from the embedded migrator**, so future checksum validation passes.

Idempotent: safe on every boot; re-runs are no-ops.

### Route registration (`routes/mod.rs`)
Route paths in `routes/*.rs` are relative to the `/api` scope in `main.rs` (e.g. `/paymentEvent/{id}` serves `/api/paymentEvent/{id}`). **Never use `web::scope("")`** (an empty scope swallows 404s).

Route order is critical in `user_payment_state.rs` — specific paths must come before the wildcard `{id}`:
1. `/byUserIdAndSku/{userId}/{sku}` — FIRST
2. `/byUserId/{userId}` — SECOND
3. `/{id}` — LAST

### sqlx queries
Use **runtime queries** (`query_as::<_, Row>(sql).bind(value)`) not compile-time macros (`query_as!`). The macro requires `DATABASE_URL` at compile time, which breaks Docker builds without a live database.

### JSONB column (`event_data`)
- `event_data: serde_json::Value` annotated `#[sqlx(json)]` on the `PaymentEvent` FromRow struct
- The client sends `eventData` as a JSON-encoded **string** — `serde_json::from_str` in the handler before inserting
- Bind for INSERT/UPDATE: `sqlx::types::Json(&parsed_value)`

### Timestamps
All timestamp columns are `TIMESTAMP WITH TIME ZONE` (`TIMESTAMPTZ`) — despite Knex docs suggesting otherwise, the actual Knex-created columns in this database are TIMESTAMPTZ. Use `chrono::DateTime<Utc>` (not `NaiveDateTime`) for all timestamp fields. Client sends ISO-8601 strings with timezone offset (e.g. `"2025-01-01T00:00:00.000Z"`); parse with `DateTime::parse_from_rfc3339` then `.with_timezone(&Utc)`. Bare naive datetime strings (no tz) are treated as UTC via `.and_utc()`.

### Static files
`static/index.html` is embedded in the binary via `include_str!("../static/index.html")` at compile time. It does NOT need to be copied into the runtime Docker image. The `COPY static ./static` step in the Dockerfile must occur in the builder stage before `cargo build`.

---

## Response codes

| Endpoint | Code |
|---|---|
| GET (found) | 200 |
| POST | 201 |
| PUT | 200 |
| GET (not found) | 204 |

---

## Database schema (PostgreSQL snake_case names)

Knex's `wrapIdentifier` converted camelCase identifiers to snake_case in the original service.

| Logical name | Postgres table |
|---|---|
| paymentEvent | `payment_event` |
| userPaymentState | `user_payment_state` |

---

## Docker build notes

Two-stage build (no native deps beyond `ca-certificates`):
1. **`deps`** (`rust:1-bookworm`) — stub `src/main.rs` (`fn main(){}`) compiled to cache all dependencies as a Docker layer. Binary name to remove is `server` (the `[[bin]] name` from Cargo.toml).
2. **`builder`** — real source + `static/` + `migrations/` compiled on top of the cached dep layer.
   The deps stage also runs `cargo test --release --no-run` (dev-dependencies such as archunit are cached); the builder copies `tests/` + `config.json` and runs `cargo test --release --locked --test architecture` after the real build, so an architecture violation fails the image.
3. **`runtime`** (`debian:bookworm-slim`) — binary, migrations, `config.json` only. Runs as unprivileged `appuser`. Container runs `read_only: true`; requires `tmpfs: [/tmp, /run]`.

Cold build: ~25–35 min. Subsequent builds with dep-cache layer hit: ~2 min.

---

## Adding new endpoints

1. Put the SQL in `src/models/<entity>.rs` (one `pub async fn` per operation, each a `db.<entity>.<op>` span, taking `&PgPool`, or a `&mut sqlx::Transaction` if a route ever needs several statements in one transaction) and call it from a handler in the relevant `routes/` file. The architecture guards reject any SQL or sqlx in `routes/**`.
2. Register the route in that file's `configure()`, placing static paths before wildcard `{id}` paths.
3. If a new migration is needed, add `000N_description.sql` to `migrations/`; never edit `0001_baseline.sql` after deployment.

---

## Running tests

```
cargo test
cargo test --test architecture   # architecture guards only
cargo clippy --all-targets --all-features -- -D warnings
```

## Architecture guards

**Archetype: data service.** It owns a Postgres database (schema in
`migrations/`, applied at startup with `sqlx::migrate!`) and presents REST
operations on its entities (payment event, user payment state). A leaf backing service: no sessions,
no user identity (API-key auth only), no GraphQL, no outbound calls.
Controllers and MCP servers enforce different rules; see the `hs-rust-archunit`
skill.

`tests/architecture.rs` uses ArchUnitRust (`archunit` dev-dependency). The
Dockerfile runs it, so a violation fails the image build. It enforces:

- **Layers:** `routes/**` (actix-web REST) → `models/**` (entities + SQL),
  never the reverse. Routes otherwise name only the root's `AppState { PgPool }`
  (`crate::AppState`); models depend on no other layer. `config.rs` is a leaf only
  `main.rs` uses. `main.rs` is the composition root (pool, Knex transfer,
  `migrate!`, `AppState`, root page, server) and sits outside every layer. No
  cycles.
- **Crate confinement:** sqlx only in `main.rs` and `models/**`; routes hold no
  SQL text and no sqlx. actix-web only in `routes/**` and `main.rs` (models are
  HTTP-agnostic). tokio
  only in `main.rs`. hs_utils only in `main.rs`/`config.rs`. Banned: axum,
  async-graphql, rmcp, session/identity (Kratos/Hydra, session stores, JWT),
  reqwest/outbound HTTP, other DB/cache crates.
- **12-factor:** env access only in `config.rs`/`main.rs`. No hard-coded URLs in
  routes. No filesystem writes (reads only in `config.rs`; the root page is
  `include_str!`). No shared
  mutable statics. Only `main.rs` binds a port. Shutdown: `hs_utils::server::run` (actix's graceful SIGTERM drain), then `flush_otel` drops the OTel guard under a 5 s deadline. No `println!` outside
  `main.rs`. No file-logging crates.
- **Observability contract:** `hs_utils::otel::init` at startup; every request is
  a server span (`.wrap(hs_utils::otel::actix_trace())`); every entity operation
  is a `#[tracing::instrument(skip_all, name = "db.<entity>.<op>",
  fields(db.system.name = "postgresql"))]` span (every `pub async fn` in
  `models/**`); each spawned task carries a
  span (`.instrument(..)` / `.in_current_span()`); `config.json` declares
  `otel.serviceName`.

If a change trips a guard, fix the design rather than the test. Loosen a rule only
as a deliberate, reviewed decision.

---

## Design constraint: no `SELECT *` / `RETURNING *`

Every query names its columns. sqlx caches each prepared statement per pooled connection
with the table's shape at that moment; when a migration adds or drops a column, an
instance still running the old code (mid rolling deploy) fails every `*` query with
`cached plan must not change result type` (hs-deploy, HIK-667, 2026-10-26).

- Each table's full-row column list is one `*_COLUMNS` constant beside its model struct,
  used via `format!` in every query that returns that row.
- Every query that replaced a `SELECT *` / `RETURNING *` carries a comment saying why it is
  not `*` and that its column list must stay in sync with the table's full column list.
  Keep that comment on new queries too.
- **When a migration adds a column, add it to that table's `*_COLUMNS` constant (and any
  inline column list commented as above) and to the struct in the same change.**

---

## Instrumented calls (hs-utils otel)

Traces and metrics come from hs-utils' `otel` module (this repo is on v0.37.2, features `otel-actix` and
`http-client`). All of it is inert until `otel.enabled` is set, so it can land before a Collector or Honeycomb
key exists. The full reference is hs-utils' `CLAUDE.md`.

**What is wired here:** `otel::init` in `main.rs` (the guard is dropped under a 5 s deadline after actix stops on
SIGTERM / SIGINT), `actix_trace()` on the `App`, a `db.<entity>.<op>` span on each model function in `models/**`, `db.slowqueryms: 250`, and `clippy.toml`. No path carries personal
data (ids are UUIDs), so no path redactor is installed: add one before any route takes an email or similar in a
segment. Customer, price and product ids travel in bodies only; keep them, and card or amount details, out of
span names, fields and info-level log lines.

**Startup.**
- `let _otel = hs_utils::otel::init(&log_level, &cfg.otel)?;` replaces `logging::init`, with the same level
  string. Call it inside the runtime and hold `_otel` for the whole of `main`; dropping it flushes the
  exporters.
- Add `#[serde(default)] pub otel: hs_utils::otel::OtelConfig` to the config, and ship
  `"otel": { "enabled": "false", "serviceName": "payment-data-service" }` in `config.json`.
- `.wrap(hs_utils::otel::actix_trace())` on the `App`, in place of `.wrap(hs_utils::middleware::timing())`
  (feature `otel-actix`). It names spans by route template and adopts the caller's `traceparent`.
- **A path segment that is a credential** (`/hooks/{token}`, a magic-link token): install a redactor before
  serving, `hs_utils::otel::set_path_redactor(redact_fn)`. The layer records the concrete `url.path` otherwise.
  Replacing a hand-rolled `TraceLayer` that redacted paths means moving its redaction here.

**Outbound HTTP: `.send_traced()`, never `.send()`.**
```rust
use hs_utils::http_client::SendTraced as _;
let resp = state.http.get(&url).header("X-Api-Key", &key).send_traced().await?;
```
- It records the call as a client span with status and duration, with query values redacted.
- With `otel`, it sends `traceparent`, so the service on the other end continues this trace. A bare `.send()` is
  a call no trace can see, and starts an unconnected trace on the far side.
- **A URL that is its own credential** uses `.send_traced_opaque()`, which records only `scheme://host:port`.
  That covers Slack and Discord webhooks, a user-supplied target, and an MCP server URL with a key in it.
- Needs the hs-utils feature `http-client`.
- Once every call is converted, add a `clippy.toml` so new code can't drop out of the trace:
```toml
disallowed-methods = [
    { path = "reqwest::RequestBuilder::send", reason = "use .send_traced() (hs_utils::http_client::SendTraced) so the call is traced and carries traceparent" },
]
```

**Queries.**
- sqlx already logs each statement (target `sqlx::query`, SQL text without bind values).
- For a span per repository call, use `#[tracing::instrument(skip_all, name = "db.<operation>",
  fields(db.system.name = "postgresql"))]`.
- `db.slowqueryms` sets the slow-statement warning (default 1000).

**Name operations, never data.**
- Span names, `client_span`'s system and operation, and metric labels are constants from code.
- No ids, emails, keys, tokens or SQL literals: spans go to a third-party store, and every distinct value is a
  new series there.
- If you need a value, record it as a field in the handler, where a reviewer can see it.

**Metrics need no extra code.** `otel::init` and the layers above report:
- request durations and in-flight requests, by route;
- outbound latency, by host;
- DB pool use;
- process and container CPU, memory, I/O and pressure stall (the container's iowait).

Set `otel__metricsEnabled: "false"` to keep traces only.
