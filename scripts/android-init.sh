#!/bin/bash
# SPDX-License-Identifier: LGPL-3.0-only
# Crea de nuevo launcher/gen/android con el package name de tauri.conf.json.
set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/env.sh
cd launcher
rm -rf gen/android
npx tauri android init --ci --skip-targets-install
cd gen/android
# Tauri 2.13 exige compilar con 36; el comportamiento lo decide targetSdk.
sed -i 's/compileSdk = [0-9]*/compileSdk = 36/; s/targetSdk = [0-9]*/targetSdk = 35/' app/build.gradle.kts
echo 'apply(from = "../../../android/pojlib.gradle")' >> app/build.gradle.kts
# El gamepad remapper de Pojlib solo está en JitPack.
python3 - <<'PY'
import pathlib
p = pathlib.Path("build.gradle.kts")
old = "allprojects {\n    repositories {\n        google()\n        mavenCentral()\n"
text = p.read_text()
if old not in text:
    raise SystemExit("build.gradle.kts ha cambiado: revisa scripts/android-init.sh")
p.write_text(text.replace(old, old + '        maven("https://jitpack.io") { content { includeGroupByRegex("com\\\\.github\\\\..*") } }\n'))

# Horizon OS: el launcher es el panel 2D de una app que también tiene parte inmersiva.
p = pathlib.Path("app/src/main/AndroidManifest.xml")
old = '<category android:name="android.intent.category.LAUNCHER" />\n'
text = p.read_text()
if text.count(old) != 1:
    raise SystemExit("AndroidManifest.xml ha cambiado: revisa scripts/android-init.sh")
p.write_text(text.replace(old, old + '                <category android:name="com.oculus.intent.category.2D" />\n'))
PY
grep -q 'compileSdk = 36' app/build.gradle.kts && grep -q 'targetSdk = 35' app/build.gradle.kts
