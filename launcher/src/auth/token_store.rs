// SPDX-License-Identifier: LGPL-3.0-only
//! Tokens en el almacén seguro: Android Keystore o el llavero del escritorio.

use anyhow::{Context, Result};

use super::Tokens;

const SERVICE: &str = env!("CARGO_PKG_NAME");
const USER: &str = "microsoft";

#[cfg(not(target_os = "android"))]
use keyring::{Entry, Error};

#[cfg(target_os = "android")]
use keyring_core::{Entry, Error};

#[cfg(target_os = "android")]
fn entry() -> Result<Entry> {
    use std::sync::Once;
    static INIT: Once = Once::new();
    INIT.call_once(|| match android_native_keyring_store::Store::new() {
        Ok(store) => keyring_core::set_default_store(store),
        Err(error) => log::error!("Android Keystore no disponible: {error}"),
    });
    Entry::new(SERVICE, USER).context("no se pudo abrir el almacén seguro")
}

#[cfg(not(target_os = "android"))]
fn entry() -> Result<Entry> {
    Entry::new(SERVICE, USER).context("no se pudo abrir el llavero del sistema")
}

pub fn save(tokens: &Tokens) -> Result<()> {
    entry()?
        .set_password(&serde_json::to_string(tokens)?)
        .context("no se pudo guardar la sesión")
}

pub fn load() -> Result<Option<Tokens>> {
    match entry()?.get_password() {
        Ok(text) => Ok(Some(serde_json::from_str(&text)?)),
        Err(Error::NoEntry) => Ok(None),
        Err(error) => Err(error).context("no se pudo leer la sesión guardada"),
    }
}

/// Sin almacén o sin entrada no hay nada que borrar: no es un error para quien llama.
pub fn clear() {
    if let Ok(entry) = entry()
        && let Err(error) = entry.delete_credential()
        && !matches!(error, Error::NoEntry)
    {
        log::warn!("No se pudo borrar la sesión guardada: {error}");
    }
}
