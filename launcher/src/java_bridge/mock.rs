// SPDX-License-Identifier: LGPL-3.0-only
//! En el escritorio no hay Pojlib: se simula el juego para probar la interfaz.

use std::time::Duration;

use anyhow::Result;
use tauri::AppHandle;

pub fn launch(_app: &AppHandle, _class: &str, _request_json: String) -> Result<()> {
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(1));
        super::on_game_started();
    });
    Ok(())
}

pub fn install_update(_app: &AppHandle, _class: &str, apk: String) -> Result<()> {
    anyhow::bail!("solo se puede instalar en las gafas: {apk}")
}

pub fn open_url(_app: &AppHandle, url: &str) -> Result<()> {
    log::info!("Se abriría {url}");
    Ok(())
}

pub fn stop(_app: &AppHandle, _class: &str) -> Result<()> {
    super::on_game_stopped(0);
    Ok(())
}
