// SPDX-License-Identifier: LGPL-3.0-only
//! Órdenes que la interfaz puede pedir al backend.

use std::time::{Duration, Instant};

use anyhow::{Context, anyhow};
use serde::Serialize;
use tauri::{AppHandle, Emitter, State};

use crate::AppState;
use crate::auth::{self, Account};
use crate::device::Device;
use crate::downloader::{self, Progress};
use crate::java_bridge::{self, GameState, LaunchRequest};
use crate::mod_manager::{self, InstalledMod, SearchHit, quest};
use crate::profiles::{Loader, Profile, Tuning};
use crate::{report, updater, voice};

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Error como texto para la interfaz; también queda en el log.
#[derive(Serialize)]
pub struct CommandError(String);

impl From<anyhow::Error> for CommandError {
    fn from(error: anyhow::Error) -> Self {
        log::error!("{error:#}");
        Self(format!("{error:#}"))
    }
}

type Reply<T> = Result<T, CommandError>;

#[derive(Serialize)]
pub struct AppStatus {
    account: Option<Account>,
    game: GameState,
    microsoft_ready: bool,
    /// Versiones de Minecraft que se pueden usar con Forge.
    forge_versions: Vec<String>,
    device: Device,
    version: &'static str,
    mock: bool,
}

#[tauri::command]
pub async fn app_status(state: State<'_, AppState>) -> Reply<AppStatus> {
    Ok(AppStatus {
        account: state.auth.lock().await.account(),
        game: java_bridge::state(),
        microsoft_ready: state.config.client_id().is_some(),
        forge_versions: state.config.forge.keys().cloned().collect(),
        device: state.device.clone(),
        version: VERSION,
        mock: cfg!(not(target_os = "android")),
    })
}

#[tauri::command]
pub async fn login_microsoft(app: AppHandle, state: State<'_, AppState>) -> Reply<Account> {
    let client_id = state
        .config
        .client_id()
        .context("falta microsoft_client_id en config.json; de momento usa el modo offline")?
        .to_owned();
    let http = state.http.clone();
    let task = tokio::spawn(async move {
        auth::login_microsoft(&http, &client_id, |code| {
            let _ = app.emit("device-code", code);
        })
        .await
    });
    if let Some(previous) = state.login.lock().unwrap().replace(task.abort_handle()) {
        previous.abort();
    }
    let session = task.await.map_err(|_| anyhow!("acceso cancelado"))??;
    Ok(state.auth.lock().await.set_microsoft(session)?)
}

#[tauri::command]
pub fn cancel_login(state: State<'_, AppState>) {
    if let Some(task) = state.login.lock().unwrap().take() {
        task.abort();
    }
}

#[tauri::command]
pub async fn login_offline(state: State<'_, AppState>, name: String) -> Reply<Account> {
    Ok(state.auth.lock().await.login_offline(&name)?)
}

#[tauri::command]
pub async fn logout(state: State<'_, AppState>) -> Reply<()> {
    Ok(state.auth.lock().await.logout()?)
}

#[tauri::command]
pub async fn list_versions(state: State<'_, AppState>) -> Reply<Vec<String>> {
    let mut versions = downloader::list_versions(&state.http, &state.config).await?;
    // Sin un Vivecraft para Quest el juego no se vería en las gafas.
    versions.retain(|v| quest::pack(v).is_some());
    Ok(versions)
}

#[tauri::command]
pub fn list_profiles(state: State<'_, AppState>) -> Vec<Profile> {
    state.profiles.lock().unwrap().list()
}

#[tauri::command]
pub fn create_profile(state: State<'_, AppState>, name: String) -> Reply<Profile> {
    let version = &state.config.max_mc_version;
    Ok(state.profiles.lock().unwrap().create(&name, version)?)
}

/// Cambiar un perfil a media descarga dejaría archivos sueltos.
fn not_installing(state: &AppState) -> Reply<tokio::sync::MutexGuard<'_, ()>> {
    state
        .installing
        .try_lock()
        .map_err(|_| anyhow!("espera a que termine la descarga").into())
}

#[tauri::command]
pub fn rename_profile(
    state: State<'_, AppState>,
    name: String,
    new_name: String,
) -> Reply<Profile> {
    let _guard = not_installing(&state)?;
    Ok(state.profiles.lock().unwrap().rename(&name, &new_name)?)
}

#[tauri::command]
pub fn update_profile(
    state: State<'_, AppState>,
    name: String,
    mc_version: String,
    loader: Loader,
    custom: Option<Tuning>,
) -> Reply<Profile> {
    let _guard = not_installing(&state)?;
    if loader == Loader::Forge {
        state.config.forge(&mc_version)?;
    }
    let mut profiles = state.profiles.lock().unwrap();
    Ok(profiles.update(&name, &mc_version, loader, custom)?)
}

#[tauri::command]
pub fn recommended(state: State<'_, AppState>, mc_version: String, loader: Loader) -> Tuning {
    state.device.recommended((&mc_version, loader))
}

/// Busca una versión nueva de la app y la deja descargada.
#[tauri::command]
pub async fn prepare_update(app: AppHandle, state: State<'_, AppState>) -> Reply<Option<String>> {
    let update = updater::check(&state.http, &state.config.update_repo, VERSION).await?;
    let Some(update) = update else {
        updater::clean(&state.paths);
        return Ok(None);
    };
    let _guard = not_installing(&state)?;
    let progress = forward_progress(app);
    let apk = updater::fetch(&state.http, &state.paths, &update, &progress).await?;
    *state.update.lock().unwrap() = Some(apk);
    Ok(Some(update.version))
}

#[tauri::command]
pub async fn install_update(app: AppHandle, state: State<'_, AppState>) -> Reply<()> {
    let _guard = not_installing(&state)?;
    let apk = state.update.lock().unwrap().clone();
    let apk = apk.context("no hay ninguna actualización descargada")?;
    let class = state.config.updater_class.clone();
    tokio::task::spawn_blocking(move || java_bridge::install_update(&app, &class, &apk))
        .await
        .map_err(anyhow::Error::from)??;
    Ok(())
}

#[tauri::command]
pub async fn delete_profile(state: State<'_, AppState>, name: String) -> Reply<()> {
    let _guard = not_installing(&state)?;
    if matches!(
        java_bridge::state(),
        GameState::Starting | GameState::Running
    ) {
        return Err(anyhow!("cierra el juego antes de eliminar un perfil").into());
    }
    Ok(state.profiles.lock().unwrap().delete(&name)?)
}

fn profile(state: &AppState, name: &str) -> anyhow::Result<Profile> {
    state.profiles.lock().unwrap().get(name)
}

#[tauri::command]
pub fn is_installed(state: State<'_, AppState>, name: String) -> Reply<bool> {
    let profile = profile(&state, &name)?;
    let info = downloader::installed(
        &state.paths,
        &state.config,
        profile.loader,
        &profile.mc_version,
    )?;
    Ok(info.is_some() && quest::ready(&profile))
}

/// Reenvía el progreso a la interfaz, como mucho diez veces por segundo.
fn forward_progress(app: AppHandle) -> Progress {
    let (progress, mut rx) = Progress::channel();
    tauri::async_runtime::spawn(async move {
        let mut last: Option<(Instant, String)> = None;
        while let Some(event) = rx.recv().await {
            let skip = last.as_ref().is_some_and(|(at, stage)| {
                *stage == event.stage && at.elapsed() < Duration::from_millis(100)
            });
            if !skip {
                last = Some((Instant::now(), event.stage.clone()));
                let _ = app.emit("download-progress", event);
            }
        }
    });
    progress
}

#[tauri::command]
pub async fn install_game(app: AppHandle, state: State<'_, AppState>, name: String) -> Reply<()> {
    let _guard = not_installing(&state)?;
    let profile = profile(&state, &name)?;
    let progress = forward_progress(app);
    downloader::install(
        &state.http,
        &state.paths,
        &state.config,
        profile.loader,
        &profile.mc_version,
        &progress,
    )
    .await?;
    let mods = quest::install(&state.http, &profile, &progress).await?;
    state
        .profiles
        .lock()
        .unwrap()
        .edit(&name, |p| quest::register(p, mods))?;
    Ok(())
}

#[tauri::command]
pub async fn launch_game(app: AppHandle, state: State<'_, AppState>, name: String) -> Reply<()> {
    let _guard = not_installing(&state)?;
    let profile = profile(&state, &name)?;
    let info = downloader::installed(
        &state.paths,
        &state.config,
        profile.loader,
        &profile.mc_version,
    )?
    .filter(|_| quest::ready(&profile))
    .context("instala el perfil antes de jugar")?;
    let (account, access_token) = state
        .auth
        .lock()
        .await
        .session(&state.http, state.config.client_id())
        .await?;
    if profile.loader == Loader::Forge {
        downloader::forge::write_config(&profile.game_dir)?;
    }
    voice::write_config(&profile.game_dir)?;
    let tuning = state.device.tuning(&profile);
    // Solo cuando cambia: si no, se perdería la que el jugador ponga dentro del juego.
    let new_distance = profile.applied_distance != Some(tuning.render_distance);
    let request = LaunchRequest {
        username: account.username,
        uuid: account.uuid.to_string(),
        access_token,
        version: profile.mc_version,
        main_class: info.main_class,
        classpath: info
            .classpath
            .iter()
            .map(|p| state.paths.files.join(p))
            .collect(),
        jvm_args: info.jvm_args,
        microphone: voice::needs_microphone(&profile.game_dir),
        game_dir: profile.game_dir,
        assets_dir: state.paths.assets(),
        asset_index: info.asset_index,
        ram_mb: tuning.ram_mb,
        render_distance: if new_distance {
            tuning.render_distance
        } else {
            0
        },
    };
    let class = state.config.game_client_class.clone();
    tokio::task::spawn_blocking(move || java_bridge::launch(&app, &class, &request))
        .await
        .map_err(anyhow::Error::from)??;
    if new_distance {
        state.profiles.lock().unwrap().edit(&name, |p| {
            p.applied_distance = Some(tuning.render_distance);
        })?;
    }
    Ok(())
}

#[tauri::command]
pub async fn stop_game(app: AppHandle, state: State<'_, AppState>) -> Reply<()> {
    let class = state.config.game_client_class.clone();
    tokio::task::spawn_blocking(move || java_bridge::stop(&app, &class))
        .await
        .map_err(anyhow::Error::from)??;
    Ok(())
}

#[tauri::command]
pub async fn search_mods(
    state: State<'_, AppState>,
    query: String,
    mc_version: String,
    loader: Loader,
) -> Reply<Vec<SearchHit>> {
    Ok(mod_manager::search(&state.http, &query, &mc_version, loader).await?)
}

#[tauri::command]
pub fn list_mods(state: State<'_, AppState>, name: String) -> Reply<Vec<InstalledMod>> {
    Ok(mod_manager::list(&profile(&state, &name)?)?)
}

#[tauri::command]
pub async fn install_mod(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    project_id: String,
) -> Reply<()> {
    let _guard = not_installing(&state)?;
    let profile = profile(&state, &name)?;
    let progress = forward_progress(app);
    let new = mod_manager::install(&state.http, &profile, &project_id, &progress).await?;
    state
        .profiles
        .lock()
        .unwrap()
        .edit(&name, |p| mod_manager::register(p, new))?;
    Ok(())
}

#[tauri::command]
pub fn remove_mod(state: State<'_, AppState>, name: String, file_name: String) -> Reply<()> {
    let _guard = not_installing(&state)?;
    let mut result = Ok(());
    state
        .profiles
        .lock()
        .unwrap()
        .edit(&name, |p| result = mod_manager::remove(p, &file_name))?;
    Ok(result?)
}

/// Texto que se adjuntaría a un informe; la interfaz lo enseña antes de abrir GitHub.
#[tauri::command]
pub async fn bug_report(state: State<'_, AppState>, name: Option<String>) -> Reply<String> {
    let device = &state.device;
    let mut facts = vec![
        ("OpenForge VR", VERSION.to_owned()),
        (
            "Gafas",
            format!("{}, {} MB", device.model, device.memory_mb),
        ),
    ];
    if let Some(name) = name {
        let profile = profile(&state, &name)?;
        let tuning = device.tuning(&profile);
        let mods: Vec<String> = mod_manager::list(&profile)?
            .into_iter()
            .map(|m| m.file_name.trim_end_matches(".jar").to_owned())
            .collect();
        facts.push((
            "Perfil",
            format!("{} con {}", profile.mc_version, profile.loader.id()),
        ));
        facts.push((
            "Ajustes",
            format!("{} MB, {} chunks", tuning.ram_mb, tuning.render_distance),
        ));
        // Con muchos mods la lista no dejaría sitio para el error.
        let list: String = mods.join(", ").chars().take(700).collect();
        facts.push(("Mods", format!("{} ({list})", mods.len())));
    }
    if let GameState::Crashed { reason } = java_bridge::state() {
        facts.push(("Cierre", reason));
    }
    let account = state.auth.lock().await.account();
    Ok(report::build(
        &facts,
        &state.paths.game_log(),
        account.as_ref().map(|a| a.username.as_str()),
    ))
}

/// Abre GitHub con el informe escrito. Publicarlo lo decide la persona.
#[tauri::command]
pub async fn send_report(
    app: AppHandle,
    state: State<'_, AppState>,
    description: String,
    report: String,
) -> Reply<()> {
    let url = report::issue_url(&state.config.update_repo, &description, &report)?;
    tokio::task::spawn_blocking(move || java_bridge::open_url(&app, url.as_str()))
        .await
        .map_err(anyhow::Error::from)??;
    Ok(())
}
