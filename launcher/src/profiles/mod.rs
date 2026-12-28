// SPDX-License-Identifier: LGPL-3.0-only
//! Perfiles (instancias) guardados en `profiles.json`.

use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::paths::{Paths, write_atomic};

pub const RAM_MIN_MB: u32 = 2048;
pub const RAM_MAX_MB: u32 = 8192;
pub const DISTANCE_MIN: u8 = 2;
pub const DISTANCE_MAX: u8 = 16;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModEntry {
    pub project_id: String,
    pub title: String,
    pub version: String,
    pub file_name: String,
    /// `Profile::target` para el que se instaló.
    #[serde(default)]
    pub target: String,
    /// Lo instaló el launcher con el perfil (ver `mod_manager::quest`).
    #[serde(default)]
    pub from_pack: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Loader {
    Fabric,
    Forge,
}

impl Loader {
    /// Nombre en la API de Modrinth.
    pub fn id(self) -> &'static str {
        match self {
            Self::Fabric => "fabric",
            Self::Forge => "forge",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tuning {
    pub ram_mb: u32,
    /// En chunks.
    pub render_distance: u8,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    pub mc_version: String,
    pub loader: Loader,
    pub mods: Vec<ModEntry>,
    /// `target` cuyos mods para Quest ya se instalaron.
    #[serde(default)]
    pub pack_target: Option<String>,
    /// Elegidos por el jugador; sin ellos se usan los recomendados (ver `device`).
    #[serde(default)]
    pub custom: Option<Tuning>,
    /// Última distancia escrita en options.txt: si no cambia, manda la del juego.
    #[serde(default)]
    pub applied_distance: Option<u8>,
    pub java_path: PathBuf,
    pub game_dir: PathBuf,
}

impl Profile {
    /// Versión y cargador: los mods de uno no sirven para otro.
    pub fn target(&self) -> String {
        match self.loader {
            Loader::Fabric => self.mc_version.clone(),
            Loader::Forge => format!("{}-forge", self.mc_version),
        }
    }
}

pub struct ProfileStore {
    paths: Paths,
    profiles: Vec<Profile>,
}

impl ProfileStore {
    pub fn load(paths: Paths) -> Result<Self> {
        let file = paths.files.join("profiles.json");
        let profiles = if file.exists() {
            let text = std::fs::read_to_string(&file)?;
            serde_json::from_str(&text)
                .with_context(|| format!("{} está dañado", file.display()))?
        } else {
            Vec::new()
        };
        Ok(Self { paths, profiles })
    }

    /// Guarda la lista nueva y solo después la da por buena.
    fn commit(&mut self, profiles: Vec<Profile>) -> Result<()> {
        write_atomic(
            &self.paths.files.join("profiles.json"),
            &serde_json::to_vec_pretty(&profiles)?,
        )?;
        self.profiles = profiles;
        Ok(())
    }

    pub fn list(&self) -> Vec<Profile> {
        self.profiles.clone()
    }

    pub fn get(&self, name: &str) -> Result<Profile> {
        Ok(self.profiles[self.index(name)?].clone())
    }

    fn index(&self, name: &str) -> Result<usize> {
        self.profiles
            .iter()
            .position(|p| p.name == name)
            .with_context(|| format!("no existe el perfil «{name}»"))
    }

    fn check_free(&self, name: &str, except: Option<usize>) -> Result<()> {
        let taken = self
            .profiles
            .iter()
            .enumerate()
            .any(|(i, p)| Some(i) != except && p.name.eq_ignore_ascii_case(name));
        if taken {
            bail!("ya hay un perfil llamado «{name}»");
        }
        Ok(())
    }

    pub fn create(&mut self, name: &str, mc_version: &str) -> Result<Profile> {
        let name = validate_name(name)?;
        self.check_free(name, None)?;
        // La carpeta no usa el nombre: así renombrar no mueve mundos ni mods.
        let game_dir = self
            .paths
            .instances()
            .join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir_all(game_dir.join("mods"))?;
        let profile = Profile {
            name: name.to_owned(),
            mc_version: mc_version.to_owned(),
            loader: Loader::Fabric,
            mods: Vec::new(),
            pack_target: None,
            custom: None,
            applied_distance: None,
            java_path: self.paths.jre(),
            game_dir,
        };
        let mut next = self.profiles.clone();
        next.push(profile.clone());
        self.commit(next)?;
        Ok(profile)
    }

    pub fn rename(&mut self, name: &str, new_name: &str) -> Result<Profile> {
        let new_name = validate_name(new_name)?.to_owned();
        let index = self.index(name)?;
        self.check_free(&new_name, Some(index))?;
        self.edit(name, |p| p.name = new_name)
    }

    pub fn update(
        &mut self,
        name: &str,
        mc_version: &str,
        loader: Loader,
        custom: Option<Tuning>,
    ) -> Result<Profile> {
        if let Some(t) = custom {
            if !(RAM_MIN_MB..=RAM_MAX_MB).contains(&t.ram_mb) {
                bail!("la RAM debe estar entre {RAM_MIN_MB} y {RAM_MAX_MB} MB");
            }
            if !(DISTANCE_MIN..=DISTANCE_MAX).contains(&t.render_distance) {
                bail!("la distancia debe estar entre {DISTANCE_MIN} y {DISTANCE_MAX}");
            }
        }
        self.edit(name, |p| {
            p.mc_version = mc_version.to_owned();
            p.loader = loader;
            p.custom = custom;
        })
    }

    pub fn edit(&mut self, name: &str, change: impl FnOnce(&mut Profile)) -> Result<Profile> {
        let index = self.index(name)?;
        let mut next = self.profiles.clone();
        change(&mut next[index]);
        let profile = next[index].clone();
        self.commit(next)?;
        Ok(profile)
    }

    /// Borra el perfil y su carpeta (mundos incluidos).
    pub fn delete(&mut self, name: &str) -> Result<()> {
        let index = self.index(name)?;
        let mut next = self.profiles.clone();
        let removed = next.remove(index);
        // profiles.json se puede editar a mano: no borrar nada fuera de instances/.
        if removed.game_dir.parent() != Some(self.paths.instances().as_path())
            || removed.game_dir.file_name().is_none()
        {
            bail!("la carpeta del perfil no está dentro de instances/; no se ha borrado nada");
        }
        self.commit(next)?;
        if removed.game_dir.exists() {
            std::fs::remove_dir_all(&removed.game_dir)
                .with_context(|| format!("no se pudo borrar {}", removed.game_dir.display()))?;
        }
        Ok(())
    }
}

/// De 1 a 16 caracteres ASCII imprimibles, sin espacios en los extremos.
pub fn validate_name(name: &str) -> Result<&str> {
    let name = name.trim();
    if name.is_empty() || name.len() > 16 || !name.chars().all(|c| matches!(c, ' '..='~')) {
        bail!("el nombre debe tener de 1 a 16 caracteres, sin tildes ni símbolos especiales");
    }
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(dir: &std::path::Path) -> ProfileStore {
        let paths = Paths::create(dir.to_path_buf(), dir.join("runtimes")).unwrap();
        ProfileStore::load(paths).unwrap()
    }

    #[test]
    fn names() {
        assert_eq!(validate_name(" Mi mundo ").unwrap(), "Mi mundo");
        assert!(validate_name("1234567890123456").is_ok());
        for bad in ["", "   ", "12345678901234567", "Año", "a\nb"] {
            assert!(validate_name(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn crud_survives_reload() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = store(dir.path());
        let created = s.create("Uno", "1.21.11").unwrap();
        assert!(s.create("uno", "1.21.11").is_err());
        s.rename("Uno", "UNO").unwrap();
        let tuning = |ram_mb, render_distance| {
            Some(Tuning {
                ram_mb,
                render_distance,
            })
        };
        let mut update = |t| s.update("UNO", "1.21.4", Loader::Fabric, t);
        update(tuning(4096, 8)).unwrap();
        assert!(update(tuning(1024, 8)).is_err());
        assert!(update(tuning(4096, 40)).is_err());

        let mut s = store(dir.path());
        let p = s.get("UNO").unwrap();
        assert_eq!(
            (p.mc_version.as_str(), p.custom, &p.game_dir),
            ("1.21.4", tuning(4096, 8), &created.game_dir)
        );
        s.delete("UNO").unwrap();
        assert!(!created.game_dir.exists());
        assert!(store(dir.path()).list().is_empty());
    }

    #[test]
    fn delete_never_leaves_instances() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let mut s = store(dir.path());
        s.create("X", "1.21.11").unwrap();
        s.edit("X", |p| p.game_dir = outside.path().to_path_buf())
            .unwrap();
        assert!(s.delete("X").is_err());
        assert!(outside.path().exists());
        let sneaky = dir.path().join("instances/..");
        s.edit("X", |p| p.game_dir = sneaky).unwrap();
        assert!(s.delete("X").is_err());
        assert!(dir.path().exists());
    }
}
