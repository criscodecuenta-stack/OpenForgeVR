// SPDX-License-Identifier: LGPL-3.0-only
//! Carpetas de datos. Se piden al sistema: ninguna ruta está escrita en el código.

use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, bail};
use tauri::{AppHandle, Manager};

#[derive(Clone, Debug)]
pub struct Paths {
    /// Datos del juego. En Android, `getExternalFilesDir(null)`, igual que Pojlib.
    pub files: PathBuf,
    /// Runtimes de Java. En Android tiene que ser la carpeta interna: el sistema
    /// no deja cargar librerías nativas desde el almacenamiento externo.
    pub runtimes: PathBuf,
}

impl Paths {
    #[cfg(target_os = "android")]
    pub fn resolve(app: &AppHandle) -> Result<Self> {
        // Tauri no expone getExternalFilesDir(null); Documents es una subcarpeta suya.
        let documents = app.path().document_dir()?;
        let files = documents
            .parent()
            .context("sin carpeta de datos externa")?
            .to_path_buf();
        // app_data_dir es dataDir; getFilesDir() es dataDir/files.
        let runtimes = app.path().app_data_dir()?.join("files").join("runtimes");
        Self::create(files, runtimes)
    }

    #[cfg(not(target_os = "android"))]
    pub fn resolve(app: &AppHandle) -> Result<Self> {
        let files = app.path().app_local_data_dir()?;
        let runtimes = files.join("runtimes");
        Self::create(files, runtimes)
    }

    pub fn create(files: PathBuf, runtimes: PathBuf) -> Result<Self> {
        for dir in [&files, &runtimes] {
            std::fs::create_dir_all(dir)
                .with_context(|| format!("no se pudo crear {}", dir.display()))?;
        }
        Ok(Self { files, runtimes })
    }

    pub fn jre(&self) -> PathBuf {
        self.runtimes.join("JRE")
    }
    pub fn instances(&self) -> PathBuf {
        self.files.join("instances")
    }
    pub fn assets(&self) -> PathBuf {
        self.files.join("assets")
    }
    pub fn libraries(&self) -> PathBuf {
        self.files.join("libraries")
    }
    pub fn version(&self, mc_version: &str) -> Result<PathBuf> {
        safe_join(&self.files.join("versions"), mc_version)
    }
    /// Registro de la última partida; lo escribe `Logger` de Pojlib.
    pub fn game_log(&self) -> PathBuf {
        self.files.join("latestlog.txt")
    }
    pub fn logs(&self) -> PathBuf {
        self.files.join("logs")
    }
}

/// Une una ruta recibida de fuera sin permitir que salga de `base`.
pub fn safe_join(base: &Path, relative: &str) -> Result<PathBuf> {
    let path = Path::new(relative);
    let safe = !relative.is_empty()
        && !relative.contains('\\')
        && path.components().all(|c| matches!(c, Component::Normal(_)));
    if !safe {
        bail!("ruta no permitida: {relative}");
    }
    Ok(base.join(path))
}

/// Escribe el archivo entero o no lo toca.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path).with_context(|| format!("no se pudo guardar {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_paths_outside_base() {
        let base = Path::new("/base");
        assert!(safe_join(base, "org/a/b.jar").is_ok());
        for bad in ["", "../x", "a/../../x", "/etc/passwd", "a\\b"] {
            assert!(safe_join(base, bad).is_err(), "{bad}");
        }
    }
}
