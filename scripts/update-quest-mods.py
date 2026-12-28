#!/usr/bin/env python3
# SPDX-License-Identifier: LGPL-3.0-only
"""Genera launcher/quest_mods.json a partir de Pojlib/mods.json.

QuestCraft elige y prueba esos mods en las Quest. Aquí se les añade el hash y el
tamaño, para que el launcher compruebe cada descarga.
"""
import concurrent.futures
import hashlib
import json
import pathlib
import re
import sys
import time
import urllib.parse
import urllib.request
import zipfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
API = "https://api.modrinth.com/v2"
SKIP = {"Simple-Voice-Chat"}  # No es de optimización y pide permiso de micrófono.
CORE = {"Vivecraft", "Fabric-API"}
# Forge: QuestCraft no publica nada. Vivecraft se compila aquí (Vivecraft/ y Vivecraft-1.20.1/) y
# va dentro de la app; el resto son versiones de Modrinth comprobadas arrancando el juego en un PC.
BUNDLED = ROOT / "launcher/bundled"
FORGE_MODS = {
    "1.21.11": {"clumps": "oyuxjkbY", "krypton-fnp": "7Y1IBVoO", "sound-culling": "tOnse8nh"},
    "1.20.1": {"embeddium": "UTbfe5d1", "radium": "n947JjJH", "modernfix": "GFNpglP1",
               "ferrite-core": "DG5Fn9Sz", "entityculling": "cpYS7AdN", "immediatelyfast": "DUaCWd0j",
               "badoptimizations": "o0bSalN4", "clumps": "nAHGB5ls", "krypton-fnp": "sEH8i7QQ"},
}

def get(url):
    request = urllib.request.Request(url, headers={"User-Agent": "OpenForgeVR"})
    for attempt in range(4):
        try:
            with urllib.request.urlopen(request, timeout=30) as response:
                return response.read()
        except OSError:
            if attempt == 3:
                raise
            time.sleep(2 ** attempt)


def api(path):
    return json.loads(get(API + path))


def resolve(mc_version, mod):
    """Devuelve la entrada del mod y los proyectos de Modrinth que necesita."""
    url, slug = mod["download_link"], mod["slug"]
    entry = {"title": slug, "version": mod["version"], "url": url}
    match = re.match(r"https://cdn\.modrinth\.com/data/(\w+)/versions/(\w+)/", url)
    if not match:
        data = get(url)
        name = urllib.parse.unquote(url.rsplit("/", 1)[1])
        entry |= {"project_id": api(f"/project/{slug.lower()}")["id"], "file_name": name, "size": len(data),
                  "sha512": hashlib.sha512(data).hexdigest()}
        return entry, []
    version = api(f"/version/{match[2]}")
    name = urllib.parse.unquote(url.rsplit("/", 1)[1])
    file = next(f for f in version["files"] if f["filename"] == name)
    if mc_version not in version["game_versions"] or "fabric" not in version["loaders"]:
        print(f"AVISO {mc_version}: {slug} {mod['version']} es para "
              f"{version['game_versions']} {version['loaders']}", file=sys.stderr)
    entry |= {"project_id": match[1], "file_name": name, "size": file["size"],
              "sha512": file["hashes"]["sha512"]}
    needs = [d["project_id"] for d in version["dependencies"]
             if d["dependency_type"] == "required" and d["project_id"]]
    return entry, needs


def forge_pack(mc_version):
    path = BUNDLED / f"vivecraft-forge-{mc_version}.jar"
    data = path.read_bytes()
    with zipfile.ZipFile(path) as jar:
        toml = jar.read("META-INF/mods.toml").decode()
    pack = [{"title": "Vivecraft", "version": re.search(r'^version\s*=\s*"(.+?)"', toml, re.M)[1],
             "url": "", "project_id": api("/project/vivecraft")["id"],
             "file_name": path.name, "size": len(data),
             "sha512": hashlib.sha512(data).hexdigest(), "core": True}]
    for slug, version_id in FORGE_MODS[mc_version].items():
        version = api(f"/version/{version_id}")
        file = next(f for f in version["files"] if f["primary"])
        assert "forge" in version["loaders"] and mc_version in version["game_versions"], slug
        pack.append({"title": slug, "version": version["version_number"], "url": file["url"],
                     "project_id": version["project_id"], "file_name": file["filename"],
                     "size": file["size"], "sha512": file["hashes"]["sha512"], "core": False})
    return pack


def main():
    source = json.loads((ROOT / "Pojlib/mods.json").read_text())
    jobs = [(v["name"], m) for v in source["versions"]
            for m in v["coreMods"] + v["defaultMods"] if m["slug"] not in SKIP]
    with concurrent.futures.ThreadPoolExecutor(6) as pool:
        results = list(pool.map(lambda job: resolve(*job), jobs))
    packs, needs = {}, {}
    for (mc_version, mod), (entry, required) in zip(jobs, results):
        entry["core"] = mod["slug"] in CORE
        packs.setdefault(mc_version, []).append(entry)
        needs.setdefault(mc_version, []).extend((mod["slug"], r) for r in required)
    for mc_version, required in needs.items():
        present = {e["project_id"] for e in packs[mc_version]}
        for slug, project in required:
            if project not in present:
                print(f"AVISO {mc_version}: a {slug} le falta {project}", file=sys.stderr)
    for mc_version in FORGE_MODS:
        packs[f"{mc_version}-forge"] = forge_pack(mc_version)
    ids = sorted({e["project_id"] for pack in packs.values() for e in pack})
    query = urllib.parse.urlencode({"ids": json.dumps(ids)})
    titles = {p["id"]: p["title"] for p in api(f"/projects?{query}")}
    for entry in (e for pack in packs.values() for e in pack):
        entry["title"] = titles[entry["project_id"]]
    target = ROOT / "launcher/quest_mods.json"
    target.write_text(json.dumps(packs, indent=2, ensure_ascii=False) + "\n")
    for mc_version, mods in packs.items():
        print(mc_version, len(mods), "mods,", sum(m["size"] for m in mods) // 1_000_000, "MB")


if __name__ == "__main__":
    main()
