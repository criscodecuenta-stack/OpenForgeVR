// SPDX-License-Identifier: LGPL-3.0-only
//! Qué gafas son y qué ajustes les van bien.

use serde::Serialize;

use crate::profiles::{Loader, Profile, Tuning};

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Device {
    pub model: String,
    pub memory_mb: u32,
}

impl Device {
    pub fn detect() -> Self {
        let memory_mb = std::fs::read_to_string("/proc/meminfo")
            .ok()
            .and_then(|text| parse_memory(&text))
            .unwrap_or(0);
        Self {
            model: model(),
            memory_mb,
        }
    }

    /// Las Quest 3 y 3S tienen el doble de gráfica que las 2 y la Pro.
    fn is_fast(&self) -> bool {
        self.model.contains("Quest 3")
    }

    /// Lo más alto que deja sitio al sistema, a los gráficos y a Vivecraft.
    pub fn recommended(&self, target: (&str, Loader)) -> Tuning {
        let ram_mb = match self.memory_mb {
            0..7000 => 2048,
            7000..11000 => 3072,
            _ => 4096,
        };
        // Sin Sodium ni Embeddium, dibujar lejos cuesta mucho más.
        let accelerated = target != ("1.21.11", Loader::Forge);
        let render_distance = match (self.is_fast(), accelerated) {
            (true, true) => 8,
            (true, false) | (false, true) => 6,
            (false, false) => 4,
        };
        Tuning {
            ram_mb,
            render_distance,
        }
    }

    pub fn tuning(&self, profile: &Profile) -> Tuning {
        profile
            .custom
            .unwrap_or_else(|| self.recommended((&profile.mc_version, profile.loader)))
    }
}

fn parse_memory(meminfo: &str) -> Option<u32> {
    let line = meminfo.lines().find(|l| l.starts_with("MemTotal:"))?;
    let kib: u32 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kib / 1024)
}

/// Horizon OS escribe `Quest_3S` o `Quest 3S` según la versión.
#[cfg(target_os = "android")]
fn model() -> String {
    use std::ffi::{CStr, c_char, c_int};
    unsafe extern "C" {
        fn __system_property_get(name: *const c_char, value: *mut c_char) -> c_int;
    }
    let mut value = [0u8; 92]; // PROP_VALUE_MAX
    // SAFETY: el nombre acaba en cero y el búfer tiene el tamaño que pide Android.
    unsafe { __system_property_get(c"ro.product.model".as_ptr(), value.as_mut_ptr().cast()) };
    CStr::from_bytes_until_nul(&value)
        .map(|v| v.to_string_lossy().replace('_', " "))
        .unwrap_or_default()
}

#[cfg(not(target_os = "android"))]
fn model() -> String {
    std::env::var("OPENFORGE_MODEL").unwrap_or_else(|_| "PC".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recommends_by_headset() {
        // El valor de las Quest 3S es el que dan unas de verdad.
        assert_eq!(
            parse_memory("MemTotal:        7943208 kB\nMemFree: 1 kB"),
            Some(7757)
        );
        let quest = |model: &str, memory_mb| Device {
            model: model.into(),
            memory_mb,
        };
        let get = |d: &Device, v, l| {
            let t = d.recommended((v, l));
            (t.ram_mb, t.render_distance)
        };
        let q3s = quest("Quest 3S", 7757);
        assert_eq!(get(&q3s, "1.21.11", Loader::Fabric), (3072, 8));
        assert_eq!(get(&q3s, "1.20.1", Loader::Forge), (3072, 8));
        assert_eq!(get(&q3s, "1.21.11", Loader::Forge), (3072, 6));
        let q2 = quest("Quest 2", 5700);
        assert_eq!(get(&q2, "1.21.11", Loader::Fabric), (2048, 6));
        assert_eq!(get(&q2, "1.21.11", Loader::Forge), (2048, 4));
    }
}
