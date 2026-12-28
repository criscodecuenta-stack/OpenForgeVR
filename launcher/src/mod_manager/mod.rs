// SPDX-License-Identifier: LGPL-3.0-only
//! Mods de Modrinth (API v2).

pub mod quest;

use std::collections::{HashSet, VecDeque};
use std::path::Path;

use anyhow::{Context, Result, bail};
use reqwest::Client;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::downloader::{Checksum, Progress, download};
use crate::paths::safe_join;
use crate::profiles::{Loader, ModEntry, Profile};

const API: &str = "https://api.modrinth.com/v2";

#[derive(Debug, Serialize, Deserialize)]
pub struct SearchHit {
    pub project_id: String,
    pub title: String,
    pub description: String,
    pub author: String,
    pub downloads: u64,
    pub icon_url: Option<String>,
}

#[derive(Deserialize)]
struct SearchResult {
    hits: Vec<SearchHit>,
}

#[derive(Deserialize)]
struct Project {
    title: String,
}

#[derive(Deserialize)]
struct Version {
    version_number: String,
    files: Vec<VersionFile>,
    #[serde(default)]
    dependencies: Vec<Dependency>,
}

#[derive(Deserialize)]
struct VersionFile {
    url: String,
    filename: String,
    primary: bool,
    size: u64,
    hashes: Hashes,
}

#[derive(Deserialize)]
struct Hashes {
    sha512: String,
}

#[derive(Deserialize)]
struct Dependency {
    project_id: Option<String>,
    dependency_type: String,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct InstalledMod {
    pub title: String,
    pub version: Option<String>,
    pub file_name: String,
    pub project_id: Option<String>,
    /// Sin él no hay VR: no se puede quitar.
    pub required: bool,
    /// Se instaló para otra versión de Minecraft o para otro cargador.
    pub other_version: bool,
}

async fn get<T: DeserializeOwned>(
    http: &Client,
    path: &str,
    query: &[(&str, String)],
) -> Result<T> {
    let response = http
        .get(format!("{API}{path}"))
        .query(query)
        .send()
        .await
        .context("no se pudo conectar con Modrinth")?
        .error_for_status()?;
    response
        .json()
        .await
        .context("respuesta de Modrinth no válida")
}

pub async fn search(
    http: &Client,
    query: &str,
    mc_version: &str,
    loader: Loader,
) -> Result<Vec<SearchHit>> {
    let facets = serde_json::json!([
        [format!("categories:{}", loader.id())],
        ["project_type:mod"],
        [format!("versions:{mc_version}")]
    ]);
    let query = [
        ("query", query.to_owned()),
        ("facets", facets.to_string()),
        ("limit", "20".to_owned()),
    ];
    Ok(get::<SearchResult>(http, "/search", &query).await?.hits)
}

/// Descarga un mod y sus dependencias obligatorias que falten en el perfil.
pub async fn install(
    http: &Client,
    profile: &Profile,
    project_id: &str,
    progress: &Progress,
) -> Result<Vec<ModEntry>> {
    let mods_dir = profile.game_dir.join("mods");
    let present: HashSet<&str> = profile
        .mods
        .iter()
        .filter(|m| mods_dir.join(&m.file_name).exists())
        .map(|m| m.project_id.as_str())
        .collect();
    let mut seen = HashSet::from([project_id.to_owned()]);
    let mut queue = VecDeque::from([project_id.to_owned()]);
    let mut installed = Vec::new();

    while let Some(id) = queue.pop_front() {
        // El id viaja en la URL: solo se aceptan los caracteres que usa Modrinth.
        if id.is_empty()
            || !id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_".contains(c))
        {
            bail!("identificador de mod no válido: {id}");
        }
        let project: Project = get(http, &format!("/project/{id}"), &[]).await?;
        let query = [
            (
                "loaders",
                serde_json::json!([profile.loader.id()]).to_string(),
            ),
            (
                "game_versions",
                serde_json::json!([profile.mc_version]).to_string(),
            ),
        ];
        let versions: Vec<Version> = get(http, &format!("/project/{id}/version"), &query).await?;
        let version = versions.into_iter().next().with_context(|| {
            format!(
                "{} no tiene versión para {} {}",
                project.title,
                profile.loader.id(),
                profile.mc_version
            )
        })?;
        let file = version
            .files
            .iter()
            .find(|f| f.primary)
            .or(version.files.first())
            .with_context(|| format!("{} no tiene archivos", project.title))?;
        let dest = jar_path(&mods_dir, &file.filename)?;
        progress.stage(format!("Mod: {}", project.title), file.size);
        download(
            http,
            &file.url,
            &dest,
            &Checksum::Sha512(file.hashes.sha512.clone()),
            progress,
        )
        .await?;
        installed.push(ModEntry {
            project_id: id,
            title: project.title,
            version: version.version_number,
            file_name: file.filename.clone(),
            target: profile.target(),
            from_pack: false,
        });
        for dep in version.dependencies {
            if dep.dependency_type != "required" {
                continue;
            }
            if let Some(dep_id) = dep.project_id
                && !present.contains(dep_id.as_str())
                && seen.insert(dep_id.clone())
            {
                queue.push_back(dep_id);
            }
        }
    }
    Ok(installed)
}

/// Apunta los mods nuevos en el perfil y borra el .jar de la versión que sustituyen.
pub fn register(profile: &mut Profile, new: Vec<ModEntry>) {
    for entry in new {
        for old in profile
            .mods
            .iter()
            .filter(|m| m.project_id == entry.project_id && m.file_name != entry.file_name)
        {
            if let Ok(path) = jar_path(&profile.game_dir.join("mods"), &old.file_name) {
                let _ = std::fs::remove_file(path);
            }
        }
        profile
            .mods
            .retain(|m| m.project_id != entry.project_id && m.file_name != entry.file_name);
        profile.mods.push(entry);
    }
}

/// Lo que hay de verdad en mods/, también lo copiado a mano.
pub fn list(profile: &Profile) -> Result<Vec<InstalledMod>> {
    let dir = profile.game_dir.join("mods");
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let target = profile.target();
    let mut mods = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let file_name = entry?.file_name().to_string_lossy().into_owned();
        if !file_name.ends_with(".jar") {
            continue;
        }
        let known = profile.mods.iter().find(|m| m.file_name == file_name);
        mods.push(InstalledMod {
            title: known.map_or_else(|| file_name.clone(), |m| m.title.clone()),
            version: known.map(|m| m.version.clone()),
            project_id: known.map(|m| m.project_id.clone()),
            required: known.is_some_and(|m| quest::is_core(&target, &m.project_id)),
            other_version: known.is_some_and(|m| !m.target.is_empty() && m.target != target),
            file_name,
        });
    }
    mods.sort_by_key(|m| m.title.to_lowercase());
    Ok(mods)
}

pub fn remove(profile: &mut Profile, file_name: &str) -> Result<()> {
    let path = jar_path(&profile.game_dir.join("mods"), file_name)?;
    let target = profile.target();
    let core = profile
        .mods
        .iter()
        .find(|m| m.file_name == file_name && quest::is_core(&target, &m.project_id));
    if let Some(entry) = core {
        bail!("{} hace falta para jugar en las Quest", entry.title);
    }
    if path.exists() {
        std::fs::remove_file(&path)
            .with_context(|| format!("no se pudo borrar {}", path.display()))?;
    }
    profile.mods.retain(|m| m.file_name != file_name);
    Ok(())
}

fn jar_path(mods_dir: &Path, file_name: &str) -> Result<std::path::PathBuf> {
    if file_name.contains('/') || !file_name.ends_with(".jar") {
        bail!("nombre de mod no válido: {file_name}");
    }
    safe_join(mods_dir, file_name)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(super) fn profile(dir: &Path) -> Profile {
        std::fs::create_dir_all(dir.join("mods")).unwrap();
        Profile {
            name: "p".into(),
            mc_version: "1.21.11".into(),
            loader: Loader::Fabric,
            mods: vec![],
            pack_target: None,
            custom: None,
            applied_distance: None,
            java_path: dir.into(),
            game_dir: dir.into(),
        }
    }

    fn entry(file: &str) -> ModEntry {
        ModEntry {
            project_id: "abc".into(),
            title: "Mod".into(),
            version: "1".into(),
            file_name: file.into(),
            target: "1.21.11".into(),
            from_pack: false,
        }
    }

    #[test]
    fn update_replaces_old_jar_and_remove_stays_in_mods() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = profile(dir.path());
        for f in ["mods/a-1.jar", "mods/a-2.jar", "mods/manual.jar", "x.jar"] {
            std::fs::write(dir.path().join(f), "").unwrap();
        }
        register(&mut p, vec![entry("a-1.jar")]);
        register(&mut p, vec![entry("a-2.jar")]);
        assert!(!dir.path().join("mods/a-1.jar").exists());
        let names: Vec<_> = list(&p).unwrap().into_iter().map(|m| m.file_name).collect();
        assert_eq!(names, ["manual.jar", "a-2.jar"]);
        assert!(remove(&mut p, "../x.jar").is_err());
        remove(&mut p, "a-2.jar").unwrap();
        assert!(p.mods.is_empty() && dir.path().join("x.jar").exists());
    }

    /// Usa la API real: `cargo test -- --ignored`.
    #[tokio::test]
    #[ignore = "necesita Internet"]
    async fn modrinth_search_and_install_with_dependency() {
        let http = crate::downloader::client().unwrap();
        let hits = search(&http, "mod menu", "1.21.11", Loader::Fabric)
            .await
            .unwrap();
        let hit = hits.iter().find(|h| h.title == "Mod Menu").unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut p = profile(dir.path());
        let (progress, _rx) = Progress::channel();
        let new = install(&http, &p, &hit.project_id, &progress)
            .await
            .unwrap();
        register(&mut p, new);
        assert!(p.mods.iter().any(|m| m.title == "Fabric API"));
        assert_eq!(list(&p).unwrap().len(), p.mods.len());
    }
}
