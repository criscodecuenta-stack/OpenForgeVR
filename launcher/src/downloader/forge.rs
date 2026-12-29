// SPDX-License-Identifier: LGPL-3.0-only
//! Forge. Su instalador trae la lista de librerías y unos programas Java que
//! renombran y parchean Minecraft. Aquí se descarga todo y se escriben los pasos;
//! los ejecuta `forge-launcher.jar` (Pojlib/forge_launcher) al abrir el juego.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use reqwest::Client;
use serde::Deserialize;
use serde::de::DeserializeOwned;

use super::game::{Job, LibraryFile, LoaderPlan, download_all};
use super::{Checksum, Progress, download};
use crate::config::Config;
use crate::paths::{Paths, safe_join, write_atomic};

const MAVEN: &str = "https://maven.minecraftforge.net/net/minecraftforge/forge";
const MAIN_CLASS: &str = "org.openforgevr.forge.ForgeLauncher";
/// Lo copia Pojlib desde sus recursos antes de cada partida.
const LAUNCHER_JAR: &str = "hacks/forge-launcher.jar";

/// Cambia con el formato de `forge-steps.txt`, que entiende `ForgeLauncher.java`.
pub(super) const STEPS_FORMAT: u32 = 3;

type Archive = zip::ZipArchive<std::fs::File>;

#[derive(Deserialize)]
struct InstallProfile {
    minecraft: String,
    data: HashMap<String, Sided>,
    processors: Vec<Processor>,
    libraries: Vec<Library>,
}

#[derive(Deserialize)]
struct Sided {
    client: String,
}

#[derive(Deserialize)]
struct Processor {
    sides: Option<Vec<String>>,
    jar: String,
    classpath: Vec<String>,
    args: Vec<String>,
    #[serde(default)]
    outputs: HashMap<String, String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct VersionJson {
    main_class: String,
    arguments: Arguments,
    libraries: Vec<Library>,
}

#[derive(Deserialize)]
struct Arguments {
    game: Vec<String>,
    jvm: Vec<String>,
}

#[derive(Deserialize)]
struct Library {
    name: String,
    downloads: Downloads,
}

#[derive(Deserialize)]
struct Downloads {
    artifact: Artifact,
}

#[derive(Deserialize)]
struct Artifact {
    path: String,
    url: String,
    sha1: String,
    size: u64,
}

fn read(archive: &mut Archive, name: &str) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    archive
        .by_name(name)
        .with_context(|| format!("el instalador de Forge no contiene {name}"))?
        .read_to_end(&mut data)?;
    Ok(data)
}

fn read_json<T: DeserializeOwned>(archive: &mut Archive, name: &str) -> Result<T> {
    serde_json::from_slice(&read(archive, name)?).with_context(|| format!("{name} no válido"))
}

/// `grupo:artefacto:versión[:clasificador][@extensión]` → ruta de Maven.
fn artifact_path(name: &str) -> Result<String> {
    let (name, extension) = name.split_once('@').unwrap_or((name, "jar"));
    let path = super::game::maven_path(name)?;
    Ok(format!("{}{extension}", path.trim_end_matches("jar")))
}

pub(super) async fn plan(
    http: &Client,
    paths: &Paths,
    config: &Config,
    mc_version: &str,
    client_jar: &Path,
    mappings: Option<&super::game::Artifact>,
    progress: &Progress,
) -> Result<LoaderPlan> {
    let build = config.forge(mc_version)?;
    let version = &build.version;
    progress.stage(format!("Forge {version}"), 0);
    let dir = paths.version(mc_version)?;
    let installer = dir.join("forge-installer.jar");
    download(
        http,
        &format!("{MAVEN}/{version}/forge-{version}-installer.jar"),
        &installer,
        &Checksum::Sha256(build.installer_sha256.clone()),
        progress,
    )
    .await?;
    let mut archive = zip::ZipArchive::new(std::fs::File::open(&installer)?)?;
    let profile: InstallProfile = read_json(&mut archive, "install_profile.json")?;
    let info: VersionJson = read_json(&mut archive, "version.json")?;
    if profile.minecraft != mc_version {
        bail!("Forge {version} no es para Minecraft {mc_version}");
    }

    let library_dir = paths.libraries();
    // Las que usan los pasos del instalador no van en el classpath del juego.
    prepare(&mut archive, &library_dir, &profile.libraries)?;
    prepare(&mut archive, &library_dir, &info.libraries)?;
    progress.stage(
        "Herramientas de Forge",
        profile
            .libraries
            .iter()
            .map(|l| l.downloads.artifact.size)
            .sum(),
    );
    let mut seen = HashSet::new();
    let mut jobs = Vec::new();
    for artifact in profile.libraries.iter().map(|l| &l.downloads.artifact) {
        if seen.insert(&artifact.path) {
            jobs.push(Job {
                url: artifact.url.clone(),
                dest: safe_join(&library_dir, &artifact.path)?,
                checksum: Checksum::Sha1(artifact.sha1.clone()),
            });
        }
    }
    download_all(http, jobs, progress).await?;

    let patch = dir.join("forge-client.lzma");
    write_atomic(&patch, &read(&mut archive, "data/client.lzma")?)?;
    let (steps, mappings_file) = steps(
        &profile,
        &info,
        &library_dir,
        client_jar,
        &patch,
        mappings.map(|m| m.sha1.as_str()),
    )?;
    // Así no la baja Java al abrir el juego: allí un corte de red lo cerraba.
    if let (Some(file), Some(mappings)) = (mappings_file, mappings) {
        progress.stage("Nombres de Minecraft", mappings.size);
        let checksum = Checksum::Sha1(mappings.sha1.clone());
        download(http, &mappings.url, &file, &checksum, progress).await?;
    }
    let steps_file = dir.join("forge-steps.txt");
    write_atomic(&steps_file, steps.as_bytes())?;

    let mut libraries = Vec::new();
    for lib in info.libraries {
        let artifact = lib.downloads.artifact;
        // Sin URL está el Minecraft parcheado: lo crea y lo añade ForgeLauncher (ver `steps`).
        if !artifact.url.is_empty() {
            libraries.push(LibraryFile {
                name: lib.name,
                path: artifact.path,
                url: artifact.url,
                sha1: artifact.sha1,
                size: artifact.size,
            });
        }
    }
    let library_text = library_dir.display().to_string();
    let mut jvm_args: Vec<String> = info
        .arguments
        .jvm
        .iter()
        .map(|arg| {
            arg.replace("${library_directory}", &library_text)
                .replace("${classpath_separator}", ":")
                .replace("${version_name}", mc_version)
        })
        .collect();
    if let Some(arg) = jvm_args.iter().find(|a| a.contains("${")) {
        bail!("opción de Forge no reconocida: {arg}");
    }
    jvm_args.push("--add-opens=java.base/jdk.internal.loader=ALL-UNNAMED".to_owned());
    jvm_args.push(format!("-Dopenforge.forge.steps={}", steps_file.display()));
    Ok(LoaderPlan {
        main_class: MAIN_CLASS.to_owned(),
        jvm_args,
        libraries,
        generated: vec![PathBuf::from(LAUNCHER_JAR)],
        vanilla_client: false,
    })
}

/// Saca del instalador las librerías que ya trae dentro.
fn prepare(archive: &mut Archive, library_dir: &Path, libraries: &[Library]) -> Result<()> {
    for artifact in libraries.iter().map(|l| &l.downloads.artifact) {
        let entry = format!("maven/{}", artifact.path);
        if archive.index_for_name(&entry).is_some() {
            let data = read(archive, &entry)?;
            write_atomic(&safe_join(library_dir, &artifact.path)?, &data)?;
        }
    }
    Ok(())
}

/// El formato está descrito en `ForgeLauncher.java`. También dice dónde espera Forge
/// los nombres de Mojang, si los usa tal como se descargan.
fn steps(
    profile: &InstallProfile,
    info: &VersionJson,
    library_dir: &Path,
    client_jar: &Path,
    patch: &Path,
    mappings_sha1: Option<&str>,
) -> Result<(String, Option<PathBuf>)> {
    let library = |name: &str| -> Result<String> {
        let path = safe_join(library_dir, &artifact_path(name)?)?;
        Ok(path.display().to_string())
    };
    let mut values = HashMap::from([
        ("SIDE", "client".to_owned()),
        ("MINECRAFT_JAR", client_jar.display().to_string()),
    ]);
    for (key, sided) in &profile.data {
        let value = sided.client.as_str();
        let value = if key == "BINPATCH" {
            patch.display().to_string()
        } else if let Some(name) = value.strip_prefix('[').and_then(|v| v.strip_suffix(']')) {
            library(name)?
        } else {
            value.trim_matches('\'').to_owned()
        };
        values.insert(key, value);
    }
    let fill = |text: &str| -> Result<String> {
        if let Some(name) = text.strip_prefix('[').and_then(|t| t.strip_suffix(']')) {
            return library(name);
        }
        let mut text = text.to_owned();
        for (key, value) in &values {
            text = text.replace(&format!("{{{key}}}"), value);
        }
        if text.starts_with('{') || text.contains('\n') {
            bail!("paso de Forge no reconocido: {text}");
        }
        Ok(text)
    };

    let mut lines = Vec::new();
    let mut mappings_file = None;
    for step in &profile.processors {
        if step
            .sides
            .as_ref()
            .is_some_and(|s| !s.iter().any(|s| s == "client"))
        {
            continue;
        }
        lines.push("step".to_owned());
        for name in std::iter::once(&step.jar).chain(&step.classpath) {
            lines.push(format!("cp={}", library(name)?));
        }
        for arg in &step.args {
            lines.push(format!("arg={}", fill(arg)?));
        }
        if step.outputs.is_empty() {
            // Forge antiguo no declara el resultado; si tiene hash, está en `{X_SHA}`.
            let output = step
                .args
                .iter()
                .skip_while(|a| *a != "--output")
                .nth(1)
                .context("un paso de Forge no dice qué archivo crea")?;
            let path = fill(output)?;
            lines.push(format!("out={path}"));
            let has = |text: &str| step.args.iter().any(|a| a == text);
            let hash = format!("{}_SHA", output.trim_matches(['{', '}']));
            if let Some(sha1) = values.get(hash.as_str()) {
                lines.push(format!("sha1={sha1}"));
            } else if let Some(sha1) = mappings_sha1
                && has("DOWNLOAD_MOJMAPS")
                && !has("--sanitize")
            {
                lines.push(format!("sha1={sha1}"));
                mappings_file = Some(PathBuf::from(path));
            }
        }
        for (output, sha1) in &step.outputs {
            lines.push(format!("out={}", fill(output)?));
            lines.push(format!("sha1={}", fill(sha1)?));
        }
    }
    for artifact in info.libraries.iter().map(|l| &l.downloads.artifact) {
        if artifact.url.is_empty() {
            let path = safe_join(library_dir, &artifact.path)?;
            lines.push(format!("classpath={}", path.display()));
        }
    }
    lines.push(format!("main={}", info.main_class));
    lines.extend(info.arguments.game.iter().map(|a| format!("game={a}")));
    lines.push(String::new());
    Ok((lines.join("\n"), mappings_file))
}

/// Ajustes que Forge necesita en Android; los que ya haya no se tocan.
pub fn write_config(game_dir: &Path) -> Result<()> {
    let files: [(&str, &[u8]); 2] = [
        // Su ventana de carga usa OpenGL a su manera y no funciona aquí.
        ("config/fml.toml", b"earlyWindowControl = false\n"),
        // Embeddium lee las mismas opciones que Sodium: las que QuestCraft usa en las Quest.
        (
            "config/embeddium-options.json",
            include_bytes!("../../../Pojlib/src/main/assets/sodium-options.json"),
        ),
    ];
    for (name, data) in files {
        let path = game_dir.join(name);
        if !path.exists() {
            write_atomic(&path, data)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn artifact_paths() {
        assert_eq!(
            artifact_path("net.minecraft:client:1.21.11:mappings@tsrg").unwrap(),
            "net/minecraft/client/1.21.11/client-1.21.11-mappings.tsrg"
        );
        assert_eq!(artifact_path("a.b:c:1").unwrap(), "a/b/c/1/c-1.jar");
    }

    /// Prepara Forge de verdad: `cargo test -- --ignored`. Con OPENFORGE_TEST_DIR
    /// se conserva lo descargado y se puede abrir con Java.
    #[tokio::test]
    #[ignore = "necesita Internet"]
    async fn plan_downloads_everything_it_mentions() {
        let temp = tempfile::tempdir().unwrap();
        let dir = std::env::var_os("OPENFORGE_TEST_DIR")
            .map_or_else(|| temp.path().to_path_buf(), PathBuf::from);
        let paths = Paths::create(dir.clone(), dir.join("runtimes")).unwrap();
        let config = Config::load(&dir).unwrap();
        let http = super::super::client().unwrap();
        let (progress, _rx) = Progress::channel();
        for (mc_version, count, main) in [
            ("1.21.11", 3, "net.minecraftforge.bootstrap.ForgeBootstrap"),
            ("1.20.1", 6, "cpw.mods.bootstraplauncher.BootstrapLauncher"),
        ] {
            let version_dir = dir.join("versions").join(mc_version);
            let client = version_dir.join("client.jar");
            let info: serde_json::Value = {
                let list: serde_json::Value =
                    super::super::game::json(&http, super::super::game::MANIFEST)
                        .await
                        .unwrap();
                let entry = list["versions"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|v| v["id"] == mc_version)
                    .unwrap();
                super::super::game::json(&http, entry["url"].as_str().unwrap())
                    .await
                    .unwrap()
            };
            let mappings =
                serde_json::from_value(info["downloads"]["client_mappings"].clone()).unwrap();
            let plan = plan(
                &http,
                &paths,
                &config,
                mc_version,
                &client,
                Some(&mappings),
                &progress,
            )
            .await
            .unwrap();
            assert_eq!(plan.generated.len(), 1);
            let steps = std::fs::read_to_string(version_dir.join("forge-steps.txt")).unwrap();
            let values = |key| steps.lines().filter_map(move |l| l.strip_prefix(key));
            assert_eq!(steps.lines().filter(|l| *l == "step").count(), count);
            for path in values("cp=") {
                assert!(Path::new(path).exists(), "{path}");
            }
            // La 1.21.11 los modifica, así que los tiene que preparar Forge.
            let ready =
                values("out=").any(|p| p.ends_with("-mappings.txt") && Path::new(p).exists());
            assert_eq!(ready, mc_version == "1.20.1");
            assert_eq!(values("main=").collect::<Vec<_>>(), [main]);
            // Lo que se crea al abrir el juego no se puede descargar.
            for path in values("classpath=") {
                assert!(plan.libraries.iter().all(|l| !path.ends_with(&l.path)));
            }
        }
    }
}
