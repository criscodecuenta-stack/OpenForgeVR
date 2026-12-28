# SPDX-License-Identifier: LGPL-3.0-only
# Uso: source scripts/env.sh
# Herramientas de compilación. Se puede cambiar la carpeta con OPENFORGE_TOOLS.
: "${OPENFORGE_TOOLS:=${XDG_DATA_HOME:-$HOME/.local/share}/openforgevr}"
export OPENFORGE_TOOLS
export RUSTUP_HOME="$OPENFORGE_TOOLS/rustup" CARGO_HOME="$OPENFORGE_TOOLS/cargo"
export JAVA_HOME="$OPENFORGE_TOOLS/jdk17"
export ANDROID_HOME="$OPENFORGE_TOOLS/sdk"
export NDK_HOME="$ANDROID_HOME/ndk/26.1.10909125"
export ANDROID_NDK_HOME="$NDK_HOME"
_ndk_bin="$NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin"
export PATH="$OPENFORGE_TOOLS/bin:$CARGO_HOME/bin:$OPENFORGE_TOOLS/node/bin:$JAVA_HOME/bin:$ANDROID_HOME/platform-tools:$PATH"
# API 33 = minSdk
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$_ndk_bin/aarch64-linux-android33-clang"
export CC_aarch64_linux_android="$CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER"
export AR_aarch64_linux_android="$_ndk_bin/llvm-ar"
unset _ndk_bin
