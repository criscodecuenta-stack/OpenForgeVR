#!/bin/bash
# SPDX-License-Identifier: LGPL-3.0-only
# RUSTC_WRAPPER: evita que el APK lleve dentro rutas del ordenador que lo compila.
exec "$@" --remap-path-prefix="$HOME=/build"
