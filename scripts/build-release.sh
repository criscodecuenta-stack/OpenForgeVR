#!/bin/bash
# SPDX-License-Identifier: LGPL-3.0-only
# Compila Pojlib y el launcher, y deja un APK firmado en out/.
#
# La clave está fuera del proyecto, en $OPENFORGE_KEYS. Hay que guardarla: con otra
# clave, Android no deja actualizar la app sin desinstalarla (y perder los mundos).
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT=$PWD
source scripts/env.sh
export GRADLE_USER_HOME="$OPENFORGE_TOOLS/gradle"
KEYS="${OPENFORGE_KEYS:-$OPENFORGE_TOOLS/keys}"
BUILD_TOOLS="$ANDROID_HOME/build-tools/36.0.0"
VERSION=$(python3 -c 'import json; print(json.load(open("launcher/tauri.conf.json"))["version"])')

if [ ! -f "$KEYS/release.jks" ]; then
    mkdir -p "$KEYS"
    chmod 700 "$KEYS"
    (umask 077; head -c 24 /dev/urandom | base64 | tr -d '/+=\n' > "$KEYS/password")
    keytool -genkeypair -keystore "$KEYS/release.jks" -storetype PKCS12 -alias openforgevr \
        -keyalg RSA -keysize 4096 -validity 10950 -dname "CN=OpenForge VR" \
        -storepass:file "$KEYS/password"
    chmod 600 "$KEYS/release.jks"
fi

(cd Pojlib && ./gradlew assembleRelease --console=plain)
[ -d launcher/gen/android ] || scripts/android-init.sh
(cd launcher && RUSTC_WRAPPER="$ROOT/scripts/rustc-remap.sh" \
    CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$OPENFORGE_TOOLS/target-android}" \
    npx tauri android build --apk --target aarch64)

mkdir -p out
OUT="$ROOT/out/OpenForgeVR-$VERSION.apk"
"$BUILD_TOOLS/zipalign" -f -P 16 4 \
    launcher/gen/android/app/build/outputs/apk/universal/release/app-universal-release-unsigned.apk "$OUT"
"$BUILD_TOOLS/apksigner" sign --ks "$KEYS/release.jks" --ks-pass "file:$KEYS/password" "$OUT"
rm -f "$OUT.idsig"
"$BUILD_TOOLS/apksigner" verify --min-sdk-version 33 "$OUT"
if unzip -p "$OUT" "lib/*" | grep -aF "$HOME/" > /dev/null; then
    echo "El APK contiene rutas de este ordenador" >&2
    exit 1
fi
(cd out && sha256sum "OpenForgeVR-$VERSION.apk" | tee "OpenForgeVR-$VERSION.apk.sha256")
