"""Extractor for the "auris-cargo-workspace" projection.

Graph of the Cargo workspace: every internal crate (crates/*/Cargo.toml) and
the external crates they depend on, with normal / dev / build edges. Internal
edges are checked against the intended layering so unwanted coupling shows up:

    layer 0  auris-core                      (models, settings: no internal deps)
    layer 1  auris-store, auris-sources, auris-player, auris-plugins, auris-updater
    layer 2  auris-library                   (index and scan, over the storage port)
    layer 3  auris-web                       (transport: REST, Subsonic, MPD)
    layer 4  auris                           (binary)

An internal dependency that does not point to a strictly lower layer is
flagged with data.layering = "violation" (dev-dependencies are exempt).

Parses Cargo.toml with tomllib: no cargo invocation, no compilation.
"""

import os
import posixpath
import tomllib

from projections import request, result

LAYERS = {
    "auris-core": 0,
    "auris-store": 1,
    "auris-sources": 1,
    "auris-player": 1,
    "auris-plugins": 1,
    "auris-updater": 1,
    "auris-library": 2,
    "auris-web": 3,
    "auris": 4,
}
SECTIONS = {
    "dependencies": "depends-on",
    "dev-dependencies": "dev-depends-on",
    "build-dependencies": "build-depends-on",
}


def load(path):
    with open(os.path.join(request.root, *path.split("/")), "rb") as handle:
        return tomllib.load(handle)


def version_of(spec):
    if isinstance(spec, str):
        return spec
    if isinstance(spec, dict):
        return spec.get("version")
    return None


if not request.subject_exists("Cargo.toml"):
    result(entities={})
    raise SystemExit(0)

root_manifest = load("Cargo.toml")
workspace_deps = root_manifest.get("workspace", {}).get("dependencies", {})

manifests = sorted(
    p for p in request.files() if posixpath.basename(p) == "Cargo.toml" and p.startswith("crates/")
    and p.count("/") == 2
)

entities = {}
relationships = {}
internal = {}

for path in manifests:
    manifest = load(path)
    name = manifest.get("package", {}).get("name")
    if name:
        internal[name] = path

for name, path in internal.items():
    entities[f"crate:{name}"] = {
        "kind": "crate",
        "label": name,
        "data": {"internal": True, "layer": LAYERS.get(name), "manifest": path},
        "evidence": [{"kind": "file", "source": path}],
    }


def dependency_tables(manifest):
    for section, kind in SECTIONS.items():
        yield kind, None, manifest.get(section, {})
    for target, table in manifest.get("target", {}).items():
        for section, kind in SECTIONS.items():
            yield kind, target, table.get(section, {})


for name, path in internal.items():
    manifest = load(path)
    for kind, target, table in dependency_tables(manifest):
        for dep_key, spec in table.items():
            dep = spec.get("package", dep_key) if isinstance(spec, dict) else dep_key
            inherited = isinstance(spec, dict) and spec.get("workspace") is True
            version = version_of(workspace_deps.get(dep_key)) if inherited else version_of(spec)
            optional = isinstance(spec, dict) and bool(spec.get("optional"))
            if dep in internal:
                target_id = f"crate:{dep}"
            else:
                target_id = f"external:{dep}"
                ext = entities.setdefault(
                    target_id,
                    {"kind": "external-crate", "label": dep, "data": {"internal": False, "versions": []}},
                )
                if version and version not in ext["data"]["versions"]:
                    ext["data"]["versions"].append(version)
                    ext["data"]["versions"].sort()
            data = {"optional": optional, "workspace": inherited}
            if target:
                data["target"] = target
            if version:
                data["version"] = version
            if dep in internal and kind != "dev-depends-on":
                ok = LAYERS.get(dep, 99) < LAYERS.get(name, -1)
                data["layering"] = "ok" if ok else "violation"
            rel_id = f"{kind}:{name}->{dep}" + (f"@{target}" if target else "")
            relationships[rel_id] = {
                "id": rel_id,
                "kind": kind,
                "from": f"crate:{name}",
                "to": target_id,
                "data": data,
            }

result(entities=entities, relationships=list(relationships.values()))
