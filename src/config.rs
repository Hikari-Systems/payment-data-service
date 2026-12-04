use serde::Deserialize;

#[derive(Deserialize)]
pub struct AppConfig {
    pub server: ServerConfig,
    pub log: LogConfig,
    pub db: hs_utils::db::DbConfig,
    /// Traces and metrics (hs-utils `otel`). Ships disabled: nothing is
    /// exported until `otel__enabled` is set, with a key or a Collector.
    #[serde(default)]
    pub otel: hs_utils::otel::OtelConfig,
}

#[derive(Deserialize)]
pub struct ServerConfig {
    #[serde(deserialize_with = "hs_utils::config::deser_u16_or_str")]
    pub port: u16,
    /// Shared secret expected in `X-Api-Key` on every `/api` route. Empty (the committed
    /// default) lets everything through with a warning, which is fine for `docker compose up`
    /// and never for a deployed stack, where it arrives as `server__apiKey=[SECRET]:/run/secrets/…`.
    #[serde(default, rename = "apiKey")]
    pub api_key: String,
}

#[derive(Deserialize)]
pub struct LogConfig {
    pub level: String,
}

/// base config.json → /sandbox overlay → `__` env overrides → `[SECRET]:` resolution, in that
/// order (hs-utils `load_layered_value`). Resolving secrets after the env overrides is what lets
/// `server__apiKey=[SECRET]:/run/secrets/…` work. Never the `config` crate: it lowercases
/// camelCase keys.
pub fn load() -> anyhow::Result<AppConfig> {
    let root = hs_utils::config::load_layered_value()?;
    Ok(serde_json::from_value(root)?)
}

#[cfg(test)]
mod tests {
    #[test]
    fn committed_config_parses_with_an_empty_api_key() {
        let root = hs_utils::config::load_layered_from("config.json", "/nonexistent").unwrap();
        let cfg: super::AppConfig = serde_json::from_value(root).unwrap();
        assert_eq!(cfg.server.port, 3000);
        assert_eq!(cfg.server.api_key, "");
    }
}
