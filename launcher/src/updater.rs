// SPDX-License-Identifier: LGPL-3.0-only
//! Actualizaciones de la app desde las publicaciones de GitHub (`update_repo`).
//!
//! El hash protege de descargas dañadas; quien garantiza el origen es Android, que
//! rechaza un APK que no lleve la misma firma que la app instalada.

use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use reqwest::{Client, StatusCode};
use serde::Deserialize;

use crate::downloader::{Checksum, Progress, download};
use crate::paths::{Paths, safe_join};

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    browser_download_url: String,
    /// `sha256:…`, calculado por GitHub.
    digest: Option<String>,
}

#[derive(Debug, PartialEq)]
pub struct Update {
    pub version: String,
    url: String,
    sha256: String,
    size: u64,
}

fn parse_version(text: &str) -> Option<[u32; 3]> {
    let mut parts = text.trim_start_matches('v').split('.').map(str::parse);
    let version = [
        parts.next()?.ok()?,
        parts.next()?.ok()?,
        parts.next()?.ok()?,
    ];
    parts.next().is_none().then_some(version)
}

fn pick(release: Release, current: &str) -> Result<Option<Update>> {
    let current = parse_version(current).context("versión de la app no válida")?;
    // Una etiqueta que no sea una versión no es una actualización de la app.
    let Some(new) = parse_version(&release.tag_name).filter(|new| *new > current) else {
        return Ok(None);
    };
    let version = new.map(|n| n.to_string()).join(".");
    let Some(asset) = release
        .assets
        .into_iter()
        .find(|a| a.name.ends_with(".apk"))
    else {
        return Ok(None); // Aún se está subiendo.
    };
    let sha256 = asset
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
        .context("GitHub no da el hash de la actualización")?
        .to_owned();
    Ok(Some(Update {
        version,
        url: asset.browser_download_url,
        sha256,
        size: asset.size,
    }))
}

pub async fn check(http: &Client, repo: &str, current: &str) -> Result<Option<Update>> {
    if repo.is_empty() {
        return Ok(None);
    }
    let response = http
        .get(format!(
            "https://api.github.com/repos/{repo}/releases/latest"
        ))
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .context("no se pudo buscar actualizaciones")?;
    if response.status() == StatusCode::NOT_FOUND {
        return Ok(None); // Sin publicaciones todavía.
    }
    pick(response.error_for_status()?.json().await?, current)
}

fn folder(paths: &Paths) -> PathBuf {
    paths.files.join("updates")
}

pub async fn fetch(
    http: &Client,
    paths: &Paths,
    update: &Update,
    progress: &Progress,
) -> Result<PathBuf> {
    let dest = safe_join(
        &folder(paths),
        &format!("OpenForgeVR-{}.apk", update.version),
    )?;
    progress.stage(
        format!("Descargando OpenForge VR {}", update.version),
        update.size,
    );
    let checksum = Checksum::Sha256(update.sha256.clone());
    download(http, &update.url, &dest, &checksum, progress).await?;
    if !dest.is_file() {
        bail!("la actualización no se ha guardado");
    }
    Ok(dest)
}

/// Ya instalada, la descarga solo ocupa sitio.
pub fn clean(paths: &Paths) {
    let _ = std::fs::remove_dir_all(folder(paths));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, assets: &str) -> Release {
        serde_json::from_str(&format!(r#"{{"tag_name":"{tag}","assets":[{assets}]}}"#)).unwrap()
    }

    const APK: &str = r#"{"name":"OpenForgeVR-0.10.0.apk","size":5,
        "browser_download_url":"https://github.com/x.apk","digest":"sha256:ab"}"#;

    #[test]
    fn only_newer_complete_releases() {
        let update = pick(release("v0.10.0", APK), "0.9.1").unwrap().unwrap();
        assert_eq!(
            (update.version.as_str(), update.sha256.as_str()),
            ("0.10.0", "ab")
        );
        for (tag, assets) in [
            ("v0.9.1", APK),
            ("v0.9.0", APK),
            ("nightly", APK),
            ("v1.0.0", ""),
        ] {
            assert_eq!(pick(release(tag, assets), "0.9.1").unwrap(), None, "{tag}");
        }
        let no_hash = r#"{"name":"a.apk","size":5,"browser_download_url":"https://x"}"#;
        assert!(pick(release("v1.0.0", no_hash), "0.9.1").is_err());
    }

    /// Descarga la última versión publicada como si la app fuera muy antigua.
    #[tokio::test]
    #[ignore = "necesita Internet"]
    async fn downloads_published_release() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::create(dir.path().to_path_buf(), dir.path().join("runtimes")).unwrap();
        let config = crate::config::Config::load(dir.path()).unwrap();
        let http = crate::downloader::client().unwrap();
        let repo = &config.update_repo;
        let update = check(&http, repo, "0.0.1").await.unwrap().unwrap();
        let (progress, _rx) = Progress::channel();
        let apk = fetch(&http, &paths, &update, &progress).await.unwrap();
        assert_eq!(std::fs::metadata(apk).unwrap().len(), update.size);
        assert_eq!(check(&http, repo, &update.version).await.unwrap(), None);
        clean(&paths);
        assert!(!folder(&paths).exists());
    }
}
