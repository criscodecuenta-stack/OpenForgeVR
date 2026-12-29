// SPDX-License-Identifier: LGPL-3.0-only
mod auth;
mod commands;
mod config;
mod device;
mod downloader;
mod java_bridge;
mod mod_manager;
mod paths;
mod profiles;
mod report;
mod updater;
mod voice;

use std::sync::Mutex;

use anyhow::Result;
use flexi_logger::{Age, Cleanup, Criterion, FileSpec, Logger, LoggerHandle, Naming};
use tauri::{App, Manager};
use tokio::sync::Mutex as AsyncMutex;

use auth::Auth;
use config::Config;
use device::Device;
use paths::Paths;
use profiles::ProfileStore;

pub struct AppState {
    config: Config,
    paths: Paths,
    http: reqwest::Client,
    auth: AsyncMutex<Auth>,
    profiles: Mutex<ProfileStore>,
    /// Una sola instalación (de juego o de mods) a la vez.
    installing: AsyncMutex<()>,
    login: Mutex<Option<tokio::task::AbortHandle>>,
    device: Device,
    /// APK de la app ya descargado y comprobado.
    update: Mutex<Option<std::path::PathBuf>>,
    _logger: Option<LoggerHandle>,
}

fn start_logger(paths: &Paths, config: &Config) -> Result<LoggerHandle> {
    Ok(Logger::try_with_env_or_str("info")?
        .log_to_file(
            FileSpec::default()
                .directory(paths.logs())
                .basename("launcher"),
        )
        .append()
        .format_for_files(flexi_logger::detailed_format)
        .rotate(
            Criterion::AgeOrSize(Age::Day, config.log_max_bytes),
            Naming::Numbers,
            Cleanup::KeepLogFiles(config.log_keep_files),
        )
        .start()?)
}

fn setup(app: &mut App) -> Result<()> {
    let handle = app.handle();
    let paths = Paths::resolve(handle)?;
    let config = Config::load(&paths.files)?;
    let logger = start_logger(&paths, &config)
        .inspect_err(|e| eprintln!("Sin logs en archivo: {e:#}"))
        .ok();
    log::info!("OpenForge VR {}", env!("CARGO_PKG_VERSION"));
    let device = Device::detect();
    log::info!("{device:?}");
    java_bridge::init(handle);
    app.manage(AppState {
        http: downloader::client()?,
        auth: AsyncMutex::new(Auth::load(&paths.files)),
        profiles: Mutex::new(ProfileStore::load(paths.clone())?),
        installing: AsyncMutex::new(()),
        login: Mutex::new(None),
        device,
        update: Mutex::new(None),
        config,
        paths,
        _logger: logger,
    });
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| setup(app).map_err(Into::into))
        .invoke_handler(tauri::generate_handler![
            commands::app_status,
            commands::login_microsoft,
            commands::cancel_login,
            commands::login_offline,
            commands::logout,
            commands::list_versions,
            commands::list_profiles,
            commands::create_profile,
            commands::rename_profile,
            commands::update_profile,
            commands::recommended,
            commands::prepare_update,
            commands::install_update,
            commands::delete_profile,
            commands::is_installed,
            commands::install_game,
            commands::launch_game,
            commands::stop_game,
            commands::search_mods,
            commands::list_mods,
            commands::install_mod,
            commands::remove_mod,
            commands::bug_report,
            commands::send_report,
        ])
        .run(tauri::generate_context!())
        .expect("no se pudo iniciar OpenForge VR");
}
