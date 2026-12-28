#!/bin/bash
# SPDX-License-Identifier: LGPL-3.0-only
# Guarda en patches/ los cambios hechos en Pojlib y Vivecraft. Ejecutar antes de publicar.
set -euo pipefail
cd "$(dirname "$0")/.."
while IFS='|' read -r dir _ _ commit patch; do
    [[ -z "$dir" || "$dir" == \#* ]] && continue
    # Un índice aparte: así no cambia lo que haya preparado en el fork.
    index=$(mktemp -u)
    cp "$(git -C "$dir" rev-parse --path-format=absolute --git-path index)" "$index"
    export GIT_INDEX_FILE="$index"
    # forge-launcher.jar y version los genera la compilación.
    git -C "$dir" -c filter.lfs.clean=cat -c filter.lfs.smudge=cat -c filter.lfs.required=false add -A -- . \
        ':!src/main/assets/hacks/forge-launcher.jar' ':!src/main/assets/lwjgl/version' ':!*.so'
    # unity-classes.jar es de Unity: un parche que lo borra lo llevaría dentro.
    git -C "$dir" diff --cached --binary "$commit" -- . \
        ':!src/main/assets/hacks/forge-launcher.jar' ':!src/main/assets/lwjgl/version' ':!*.so' ':!libs/unity-classes.jar' > "patches/$patch"
    unset GIT_INDEX_FILE
    rm -f "$index"
    echo "$patch: $(grep -c '^diff ' "patches/$patch") archivos"
done < scripts/sources.txt
