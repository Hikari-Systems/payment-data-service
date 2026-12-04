//! Paths are relative to the `/api` scope in main.rs, which carries the `X-Api-Key` check.
//! There are no third-party (e.g. Stripe webhook) routes here: the controller receives
//! webhooks and calls this service with the key, so every route sits behind it.

mod payment_event;
mod user_payment_state;

pub fn configure(cfg: &mut actix_web::web::ServiceConfig) {
    cfg.configure(payment_event::configure)
        .configure(user_payment_state::configure);
}
