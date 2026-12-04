//! Entity operations: the only place that holds SQL. HTTP-agnostic (no actix-web); each
//! `pub async fn` is one entity operation and a `db.<entity>.<op>` span. Handlers in
//! `routes/**` call these and shape the HTTP response.
//!
//! No operation here runs more than one statement, so none takes a transaction: each is a
//! single autocommit statement, exactly as the handlers ran them before the move.

pub mod payment_event;
pub mod user_payment_state;
