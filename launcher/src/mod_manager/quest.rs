// SPDX-License-Identifier: LGPL-3.0-only
//! Vivecraft y los mods de optimización que se instalan con cada perfil.
//!
//! La lista (`quest_mods.json`) sale de la que QuestCraft prueba en las Quest;
//! la genera `scripts/update-quest-mods.py`. El Vivecraft de Modrinth no sirve:
//! es para PC. El de Forge no lo publica nadie: se compila en `Vivecraft/` y va
//! dentro de la app.

use std::collections::HashMap;
use std::sync::LazyLock;

use anyhow::{Context, Result};
use reqwest::Client;
use serde::Deserialize;

use super::jar_path;
use crate::downloader::{Checksum, Progress, download};
use crate::paths::write_atomic;
use crate::profiles::{ModEntry, Profile};

#[derive(Deserialize)]
pub struct QuestMod {
    project_id: String,
    title: String,
    version: String,
    /// Vacía si el mod va dentro de la app.
    url: String,
    file_name: String,
    size: u64,
    sha512: String,
    /// Imprescindible: Vivecraft y Fabric API.
    core: bool,
}

/// Los mods que van dentro de la app, por su nombre de archivo.
fn bundled(file_name: &str) -> Option<&'static [u8]> {
    match file_name {
        "vivecraft-forge-1.20.1.jar" => {
            Some(include_bytes!("../../bundled/vivecraft-forge-1.20.1.jar"))
        }
        "vivecraft-forge-1.21.11.jar" => {
            Some(include_bytes!("../../bundled/vivecraft-forge-1.21.11.jar"))
        }
        _ => None,
    }
}

static PACKS: LazyLock<HashMap<String, Vec<QuestMod>>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../quest_mods.json")).expect("quest_mods.json no válido")
});

/// `target` es `Profile::target`.
pub fn pack(target: &str) -> Option<&'static [QuestMod]> {
    PACKS.get(target).map(Vec::as_slice)
}

pub fn is_core(target: &str, project_id: &str) -> bool {
    pack(target)
        .unwrap_or_default()
        .iter()
        .any(|m| m.core && m.project_id == project_id)
}

/// Los mods de esta versión y cargador ya se instalaron y no falta ninguno imprescindible.
pub fn ready(profile: &Profile) -> bool {
    let target = profile.target();
    let Some(pack) = pack(&target) else {
        return true;
    };
    profile.pack_target.as_ref() == Some(&target)
        && pack.iter().filter(|m| m.core).all(|m| {
            profile.mods.iter().any(|e| {
                e.project_id == m.project_id
                    && profile.game_dir.join("mods").join(&e.file_name).exists()
            })
        })
}

/// Los que hay que descargar o comprobar.
fn wanted(profile: &Profile) -> Vec<&'static QuestMod> {
    let target = profile.target();
    let first_time = profile.pack_target.as_ref() != Some(&target);
    pack(&target)
        .unwrap_or_default()
        .iter()
        .filter(|m| {
            let current = profile
                .mods
                .iter()
                .find(|e| e.project_id == m.project_id && e.target == target);
            match current {
                // El que haya elegido el jugador para esta versión se respeta.
                Some(entry) => entry.from_pack,
                // Después de la primera vez, lo que falta es porque lo ha quitado.
                None => first_time || m.core,
            }
        })
        .collect()
}

pub async fn install(
    http: &Client,
    profile: &Profile,
    progress: &Progress,
) -> Result<Vec<ModEntry>> {
    let mods_dir = profile.game_dir.join("mods");
    let wanted = wanted(profile);
    progress.stage(
        "Vivecraft y mods de optimización",
        wanted.iter().map(|m| m.size).sum(),
    );
    let mut installed = Vec::new();
    for m in wanted {
        let dest = jar_path(&mods_dir, &m.file_name)?;
        let checksum = Checksum::Sha512(m.sha512.clone());
        if m.url.is_empty() {
            let data = bundled(&m.file_name).context("falta un mod dentro de la app")?;
            write_atomic(&dest, data)?;
            progress.add(m.size);
        } else {
            download(http, &m.url, &dest, &checksum, progress).await?;
        }
        installed.push(ModEntry {
            project_id: m.project_id.clone(),
            title: m.title.clone(),
            version: m.version.clone(),
            file_name: m.file_name.clone(),
            target: profile.target(),
            from_pack: true,
        });
    }
    Ok(installed)
}

/// Apunta los mods y retira los que el launcher puso para otra versión de Minecraft.
pub fn register(profile: &mut Profile, new: Vec<ModEntry>) {
    super::register(profile, new);
    let target = profile.target();
    let mods_dir = profile.game_dir.join("mods");
    profile.mods.retain(|m| {
        let stale = m.from_pack && m.target != target;
        if stale && let Ok(path) = jar_path(&mods_dir, &m.file_name) {
            let _ = std::fs::remove_file(path);
        }
        !stale
    });
    profile.pack_target = Some(target);
}

#[cfg(test)]
mod tests {
    use sha2::Digest;

    use super::*;
    use crate::mod_manager::{list, remove, tests::profile};
    use crate::profiles::Loader;

    /// Como `install`, sin descargar: crea archivos vacíos.
    fn fake_install(p: &mut Profile) -> usize {
        let entries: Vec<_> = wanted(p)
            .into_iter()
            .map(|m| ModEntry {
                project_id: m.project_id.clone(),
                title: m.title.clone(),
                version: m.version.clone(),
                file_name: m.file_name.clone(),
                target: p.target(),
                from_pack: true,
            })
            .collect();
        for e in &entries {
            std::fs::write(p.game_dir.join("mods").join(&e.file_name), "").unwrap();
        }
        let count = entries.len();
        register(p, entries);
        count
    }

    fn hex_pairs(hex: &str) -> impl Iterator<Item = String> {
        hex.as_bytes()
            .chunks(2)
            .map(|c| String::from_utf8_lossy(c).into_owned())
    }

    #[test]
    fn every_pack_has_vivecraft_and_safe_files() {
        assert_eq!(PACKS.len(), 13);
        for (version, mods) in PACKS.iter() {
            let core: Vec<_> = mods.iter().filter(|m| m.core).map(|m| &m.title).collect();
            // Forge no necesita Fabric API y tiene muchos menos mods.
            let (cores, least) = if version.ends_with("-forge") {
                (1, 4)
            } else {
                (2, 9)
            };
            assert_eq!(core.len(), cores, "{version}: {core:?}");
            assert!(mods.len() >= least, "{version}");
            for m in mods {
                assert!(jar_path(std::path::Path::new("mods"), &m.file_name).is_ok());
                assert_eq!(m.sha512.len(), 128);
                if m.url.is_empty() {
                    let data = bundled(&m.file_name).unwrap();
                    let hash = sha2::Sha512::digest(data);
                    assert!(
                        hash.iter()
                            .map(|b| format!("{b:02x}"))
                            .eq(hex_pairs(&m.sha512))
                    );
                    assert_eq!(m.size, data.len() as u64);
                } else {
                    assert!(m.url.starts_with("https://"));
                }
            }
            let mut ids: Vec<_> = mods.iter().map(|m| &m.project_id).collect();
            ids.sort();
            ids.dedup();
            assert_eq!(ids.len(), mods.len(), "{version} repite un mod");
        }
    }

    #[test]
    fn respects_the_player_and_changes_version_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = profile(dir.path());
        assert!(!ready(&p));
        let total = fake_install(&mut p);
        assert!(ready(&p));

        // Vivecraft no se puede quitar; los demás sí, y no vuelven solos.
        let mods = list(&p).unwrap();
        let core = mods.iter().find(|m| m.required).unwrap();
        assert!(remove(&mut p, &core.file_name).is_err());
        let optional = mods.iter().find(|m| !m.required).unwrap();
        remove(&mut p, &optional.file_name).unwrap();
        assert!(ready(&p));
        assert_eq!(fake_install(&mut p), total - 1);

        // Al cambiar de versión no queda ningún mod del paquete anterior.
        p.mc_version = "1.21.4".into();
        assert!(!ready(&p));
        let total = fake_install(&mut p);
        assert!(ready(&p));
        let mods = list(&p).unwrap();
        assert_eq!(mods.len(), total);
        assert!(
            mods.iter()
                .all(|m| !m.other_version && m.project_id.is_some())
        );

        // Pasar a Forge también los cambia todos.
        p.mc_version = "1.21.11".into();
        p.loader = Loader::Forge;
        assert!(!ready(&p));
        assert_eq!(fake_install(&mut p), list(&p).unwrap().len());
        assert!(ready(&p));
    }

    /// Descarga de verdad el paquete de 1.21.11 (16 MB): `cargo test -- --ignored`.
    #[tokio::test]
    #[ignore = "necesita Internet"]
    async fn downloads_pack() {
        let http = crate::downloader::client().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut p = profile(dir.path());
        let (progress, _rx) = Progress::channel();
        let new = install(&http, &p, &progress).await.unwrap();
        register(&mut p, new);
        assert!(ready(&p));
        assert_eq!(list(&p).unwrap().len(), pack("1.21.11").unwrap().len());
    }

    /// Prepara de verdad un perfil de Forge 1.20.1 (unos 600 MB): `cargo test -- --ignored`.
    /// Con OPENFORGE_TEST_DIR se conserva y se puede abrir con Java.
    #[tokio::test]
    #[ignore = "necesita Internet"]
    async fn full_forge_profile() {
        use crate::{config::Config, downloader, paths::Paths};
        let temp = tempfile::tempdir().unwrap();
        let dir = std::env::var_os("OPENFORGE_TEST_DIR")
            .map_or_else(|| temp.path().to_path_buf(), Into::into);
        let paths = Paths::create(dir.clone(), dir.join("runtimes")).unwrap();
        let config = Config::load(&dir).unwrap();
        let http = downloader::client().unwrap();
        let (progress, _rx) = Progress::channel();
        let mut p = profile(&paths.instances().join("forge-1.20.1"));
        p.mc_version = "1.20.1".into();
        p.loader = Loader::Forge;
        downloader::install(&http, &paths, &config, p.loader, &p.mc_version, &progress)
            .await
            .unwrap();
        assert!(
            downloader::installed(&paths, &config, p.loader, &p.mc_version)
                .unwrap()
                .is_some()
        );
        let new = install(&http, &p, &progress).await.unwrap();
        register(&mut p, new);
        assert!(ready(&p));
        downloader::forge::write_config(&p.game_dir).unwrap();
    }
}
