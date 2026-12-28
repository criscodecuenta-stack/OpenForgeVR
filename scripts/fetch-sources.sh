#!/bin/bash
# SPDX-License-Identifier: LGPL-3.0-only
# Descarga Pojlib y Vivecraft y les aplica nuestros cambios (patches/).
set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/env.sh
while IFS='|' read -r dir url branch commit patch; do
    [[ -z "$dir" || "$dir" == \#* ]] && continue
    if [ -e "$dir" ]; then
        echo "$dir ya existe: no se toca"
        continue
    fi
    git clone --filter=blob:none --no-checkout --branch "$branch" "$url" "$dir"
    git -C "$dir" checkout -b openforge "$commit"
    git -C "$dir" apply --index "../patches/$patch"
done < scripts/sources.txt
# Ya no se usa Unity (ver scripts/export-patches.sh).
git -C Pojlib rm -q --cached --ignore-unmatch libs/unity-classes.jar
rm -f Pojlib/libs/unity-classes.jar
# Las librerías nativas de Pojlib están en Git LFS.
(cd Pojlib && git lfs install --local && git lfs pull)
