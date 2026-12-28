// SPDX-License-Identifier: LGPL-3.0-only
//! Configuración: valores de `config.json` incluidos en la app, que se pueden
//! sustituir con otro `config.json` en la carpeta de datos.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result};
use serde::Deserialize;
use serde_json::Value;

const DEFAULTS: &str = include_str!("../config.json");

#[derive(Clone, Debug, Deserialize)]
pub struct Config {
    pub microsoft_client_id: String,
    pub min_mc_version: String,
    pub max_mc_version: String,
    pub fabric_loader_version: String,
    /// Por versión de Minecraft: solo las que tienen Vivecraft de Forge para Quest.
    pub forge: BTreeMap<String, ForgeBuild>,
    pub jre_url: String,
    pub jre_sha256: String,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub game_client_class: String,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub updater_class: String,
    /// `usuario/repositorio` de GitHub con las publicaciones. Vacío: sin actualizaciones.
    pub update_repo: String,
    pub log_max_bytes: u64,
    pub log_keep_files: usize,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ForgeBuild {
    /// `<Minecraft>-<Forge>`.
    pub version: String,
    pub installer_sha256: String,
}

impl Config {
    pub fn load(data_dir: &Path) -> Result<Self> {
        let mut base: Value =
            serde_json::from_str(DEFAULTS).context("config.json incluido no válido")?;
        let path = data_dir.join("config.json");
        if path.exists() {
            let text = std::fs::read_to_string(&path)?;
            let custom: Value = serde_json::from_str(&text)
                .with_context(|| format!("{} no es un JSON válido", path.display()))?;
            if let (Value::Object(base), Value::Object(custom)) = (&mut base, custom) {
                base.extend(custom);
            }
        }
        serde_json::from_value(base).context("config.json tiene campos no válidos")
    }

    pub fn forge(&self, mc_version: &str) -> Result<&ForgeBuild> {
        self.forge
            .get(mc_version)
            .with_context(|| format!("no hay Vivecraft de Forge para Quest en la {mc_version}"))
    }

    /// Client ID real, o `None` si sigue el texto de ejemplo.
    pub fn client_id(&self) -> Option<&str> {
        let id = self.microsoft_client_id.trim();
        (!id.is_empty() && id != "TU_CLIENT_ID").then_some(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_config_overrides_only_its_fields() {
        let dir = tempfile::tempdir().unwrap();
        assert!(Config::load(dir.path()).unwrap().client_id().is_none());
        std::fs::write(
            dir.path().join("config.json"),
            r#"{"microsoft_client_id":"abc"}"#,
        )
        .unwrap();
        let config = Config::load(dir.path()).unwrap();
        assert_eq!(config.client_id(), Some("abc"));
        assert_eq!(config.max_mc_version, "1.21.11");
    }
}
