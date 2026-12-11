use serde::Deserialize;

pub use hs_utils::config::{ServerConfig, LogConfig};

#[derive(Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub server: ServerConfig,
    #[serde(default)]
    pub log: LogConfig,
    pub db: hs_utils::db::DbConfig,
    /// Traces and metrics (hs-utils `otel`). Ships disabled: nothing is
    /// exported until `otel__enabled` is set, with a key or a Collector.
    #[serde(default)]
    pub otel: hs_utils::otel::OtelConfig,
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
