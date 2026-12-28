// SPDX-License-Identifier: LGPL-3.0-only
//! Descarga del juego, Fabric y el JRE, con comprobación de hashes.

pub mod forge;
mod game;

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use futures_util::StreamExt;
use reqwest::Client;
use serde::Serialize;
use sha1::{Digest, Sha1};
use sha2::{Sha256, Sha512};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;

pub use game::{install, installed, list_versions};

const ATTEMPTS: u32 = 4;

pub fn client() -> Result<Client> {
    Ok(Client::builder()
        .user_agent(concat!("openforgevr/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .connect_timeout(Duration::from_secs(20))
        .read_timeout(Duration::from_secs(30))
        .build()?)
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ProgressEvent {
    pub stage: String,
    pub done: u64,
    pub total: u64,
}

/// Progreso de la etapa actual; cada cambio se envía por el canal.
#[derive(Clone)]
pub struct Progress(Arc<ProgressInner>);

struct ProgressInner {
    tx: mpsc::Sender<ProgressEvent>,
    stage: Mutex<String>,
    done: AtomicU64,
    total: AtomicU64,
}

impl Progress {
    pub fn channel() -> (Self, mpsc::Receiver<ProgressEvent>) {
        let (tx, rx) = mpsc::channel(64);
        let inner = ProgressInner {
            tx,
            stage: Mutex::default(),
            done: AtomicU64::new(0),
            total: AtomicU64::new(0),
        };
        (Self(Arc::new(inner)), rx)
    }

    pub fn stage(&self, stage: impl Into<String>, total: u64) {
        let stage = stage.into();
        log::info!("{stage}");
        *self.0.stage.lock().unwrap() = stage;
        self.0.done.store(0, Ordering::Relaxed);
        self.0.total.store(total, Ordering::Relaxed);
        self.send();
    }

    pub fn add(&self, bytes: u64) {
        self.0.done.fetch_add(bytes, Ordering::Relaxed);
        self.send();
    }

    fn undo(&self, bytes: u64) {
        self.0.done.fetch_sub(bytes, Ordering::Relaxed);
    }

    fn send(&self) {
        // Si la interfaz va con retraso se salta un aviso; la descarga no espera.
        let _ = self.0.tx.try_send(ProgressEvent {
            stage: self.0.stage.lock().unwrap().clone(),
            done: self.0.done.load(Ordering::Relaxed),
            total: self.0.total.load(Ordering::Relaxed),
        });
    }
}

#[derive(Clone, Debug)]
pub enum Checksum {
    Sha1(String),
    Sha256(String),
    Sha512(String),
}

enum Hasher {
    Sha1(Sha1),
    Sha256(Sha256),
    Sha512(Sha512),
}

impl Checksum {
    fn hasher(&self) -> Hasher {
        match self {
            Self::Sha1(_) => Hasher::Sha1(Sha1::new()),
            Self::Sha256(_) => Hasher::Sha256(Sha256::new()),
            Self::Sha512(_) => Hasher::Sha512(Sha512::new()),
        }
    }

    fn matches(&self, hasher: Hasher) -> bool {
        let (Self::Sha1(expected) | Self::Sha256(expected) | Self::Sha512(expected)) = self;
        hasher.hex().eq_ignore_ascii_case(expected)
    }
}

impl Hasher {
    fn update(&mut self, bytes: &[u8]) {
        match self {
            Self::Sha1(h) => h.update(bytes),
            Self::Sha256(h) => h.update(bytes),
            Self::Sha512(h) => h.update(bytes),
        }
    }

    fn hex(self) -> String {
        match self {
            Self::Sha1(h) => format!("{:x}", h.finalize()),
            Self::Sha256(h) => format!("{:x}", h.finalize()),
            Self::Sha512(h) => format!("{:x}", h.finalize()),
        }
    }
}

async fn is_valid(path: &Path, checksum: &Checksum) -> bool {
    let Ok(mut file) = tokio::fs::File::open(path).await else {
        return false;
    };
    let mut hasher = checksum.hasher();
    let mut buffer = vec![0; 128 * 1024];
    loop {
        match file.read(&mut buffer).await {
            Ok(0) => return checksum.matches(hasher),
            Ok(n) => hasher.update(&buffer[..n]),
            Err(_) => return false,
        }
    }
}

/// Descarga `url` en `dest` si falta o está dañado. El archivo solo aparece
/// con su nombre final cuando el hash coincide.
pub async fn download(
    http: &Client,
    url: &str,
    dest: &Path,
    checksum: &Checksum,
    progress: &Progress,
) -> Result<()> {
    if is_valid(dest, checksum).await {
        progress.add(tokio::fs::metadata(dest).await?.len());
        return Ok(());
    }
    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let mut part = dest.as_os_str().to_owned();
    part.push(".part");
    let part = std::path::PathBuf::from(part);

    let mut attempt = 1;
    loop {
        let mut received = 0;
        match fetch(http, url, &part, checksum, progress, &mut received).await {
            Ok(()) => break,
            Err(error) => {
                progress.undo(received);
                let _ = tokio::fs::remove_file(&part).await;
                if attempt == ATTEMPTS {
                    return Err(error.context(format!("no se pudo descargar {url}")));
                }
                log::warn!("Intento {attempt} de {url}: {error:#}");
                tokio::time::sleep(Duration::from_secs(1 << attempt)).await;
                attempt += 1;
            }
        }
    }
    tokio::fs::rename(&part, dest)
        .await
        .with_context(|| format!("no se pudo guardar {}", dest.display()))
}

async fn fetch(
    http: &Client,
    url: &str,
    part: &Path,
    checksum: &Checksum,
    progress: &Progress,
    received: &mut u64,
) -> Result<()> {
    let response = http.get(url).send().await?.error_for_status()?;
    let mut file = tokio::fs::File::create(part).await?;
    let mut hasher = checksum.hasher();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        hasher.update(&chunk);
        file.write_all(&chunk).await?;
        *received += chunk.len() as u64;
        progress.add(chunk.len() as u64);
    }
    file.flush().await?;
    if !checksum.matches(hasher) {
        bail!("el archivo descargado no coincide con su hash");
    }
    Ok(())
}
