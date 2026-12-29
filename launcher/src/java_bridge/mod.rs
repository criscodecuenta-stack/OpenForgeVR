// SPDX-License-Identifier: LGPL-3.0-only
//! Puente con Pojlib, solo por JNI.
//!
//! Habla con `pojlib.game.GameClient` (`game_client_class` en config.json), que se
//! conecta por AIDL al proceso `:game`. La clase tiene estos métodos estáticos:
//!
//! ```java
//! static void launch(Activity activity, String requestJson);
//! static void stop(Activity activity);
//! static native void onGameStarted();
//! static native void onGameStopped(int exitCode);
//! static native void onGameCrashed(String reason);
//! ```
//!
//! Y con `pojlib.game.AppUpdater` (`updater_class`), que instala las actualizaciones:
//!
//! ```java
//! static void install(Activity activity, String apkPath);
//! static native void onUpdateFailed(String reason);
//! ```

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use anyhow::{Result, bail};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

#[cfg(target_os = "android")]
#[path = "android.rs"]
mod platform;
#[cfg(not(target_os = "android"))]
#[path = "mock.rs"]
mod platform;

/// Lo lee `GameConfig` en Java. Sin `Debug`: contiene el token de acceso.
#[derive(Serialize)]
pub struct LaunchRequest {
    pub username: String,
    pub uuid: String,
    pub access_token: String,
    pub version: String,
    pub main_class: String,
    pub classpath: Vec<PathBuf>,
    pub jvm_args: Vec<String>,
    /// Un mod de voz lo usa: Java pide permiso antes de abrir el juego.
    pub microphone: bool,
    pub game_dir: PathBuf,
    pub assets_dir: PathBuf,
    pub asset_index: String,
    pub ram_mb: u32,
    /// 0: dejar la que tenga el juego.
    pub render_distance: u8,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum GameState {
    Idle,
    Starting,
    Running,
    Stopped { code: i32 },
    Crashed { reason: String },
}

impl GameState {
    fn active(&self) -> bool {
        matches!(self, Self::Starting | Self::Running)
    }
}

static APP: OnceLock<AppHandle> = OnceLock::new();
static STATE: Mutex<GameState> = Mutex::new(GameState::Idle);

pub fn init(app: &AppHandle) {
    let _ = APP.set(app.clone());
}

pub fn state() -> GameState {
    STATE.lock().unwrap().clone()
}

fn set_state(state: GameState) {
    log::info!("Juego: {state:?}");
    *STATE.lock().unwrap() = state.clone();
    if let Some(app) = APP.get()
        && let Err(error) = app.emit("game-state", state)
    {
        log::error!("No se pudo avisar a la interfaz: {error}");
    }
}

fn on_game_started() {
    set_state(GameState::Running);
}

/// Lo que dice el registro de la partida, si acabó con un error de Java.
fn cause() -> Option<String> {
    let app = APP.get()?;
    let state = app.try_state::<crate::AppState>()?;
    let account = state.auth.try_lock().ok().and_then(|auth| auth.account());
    crate::report::cause(
        &state.paths.game_log(),
        account.as_ref().map(|a| a.username.as_str()),
    )
}

fn on_game_stopped(code: i32) {
    match (code != 0).then(cause).flatten() {
        Some(cause) => set_state(GameState::Crashed {
            reason: format!("{cause} (código {code})"),
        }),
        None => set_state(GameState::Stopped { code }),
    }
}

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn on_game_crashed(mut reason: String) {
    if let Some(cause) = cause() {
        reason = format!("{cause} ({reason})");
    }
    set_state(GameState::Crashed { reason });
}

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn on_update_failed(reason: String) {
    log::error!("Actualización: {reason}");
    if let Some(app) = APP.get() {
        let _ = app.emit("update-failed", reason);
    }
}

/// Si sale bien, Android cierra la app para cambiarla: no hay aviso de éxito.
pub fn install_update(app: &AppHandle, class: &str, apk: &Path) -> Result<()> {
    if state().active() {
        bail!("cierra el juego antes de actualizar");
    }
    platform::install_update(app, class, apk.display().to_string())
}

/// Bloquea hasta que Java acepta la orden; llamar fuera del hilo principal.
pub fn launch(app: &AppHandle, class: &str, request: &LaunchRequest) -> Result<()> {
    {
        let mut state = STATE.lock().unwrap();
        if state.active() {
            bail!("el juego ya está abierto");
        }
        *state = GameState::Starting;
    }
    set_state(GameState::Starting);
    let result = serde_json::to_string(request)
        .map_err(Into::into)
        .and_then(|json| platform::launch(app, class, json));
    if result.is_err() {
        set_state(GameState::Idle);
    }
    result
}

pub fn open_url(app: &AppHandle, url: &str) -> Result<()> {
    platform::open_url(app, url)
}

pub fn stop(app: &AppHandle, class: &str) -> Result<()> {
    if !state().active() {
        bail!("el juego no está abierto");
    }
    platform::stop(app, class)
}
