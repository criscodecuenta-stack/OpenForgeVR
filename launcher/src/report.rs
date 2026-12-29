// SPDX-License-Identifier: LGPL-3.0-only
//! Informes de fallos: texto sin datos personales y enlace para crearlo en GitHub.
//!
//! La app no lo envía: abre GitHub con el texto puesto, y lo publica la persona.

use std::collections::HashSet;
use std::path::Path;
use std::sync::LazyLock;

use anyhow::{Context, Result, bail};
use regex::Regex;
use reqwest::Url;

/// GitHub rechaza direcciones de más de 8 KB, contando lo que ocupan ya codificadas.
const MAX_URL: usize = 7800;
const MAX_LOG: usize = 4600;
const MAX_LINE: usize = 280;

static SECRETS: LazyLock<Vec<(Regex, &str)>> = LazyLock::new(|| {
    [
        (
            r#"(?i)((?:access|refresh|id)_?token["']?[\s,:=]+)[^\s,]+"#,
            "${1}<oculto>",
        ),
        (r"eyJ[\w-]+\.[\w-]+(?:\.[\w-]*)?", "<oculto>"),
        (
            r"(?i)\b[0-9a-f]{8}-?(?:[0-9a-f]{4}-?){3}[0-9a-f]{12}\b",
            "<id>",
        ),
        (r"(?i)(connecting to )[^,\s]+", "${1}<servidor>"),
        (r"\b\d{1,3}(?:\.\d{1,3}){3}\b", "<ip>"),
        (r"(?i)\b(?:[0-9a-f]{1,4}:){4,7}[0-9a-f]{0,4}", "<ip>"),
        (r"[\w.+-]+@[\w-]+\.[a-z]{2,}", "<correo>"),
        (r"/(home|Users)/[^/\s:]+", "/$1/<usuario>"),
    ]
    .map(|(pattern, with)| (Regex::new(pattern).expect("expresión fija"), with))
    .into()
});

static IMPORTANT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"Exception|Caused by|FATAL|/ERROR|\bERROR\b|\bError\b|rror:|failed|Exit code")
        .expect("expresión fija")
});

pub fn clean(text: &str, username: Option<&str>) -> String {
    let mut text = text.to_owned();
    if let Some(name) = username.filter(|n| n.len() > 2) {
        text = text.replace(name, "<jugador>");
    }
    for (pattern, with) in SECRETS.iter() {
        text = pattern.replace_all(&text, *with).into_owned();
    }
    text
}

fn encoded_len(text: &str) -> usize {
    text.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b" -_.*".contains(&b) {
                1
            } else {
                3
            }
        })
        .sum()
}

/// Los primeros errores, que suelen ser la causa, y lo último que pasó.
fn excerpt(log: &str) -> String {
    let mut seen = HashSet::new();
    let lines: Vec<String> = log
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.contains("[CHAT]"))
        .map(|l| l.chars().take(MAX_LINE).collect::<String>())
        // El mismo aviso puede salir cientos de veces, solo con otra hora.
        .filter(|l| seen.insert(l.split_once("] ").map_or(l.as_str(), |(_, m)| m).to_owned()))
        .collect();
    let mut keep = vec![false; lines.len()];
    let mut left = MAX_LOG;
    let mut take = |keep: &mut Vec<bool>, i: usize, reserve: usize| {
        let cost = encoded_len(&lines[i]) + 3;
        if keep[i] {
            return true;
        }
        let fits = left >= cost + reserve;
        if fits {
            left -= cost;
            keep[i] = true;
        }
        fits
    };
    for i in (0..lines.len()).filter(|&i| IMPORTANT.is_match(&lines[i])) {
        if !take(&mut keep, i, MAX_LOG / 2) {
            break;
        }
    }
    for i in (0..lines.len()).rev() {
        if !take(&mut keep, i, 0) {
            break;
        }
    }
    let mut text = String::new();
    let mut skipped = false;
    for (line, keep) in lines.iter().zip(keep) {
        if keep {
            if skipped {
                text += "…\n";
            }
            text += line;
            text.push('\n');
        }
        skipped = !keep;
    }
    text
}

static THROWN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"^(?:Exception in thread "[^"]*" )?((?:[a-z]\w*\.)+\w*(?:Exception|Error)\w*(?::.*)?)$"#,
    )
    .expect("expresión fija")
});

/// El motivo de fondo del último error de Java, para enseñarlo en vez de un número.
pub fn cause(log: &Path, username: Option<&str>) -> Option<String> {
    let bytes = std::fs::read(log).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    let start = lines.iter().rposition(|l| THROWN.is_match(l))?;
    let mut reason = THROWN.captures(lines[start])?[1].to_owned();
    for line in &lines[start + 1..] {
        if let Some(cause) = line.strip_prefix("Caused by: ") {
            reason = cause.to_owned();
        } else if !line.starts_with(char::is_whitespace) {
            break;
        }
    }
    Some(clean(&reason, username).chars().take(MAX_LINE).collect())
}

/// `facts`: versión, gafas, perfil… `log`: el de la última partida, si lo hay.
pub fn build(facts: &[(&str, String)], log: &Path, username: Option<&str>) -> String {
    let mut text: String = facts.iter().map(|(k, v)| format!("- {k}: {v}\n")).collect();
    text = clean(&text, username);
    match std::fs::read(log) {
        Ok(bytes) => {
            // Se limpia antes de cortar: medio token no se reconocería.
            let log = clean(&String::from_utf8_lossy(&bytes), username).replace("```", "'''");
            text += &format!("\nÚltima partida:\n```\n{}```\n", excerpt(&log));
        }
        Err(_) => text += "\nSin registro de ninguna partida.\n",
    }
    text
}

pub fn issue_url(repo: &str, description: &str, report: &str) -> Result<Url> {
    let description = description.trim();
    if description.is_empty() {
        bail!("cuenta qué ha pasado");
    }
    let title: String = description
        .lines()
        .next()
        .unwrap_or_default()
        .chars()
        .take(70)
        .collect();
    let body = format!("{description}\n\n### Datos\n{report}");
    let url = Url::parse_with_params(
        &format!("https://github.com/{repo}/issues/new"),
        [("title", title), ("body", body)],
    )
    .context("update_repo no es válido")?;
    if url.as_str().len() > MAX_URL {
        bail!("el texto es demasiado largo: resúmelo un poco");
    }
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hides_personal_data() {
        let log = "--username, Cris_01, --accessToken, eyJhbGci.abc.def, --uuid, \
            0123456789abcdef0123456789abcdef\n\"access_token\":\"secreto\"\n\
            Connecting to mi.server.net, 25565\n10.0.0.7:24454 a@b.com /home/ana/x\n";
        let text = clean(log, Some("Cris_01"));
        for secret in [
            "Cris_01",
            "eyJ",
            "abc.def",
            "0123456789abcdef",
            "secreto",
            "mi.server",
            "10.0.0.7",
            "a@b.com",
            "ana",
        ] {
            assert!(!text.contains(secret), "{secret}: {text}");
        }
        assert!(text.contains("25565"));
        assert_eq!(
            clean("[18:15:27] Forge 47.4.32", None),
            "[18:15:27] Forge 47.4.32"
        );
    }

    #[test]
    fn finds_the_cause_of_a_crash() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("latestlog.txt");
        let read = |log: &str| {
            std::fs::write(&path, log).unwrap();
            cause(&path, None)
        };
        let step = "[OpenForge] Preparando Forge: paso 2 de 6\n\
            Exception in thread \"main\" java.lang.RuntimeException: java.net.UnknownHostException: a.b\n\
            \tat x.Y.z(Y.java:1)\nCaused by: java.net.UnknownHostException: a.b\n\t... 3 more\n\
            Java Exit code: 1\n";
        assert_eq!(read(step).unwrap(), "java.net.UnknownHostException: a.b");
        let late = "java.io.IOException: aviso viejo\n\tat x.Y.z(Y.java:1)\nlisto\njava.lang.OutOfMemoryError\nfin\n";
        assert_eq!(read(late).unwrap(), "java.lang.OutOfMemoryError");
        assert_eq!(read("[main/INFO] todo bien\nJava Exit code: 1\n"), None);
        assert_eq!(cause(&dir.path().join("no"), None), None);
    }

    #[test]
    fn keeps_first_error_and_end_and_fits_in_a_link() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("latestlog.txt");
        let mut log = String::from("[1] [CHAT] <ana> hola\n[1] java.lang.Exception: la causa ñ\n");
        for i in 0..5000 {
            log += &format!("[{i}] ERROR repetido\n[{i}] línea número {i}\n");
        }
        std::fs::write(&path, log + "[2] Java Exit code: 1\n").unwrap();
        let report = build(&[("App", "0.2.0".into())], &path, Some("ana"));
        assert!(report.contains("la causa ñ") && report.contains("Exit code: 1"));
        assert!(!report.contains("hola"));
        assert_eq!(report.matches("repetido").count(), 1);
        let url = issue_url("a/b", &"No abre. ".repeat(60), &report).unwrap();
        assert!(
            url.as_str()
                .starts_with("https://github.com/a/b/issues/new?title=No+abre.")
        );
        assert!(issue_url("a/b", "  ", &report).is_err());
    }
}
