// SPDX-License-Identifier: LGPL-3.0-only
//! Chat de voz: qué perfiles necesitan el micrófono y ajustes de Simple Voice Chat.

use std::path::Path;

use anyhow::Result;

use crate::paths::write_atomic;

const CONFIG: &str = "config/voicechat/voicechat-client.properties";
/// Dato del propio mod: si es `true`, el jugador ya ha elegido sus ajustes.
const CONFIGURED: &str = "onboarding_finished";
/// Sin versión, el mod cree que el archivo es antiguo y repite su asistente inicial.
const VERSION: (&str, &str) = ("config_version", "1");
/// De serie empieza silenciado y con una tecla que los mandos no tienen.
const SETTINGS: [(&str, &str); 3] = [
    (CONFIGURED, "true"),
    ("microphone_activation_type", "VOICE"),
    ("muted", "false"),
];

fn has_mod(game_dir: &Path, matches: impl Fn(&str) -> bool) -> bool {
    std::fs::read_dir(game_dir.join("mods")).is_ok_and(|mut files| {
        files.any(|file| {
            file.is_ok_and(|f| {
                let name = f.file_name().to_string_lossy().to_lowercase();
                name.ends_with(".jar") && matches(&name)
            })
        })
    })
}

/// También sirve para otros mods de voz, como Plasmo Voice.
pub fn needs_microphone(game_dir: &Path) -> bool {
    has_mod(game_dir, |name| name.contains("voice"))
}

/// Deja Simple Voice Chat listo para hablar, una sola vez por perfil.
pub fn write_config(game_dir: &Path) -> Result<()> {
    if !has_mod(game_dir, |name| name.starts_with("voicechat-")) {
        return Ok(());
    }
    let path = game_dir.join(CONFIG);
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    if let Some(new) = configure(&old) {
        write_atomic(&path, new.as_bytes())?;
    }
    Ok(())
}

/// `None` si el jugador ya lo tiene configurado. Lo demás del archivo se conserva.
fn configure(old: &str) -> Option<String> {
    let entry = |line: &str| {
        let (key, value) = line.split_once('=')?;
        Some((key.trim().to_owned(), value.trim().to_owned()))
    };
    if old
        .lines()
        .filter_map(entry)
        .any(|(k, v)| k == CONFIGURED && v == "true")
    {
        return None;
    }
    let mut new: String = old
        .lines()
        .filter(|line| entry(line).is_none_or(|(k, _)| SETTINGS.iter().all(|(s, _)| *s != k)))
        .map(|line| format!("{line}\n"))
        .collect();
    let versioned = old.lines().filter_map(entry).any(|(k, _)| k == VERSION.0);
    for (key, value) in SETTINGS.into_iter().chain((!versioned).then_some(VERSION)) {
        new += &format!("{key}={value}\n");
    }
    Some(new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configures_once_and_keeps_other_settings() {
        let old = "# Nota\nmuted=true\nvoice_chat_volume=0.5\nonboarding_finished=false\n";
        let new = configure(old).unwrap();
        assert!(new.contains("# Nota\nvoice_chat_volume=0.5\n"));
        assert!(new.contains("\nmuted=false\n") && !new.contains("muted=true"));
        assert!(new.contains("microphone_activation_type=VOICE"));
        assert!(new.contains("config_version=1\n"));
        assert!(
            !configure("config_version=2")
                .unwrap()
                .contains("config_version=1")
        );
        // Lo que el jugador cambie después dentro del juego no se toca.
        assert_eq!(configure(&new.replace("muted=false", "muted=true")), None);
    }

    #[test]
    fn only_with_a_voice_mod() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("mods")).unwrap();
        std::fs::write(dir.path().join("mods/sodium.jar"), "").unwrap();
        write_config(dir.path()).unwrap();
        assert!(!needs_microphone(dir.path()) && !dir.path().join(CONFIG).exists());
        std::fs::write(
            dir.path().join("mods/voicechat-fabric-1.20.1-2.6.28.jar"),
            "",
        )
        .unwrap();
        write_config(dir.path()).unwrap();
        assert!(needs_microphone(dir.path()) && dir.path().join(CONFIG).exists());
    }
}
