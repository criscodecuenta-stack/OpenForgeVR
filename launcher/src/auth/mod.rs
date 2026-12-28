// SPDX-License-Identifier: LGPL-3.0-only
//! Cuentas: Microsoft (código de dispositivo) y modo offline.
//!
//! `account.json` guarda solo nombre y UUID. Los tokens van al almacén seguro
//! del sistema y nunca se escriben en los logs.

mod microsoft;
mod token_store;

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use md5::{Digest, Md5};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::paths::write_atomic;

pub use microsoft::DeviceCode;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AccountKind {
    Microsoft,
    Offline,
}

/// Datos públicos de la cuenta: es lo único que ve la interfaz.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Account {
    pub kind: AccountKind,
    pub username: String,
    pub uuid: Uuid,
}

/// Sin `Debug`, para que no pueda acabar en un log por descuido.
#[derive(Clone, Serialize, Deserialize)]
pub struct Tokens {
    pub access: String,
    pub refresh: Option<String>,
    pub expires_at: u64,
}

pub struct Auth {
    file: PathBuf,
    account: Option<Account>,
    tokens: Option<Tokens>,
}

impl Auth {
    pub fn load(data_dir: &Path) -> Self {
        let file = data_dir.join("account.json");
        let account = std::fs::read(&file)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok());
        Self {
            file,
            account,
            tokens: None,
        }
    }

    pub fn account(&self) -> Option<Account> {
        self.account.clone()
    }

    fn set(&mut self, account: Account, tokens: Option<Tokens>) -> Result<Account> {
        write_atomic(&self.file, &serde_json::to_vec_pretty(&account)?)?;
        match &tokens {
            Some(tokens) => {
                if let Err(error) = token_store::save(tokens) {
                    log::warn!("La sesión no se recordará: {error:#}");
                }
            }
            None => token_store::clear(),
        }
        self.account = Some(account.clone());
        self.tokens = tokens;
        Ok(account)
    }

    pub fn login_offline(&mut self, name: &str) -> Result<Account> {
        let name = name.trim();
        let valid = (3..=16).contains(&name.len())
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !valid {
            bail!("el nombre debe tener de 3 a 16 letras, números o guiones bajos");
        }
        let account = Account {
            kind: AccountKind::Offline,
            username: name.to_owned(),
            uuid: offline_uuid(name),
        };
        self.set(account, None)
    }

    pub fn set_microsoft(&mut self, (account, tokens): (Account, Tokens)) -> Result<Account> {
        self.set(account, Some(tokens))
    }

    pub fn logout(&mut self) -> Result<()> {
        token_store::clear();
        self.account = None;
        self.tokens = None;
        if self.file.exists() {
            std::fs::remove_file(&self.file)?;
        }
        Ok(())
    }

    /// Cuenta y token de acceso para jugar; renueva la sesión si ha caducado.
    pub async fn session(
        &mut self,
        http: &Client,
        client_id: Option<&str>,
    ) -> Result<(Account, String)> {
        let account = self
            .account
            .clone()
            .context("inicia sesión antes de jugar")?;
        if account.kind == AccountKind::Offline {
            return Ok((account, "0".into()));
        }
        if self.tokens.is_none() {
            self.tokens = token_store::load()?;
        }
        let tokens = self
            .tokens
            .clone()
            .context("la sesión de Microsoft ya no está guardada; vuelve a entrar")?;
        if tokens.expires_at > now() + 300 {
            return Ok((account, tokens.access));
        }
        let refresh = tokens
            .refresh
            .context("la sesión de Microsoft ha caducado; vuelve a entrar")?;
        let client_id = client_id.context("falta microsoft_client_id en config.json")?;
        let (account, tokens) = microsoft::refresh(http, client_id, refresh).await?;
        let access = tokens.access.clone();
        Ok((self.set(account, Some(tokens))?, access))
    }
}

pub async fn login_microsoft(
    http: &Client,
    client_id: &str,
    on_code: impl FnOnce(DeviceCode),
) -> Result<(Account, Tokens)> {
    microsoft::login(http, client_id, on_code).await
}

/// Igual que `UUID.nameUUIDFromBytes("OfflinePlayer:" + nombre)` en Java.
pub fn offline_uuid(name: &str) -> Uuid {
    let hash: [u8; 16] = Md5::digest(format!("OfflinePlayer:{name}")).into();
    uuid::Builder::from_md5_bytes(hash).into_uuid()
}

pub(crate) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_uuid_matches_java() {
        assert_eq!(
            offline_uuid("Notch").to_string(),
            "b50ad385-829d-3141-a216-7e7d7539ba7f"
        );
    }

    #[test]
    fn offline_name_rules() {
        let dir = tempfile::tempdir().unwrap();
        let mut auth = Auth::load(dir.path());
        for bad in ["ab", "nombre con espacio", "José", "12345678901234567"] {
            assert!(auth.login_offline(bad).is_err(), "{bad}");
        }
        assert!(auth.account().is_none());
    }
}
