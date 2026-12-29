// SPDX-License-Identifier: LGPL-3.0-only
//! Instalación de una versión de Minecraft con Fabric o Forge.
//!
//! Las carpetas (`versions`, `libraries`, `assets`) son las mismas que usa Pojlib.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use futures_util::{StreamExt, TryStreamExt, stream};
use reqwest::Client;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use super::{Checksum, Progress, download, forge};
use crate::config::Config;
use crate::paths::{Paths, safe_join, write_atomic};
use crate::profiles::Loader;

pub(super) const MANIFEST: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
const RESOURCES: &str = "https://resources.download.minecraft.net";
const FABRIC_META: &str = "https://meta.fabricmc.net/v2/versions/loader";
const PARALLEL: usize = 8;

#[derive(Deserialize)]
struct Manifest {
    versions: Vec<ManifestVersion>,
}

#[derive(Deserialize)]
struct ManifestVersion {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    url: String,
    sha1: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct VersionInfo {
    asset_index: AssetIndexRef,
    downloads: VersionDownloads,
    libraries: Vec<Library>,
}

#[derive(Deserialize)]
struct AssetIndexRef {
    id: String,
    sha1: String,
    size: u64,
    url: String,
}

#[derive(Deserialize)]
struct VersionDownloads {
    client: Artifact,
    client_mappings: Option<Artifact>,
}

#[derive(Clone, Deserialize)]
pub(super) struct Artifact {
    path: Option<String>,
    pub sha1: String,
    pub size: u64,
    pub url: String,
}

#[derive(Deserialize)]
struct Library {
    name: String,
    downloads: Option<LibraryDownloads>,
    #[serde(default)]
    rules: Vec<Rule>,
}

#[derive(Deserialize)]
struct LibraryDownloads {
    artifact: Option<Artifact>,
}

#[derive(Deserialize)]
struct Rule {
    action: String,
    os: Option<RuleOs>,
}

#[derive(Deserialize)]
struct RuleOs {
    name: Option<String>,
}

#[derive(Deserialize)]
struct AssetIndex {
    objects: HashMap<String, AssetObject>,
}

#[derive(Deserialize)]
struct AssetObject {
    hash: String,
    size: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FabricProfile {
    main_class: String,
    libraries: Vec<FabricLibrary>,
    arguments: Option<FabricArguments>,
}

#[derive(Deserialize)]
struct FabricArguments {
    #[serde(default)]
    jvm: Vec<String>,
}

#[derive(Deserialize)]
struct FabricLibrary {
    name: String,
    url: String,
    sha1: Option<String>,
    size: Option<u64>,
}

/// Lo que necesita el lanzador; se guarda cuando la instalación termina bien.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Installed {
    #[serde(alias = "fabric_loader")]
    pub loader_version: String,
    pub main_class: String,
    pub asset_index: String,
    pub jvm_args: Vec<String>,
    /// Rutas relativas a la carpeta de datos.
    pub classpath: Vec<PathBuf>,
    /// Los de `classpath` que se crean al abrir el juego: aún pueden no existir.
    #[serde(default)]
    pub generated: Vec<PathBuf>,
}

pub(super) struct LibraryFile {
    pub name: String,
    pub path: String,
    pub url: String,
    pub sha1: String,
    pub size: u64,
}

/// Lo que añade cada cargador de mods a Minecraft.
pub(super) struct LoaderPlan {
    pub main_class: String,
    pub jvm_args: Vec<String>,
    pub libraries: Vec<LibraryFile>,
    /// Van delante de las librerías; los crea Pojlib.
    pub generated: Vec<PathBuf>,
    /// Forge usa su propia copia parcheada de client.jar.
    pub vanilla_client: bool,
}

pub(super) async fn json<T: DeserializeOwned>(http: &Client, url: &str) -> Result<T> {
    let response = http
        .get(url)
        .send()
        .await
        .with_context(|| format!("no se pudo conectar con {url}"))?
        .error_for_status()?;
    response
        .json()
        .await
        .with_context(|| format!("respuesta no válida de {url}"))
}

/// Versiones estables entre las de la configuración, de la más nueva a la más antigua.
pub async fn list_versions(http: &Client, config: &Config) -> Result<Vec<String>> {
    let manifest: Manifest = json(http, MANIFEST).await?;
    let releases: Vec<String> = manifest
        .versions
        .into_iter()
        .filter(|v| v.kind == "release")
        .map(|v| v.id)
        .collect();
    slice_versions(&releases, &config.min_mc_version, &config.max_mc_version)
}

fn slice_versions(releases: &[String], min: &str, max: &str) -> Result<Vec<String>> {
    let find = |id: &str| {
        releases
            .iter()
            .position(|v| v == id)
            .with_context(|| format!("Mojang no publica la versión {id}"))
    };
    let (newest, oldest) = (find(max)?, find(min)?);
    if newest > oldest {
        bail!("min_mc_version es más nueva que max_mc_version");
    }
    Ok(releases[newest..=oldest].to_vec())
}

fn marker(paths: &Paths, loader: Loader, mc_version: &str) -> Result<PathBuf> {
    let name = match loader {
        Loader::Fabric => "openforge.json",
        Loader::Forge => "openforge-forge.json",
    };
    Ok(paths.version(mc_version)?.join(name))
}

/// Si cambia, el perfil se vuelve a preparar.
fn loader_version(config: &Config, loader: Loader, mc_version: &str) -> Result<String> {
    Ok(match loader {
        Loader::Fabric => config.fabric_loader_version.clone(),
        Loader::Forge => format!(
            "{}#{}",
            config.forge(mc_version)?.version,
            forge::STEPS_FORMAT
        ),
    })
}

fn jre_marker(paths: &Paths) -> PathBuf {
    paths.jre().join(".openforge-sha256")
}

fn jre_ready(paths: &Paths, config: &Config) -> bool {
    std::fs::read_to_string(jre_marker(paths)).is_ok_and(|s| s == config.jre_sha256)
}

/// Datos de lanzamiento si la versión, el cargador y el JRE están completos.
pub fn installed(
    paths: &Paths,
    config: &Config,
    loader: Loader,
    mc_version: &str,
) -> Result<Option<Installed>> {
    let path = marker(paths, loader, mc_version)?;
    if !path.exists() || !jre_ready(paths, config) {
        return Ok(None);
    }
    let info: Installed = serde_json::from_slice(&std::fs::read(path)?)?;
    let complete = info.loader_version == loader_version(config, loader, mc_version)?
        && info
            .classpath
            .iter()
            .all(|p| info.generated.contains(p) || paths.files.join(p).exists());
    Ok(complete.then_some(info))
}

pub async fn install(
    http: &Client,
    paths: &Paths,
    config: &Config,
    loader: Loader,
    mc_version: &str,
    progress: &Progress,
) -> Result<()> {
    progress.stage(format!("Buscando Minecraft {mc_version}"), 0);
    let manifest: Manifest = json(http, MANIFEST).await?;
    let entry = manifest
        .versions
        .into_iter()
        .find(|v| v.id == mc_version)
        .with_context(|| format!("no existe Minecraft {mc_version}"))?;
    let version_dir = paths.version(mc_version)?;
    let version_json = version_dir.join(format!("{mc_version}.json"));
    download(
        http,
        &entry.url,
        &version_json,
        &Checksum::Sha1(entry.sha1),
        progress,
    )
    .await?;
    let version: VersionInfo = serde_json::from_slice(&tokio::fs::read(&version_json).await?)?;
    install_jre(http, paths, config, progress).await?;

    let client = &version.downloads.client;
    progress.stage(format!("Minecraft {mc_version}"), client.size);
    let client_jar = version_dir.join("client.jar");
    download(
        http,
        &client.url,
        &client_jar,
        &Checksum::Sha1(client.sha1.clone()),
        progress,
    )
    .await?;

    let plan = match loader {
        Loader::Fabric => fabric_plan(http, config, mc_version).await?,
        Loader::Forge => {
            let mappings = version.downloads.client_mappings.as_ref();
            forge::plan(
                http,
                paths,
                config,
                mc_version,
                &client_jar,
                mappings,
                progress,
            )
            .await?
        }
    };
    let mut libraries = plan.libraries;
    libraries.extend(version.libraries.iter().filter_map(vanilla_library));
    let libraries = dedupe(libraries);
    progress.stage("Librerías", libraries.iter().map(|l| l.size).sum());
    let library_dir = paths.libraries();
    let mut jobs = Vec::new();
    for lib in &libraries {
        jobs.push(Job {
            url: lib.url.clone(),
            dest: safe_join(&library_dir, &lib.path)?,
            checksum: Checksum::Sha1(lib.sha1.clone()),
        });
    }
    download_all(http, jobs, progress).await?;

    install_assets(http, paths, &version.asset_index, progress).await?;

    let mut classpath = plan.generated.clone();
    classpath.extend(
        libraries
            .iter()
            .map(|l| Path::new("libraries").join(&l.path)),
    );
    if plan.vanilla_client {
        classpath.push(client_jar.strip_prefix(&paths.files)?.to_path_buf());
    }
    let info = Installed {
        loader_version: loader_version(config, loader, mc_version)?,
        main_class: plan.main_class,
        asset_index: version.asset_index.id,
        jvm_args: plan.jvm_args,
        classpath,
        generated: plan.generated,
    };
    write_atomic(
        &marker(paths, loader, mc_version)?,
        &serde_json::to_vec_pretty(&info)?,
    )
}

async fn fabric_plan(http: &Client, config: &Config, mc_version: &str) -> Result<LoaderPlan> {
    let fabric: FabricProfile = json(
        http,
        &format!(
            "{FABRIC_META}/{mc_version}/{}/profile/json",
            config.fabric_loader_version
        ),
    )
    .await
    .with_context(|| {
        format!(
            "Fabric {} no admite {mc_version}",
            config.fabric_loader_version
        )
    })?;
    let mut libraries = Vec::new();
    for lib in fabric.libraries {
        libraries.push(fabric_library(http, lib).await?);
    }
    Ok(LoaderPlan {
        main_class: fabric.main_class,
        jvm_args: fabric.arguments.map(|a| a.jvm).unwrap_or_default(),
        libraries,
        generated: Vec::new(),
        vanilla_client: true,
    })
}

pub(super) struct Job {
    pub url: String,
    pub dest: PathBuf,
    pub checksum: Checksum,
}

pub(super) async fn download_all(http: &Client, jobs: Vec<Job>, progress: &Progress) -> Result<()> {
    stream::iter(jobs)
        .map(
            |job| async move { download(http, &job.url, &job.dest, &job.checksum, progress).await },
        )
        .buffer_unordered(PARALLEL)
        .try_collect::<Vec<()>>()
        .await?;
    Ok(())
}

async fn install_assets(
    http: &Client,
    paths: &Paths,
    index: &AssetIndexRef,
    progress: &Progress,
) -> Result<()> {
    let index_file = safe_join(
        &paths.assets().join("indexes"),
        &format!("{}.json", index.id),
    )?;
    progress.stage("Lista de recursos", index.size);
    download(
        http,
        &index.url,
        &index_file,
        &Checksum::Sha1(index.sha1.clone()),
        progress,
    )
    .await?;
    let assets: AssetIndex = serde_json::from_slice(&tokio::fs::read(&index_file).await?)?;
    // Varios nombres pueden compartir contenido: cada hash se baja una sola vez.
    let objects: HashMap<String, u64> = assets
        .objects
        .into_values()
        .map(|o| (o.hash, o.size))
        .collect();
    progress.stage("Sonidos y recursos", objects.values().sum());
    let root = paths.assets().join("objects");
    let mut jobs = Vec::new();
    for hash in objects.into_keys() {
        let prefix = hash.get(..2).context("hash de recurso no válido")?;
        let relative = format!("{prefix}/{hash}");
        jobs.push(Job {
            url: format!("{RESOURCES}/{relative}"),
            dest: safe_join(&root, &relative)?,
            checksum: Checksum::Sha1(hash),
        });
    }
    download_all(http, jobs, progress).await
}

async fn install_jre(
    http: &Client,
    paths: &Paths,
    config: &Config,
    progress: &Progress,
) -> Result<()> {
    if jre_ready(paths, config) {
        return Ok(());
    }
    progress.stage("Java 21", 0);
    let zip = paths.runtimes.join("JRE.zip");
    download(
        http,
        &config.jre_url,
        &zip,
        &Checksum::Sha256(config.jre_sha256.clone()),
        progress,
    )
    .await?;
    progress.stage("Preparando Java 21", 0);
    let (source, target) = (zip.clone(), paths.jre());
    tokio::task::spawn_blocking(move || extract_jre(&source, &target)).await??;
    write_atomic(&jre_marker(paths), config.jre_sha256.as_bytes())?;
    tokio::fs::remove_file(zip).await?;
    Ok(())
}

fn extract_jre(zip: &Path, target: &Path) -> Result<()> {
    let staging = target.with_extension("new");
    for dir in [&staging, &target.to_path_buf()] {
        if dir.exists() {
            std::fs::remove_dir_all(dir)?;
        }
    }
    // `extract` rechaza las entradas que apuntan fuera de la carpeta.
    zip::ZipArchive::new(std::fs::File::open(zip)?)?.extract(&staging)?;
    if !staging.join("lib/libjli.so").exists() {
        bail!("el paquete de Java no contiene lib/libjli.so");
    }
    std::fs::rename(&staging, target)?;
    Ok(())
}

/// `grupo:artefacto:versión[:clasificador]` → ruta de Maven.
pub(super) fn maven_path(name: &str) -> Result<String> {
    let parts: Vec<&str> = name.split(':').collect();
    let (group, artifact, version, classifier) = match parts[..] {
        [g, a, v] => (g, a, v, String::new()),
        [g, a, v, c] => (g, a, v, format!("-{c}")),
        _ => bail!("librería no válida: {name}"),
    };
    Ok(format!(
        "{}/{artifact}/{version}/{artifact}-{version}{classifier}.jar",
        group.replace('.', "/")
    ))
}

async fn fabric_library(http: &Client, lib: FabricLibrary) -> Result<LibraryFile> {
    let path = maven_path(&lib.name)?;
    let url = format!("{}/{path}", lib.url.trim_end_matches('/'));
    let sha1 = match lib.sha1 {
        Some(sha1) => sha1,
        None => {
            let response = http
                .get(format!("{url}.sha1"))
                .send()
                .await?
                .error_for_status()?;
            response.text().await?.trim().to_owned()
        }
    };
    // Fabric no declara el tamaño de todas; sin él, el progreso pasaría del 100 %.
    let size = match lib.size {
        Some(size) => size,
        None => {
            let response = http.head(&url).send().await?.error_for_status()?;
            response
                .headers()
                .get(reqwest::header::CONTENT_LENGTH)
                .and_then(|v| v.to_str().ok()?.parse().ok())
                .unwrap_or(0)
        }
    };
    Ok(LibraryFile {
        name: lib.name,
        path,
        url,
        sha1,
        size,
    })
}

fn vanilla_library(lib: &Library) -> Option<LibraryFile> {
    // Pojlib trae su propio LWJGL para Android.
    if lib.name.starts_with("org.lwjgl") || !allowed(&lib.rules) {
        return None;
    }
    let artifact = lib.downloads.as_ref()?.artifact.clone()?;
    Some(LibraryFile {
        name: lib.name.clone(),
        path: artifact.path?,
        url: artifact.url,
        sha1: artifact.sha1,
        size: artifact.size,
    })
}

/// Reglas de Mojang: decide la última que se aplica. Pojlib se presenta como Linux.
fn allowed(rules: &[Rule]) -> bool {
    rules.iter().fold(rules.is_empty(), |current, rule| {
        let applies = rule
            .os
            .as_ref()
            .and_then(|os| os.name.as_deref())
            .is_none_or(|name| name == "linux");
        if applies {
            rule.action == "allow"
        } else {
            current
        }
    })
}

/// Quita duplicados sin mirar la versión. Gana la primera: la de Fabric.
fn dedupe(libraries: Vec<LibraryFile>) -> Vec<LibraryFile> {
    let mut seen = HashSet::new();
    libraries
        .into_iter()
        .filter(|lib| {
            let mut parts: Vec<&str> = lib.name.split(':').collect();
            if parts.len() > 2 {
                parts.remove(2);
            }
            seen.insert(parts.join(":"))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_range() {
        let all: Vec<String> = ["26.1", "1.21.11", "1.21.10", "1.19.2", "1.19"]
            .map(String::from)
            .into();
        assert_eq!(
            slice_versions(&all, "1.19.2", "1.21.11").unwrap(),
            ["1.21.11", "1.21.10", "1.19.2"]
        );
        assert!(slice_versions(&all, "1.21.11", "1.19.2").is_err());
    }

    #[test]
    fn libraries() {
        assert_eq!(
            maven_path("org.ow2.asm:asm:9.9").unwrap(),
            "org/ow2/asm/asm/9.9/asm-9.9.jar"
        );
        assert!(maven_path("a:b").is_err());
        let rules = |json| serde_json::from_str::<Vec<Rule>>(json).unwrap();
        assert!(allowed(&[]));
        assert!(allowed(&rules(
            r#"[{"action":"allow","os":{"name":"linux"}}]"#
        )));
        assert!(!allowed(&rules(
            r#"[{"action":"allow","os":{"name":"osx"}}]"#
        )));
        assert!(!allowed(&rules(
            r#"[{"action":"allow"},{"action":"disallow","os":{"name":"linux"}}]"#
        )));
        let lib = |name: &str| LibraryFile {
            name: name.into(),
            path: String::new(),
            url: String::new(),
            sha1: String::new(),
            size: 0,
        };
        let kept = dedupe(vec![
            lib("g:asm:9.9"),
            lib("g:asm:9.6"),
            lib("g:asm:9.6:linux"),
        ]);
        let names: Vec<_> = kept.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["g:asm:9.9", "g:asm:9.6:linux"]);
    }

    /// Instalación real completa (unos 550 MB): `cargo test -- --ignored`.
    /// Con OPENFORGE_TEST_DIR se conserva lo descargado.
    #[tokio::test]
    #[ignore = "necesita Internet"]
    async fn full_install() {
        let temp = tempfile::tempdir().unwrap();
        let dir = std::env::var_os("OPENFORGE_TEST_DIR")
            .map_or_else(|| temp.path().to_path_buf(), PathBuf::from);
        let paths = Paths::create(dir.clone(), dir.join("runtimes")).unwrap();
        let config = Config::load(&dir).unwrap();
        let http = super::super::client().unwrap();
        let versions = list_versions(&http, &config).await.unwrap();
        assert_eq!(versions.first().unwrap(), "1.21.11");
        let (progress, mut rx) = Progress::channel();
        let drain = tokio::spawn(async move {
            let mut last = None;
            while let Some(event) = rx.recv().await {
                assert!(event.total == 0 || event.done <= event.total, "{event:?}");
                last = Some(event);
            }
            last
        });
        install(&http, &paths, &config, Loader::Fabric, "1.21.11", &progress)
            .await
            .unwrap();
        drop(progress);
        assert!(drain.await.unwrap().is_some());
        let info = installed(&paths, &config, Loader::Fabric, "1.21.11")
            .unwrap()
            .unwrap();
        assert_eq!(
            info.main_class,
            "net.fabricmc.loader.impl.launch.knot.KnotClient"
        );
        assert!(
            !info
                .classpath
                .iter()
                .any(|p| p.to_string_lossy().contains("lwjgl"))
        );
        // Un archivo que falta invalida la instalación.
        std::fs::remove_file(paths.files.join(&info.classpath[0])).unwrap();
        assert!(
            installed(&paths, &config, Loader::Fabric, "1.21.11")
                .unwrap()
                .is_none()
        );
    }
}
