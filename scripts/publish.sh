#!/bin/bash
# SPDX-License-Identifier: LGPL-3.0-only
# Publica en GitHub el APK de out/ como la versión de tauri.conf.json.
# Las gafas buscan ahí las actualizaciones: publicarlo es enviarlo a todos los jugadores.
# Uso: scripts/publish.sh "Qué cambia en esta versión"
set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/env.sh
NOTES="${1:?Falta el texto con los cambios}"
VERSION=$(python3 -c 'import json; print(json.load(open("launcher/tauri.conf.json"))["version"])')
REPO=$(python3 -c 'import json; print(json.load(open("launcher/config.json"))["update_repo"])')
APK="out/OpenForgeVR-$VERSION.apk"
[ -n "$REPO" ] || { echo "Falta update_repo en launcher/config.json" >&2; exit 1; }
[ -z "$(git status --porcelain)" ] || { echo "Hay cambios sin guardar en git" >&2; exit 1; }
[ "$(git rev-parse HEAD)" = "$(git rev-parse '@{upstream}')" ] || { echo "Falta git push" >&2; exit 1; }
(cd out && sha256sum -c "OpenForgeVR-$VERSION.apk.sha256")
gh release create "v$VERSION" "$APK" "$APK.sha256" --repo "$REPO" --target "$(git rev-parse HEAD)" \
    --title "OpenForge VR $VERSION" --notes "$NOTES"
