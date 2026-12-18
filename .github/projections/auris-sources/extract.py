"""Extractor for the "auris-sources" projection.

The music-source registry of Auris, as a maintainer draws it:

    source (one SourceKind variant, auris-core model.rs)
        -- uses -->  shared auris-sources modules (cache, oauth, ziparch...)

Each source carries the settings a user fills in (the variant's fields), the
backend SourcesManager::build_backend builds for it, the optional
SourceBackend methods that backend overrides (search, write, local_path...),
the transport crates it imports (smb2, reqwest, cpal...) and the manager's
per-kind policies (`let cacheable = matches!(..)`). Parsed from source text:
no cargo, no compilation.
"""

import re

from projections import request, result

MODEL = "crates/auris-core/src/model.rs"
SRC = "crates/auris-sources/src/"
CARGO = "crates/auris-sources/Cargo.toml"
REQUIRED = {"source", "list", "open"}
# Everywhere in the crate: drawing them would only add noise.
COMMON_CRATES = {
    "auris_core", "tokio", "serde", "serde_json", "tracing", "thiserror",
    "async_trait", "uuid", "futures_util", "bytes",
}
LIB_NAMES = {"md-5": "md5"}


def read(rel):
    with open(f"{request.root}/{rel}", encoding="utf-8") as handle:
        return handle.read()


TOKEN = re.compile(
    r'//[^\n]*|/\*.*?\*/|r(#*)".*?"\1|b?"(?:\\.|[^"\\])*"|b?\'(?:\\.|[^\\\'])\'',
    re.S,
)


def strip_comments(text):
    """Source with comments, strings and char literals emptied (they hold stray braces)."""
    return TOKEN.sub(lambda m: "" if m.group(0).startswith("/") else '""', text)


def block(text, start):
    """Body of the brace block opening at or after `start`."""
    open_at = text.index("{", start)
    depth = 0
    for i in range(open_at, len(text)):
        if text[i] == "{":
            depth += 1
        elif text[i] == "}":
            depth -= 1
            if depth == 0:
                return text[open_at + 1:i]
    raise ValueError("unbalanced braces")


def top_level(body):
    """`body` with every nested brace block emptied."""
    out, depth = [], 0
    for ch in body:
        if ch == "}":
            depth -= 1
        if depth == 0:
            out.append(ch)
        if ch == "{":
            depth += 1
    return "".join(out)


def line_of(text, index):
    return text.count("\n", 0, index) + 1


def without_tests(text):
    while m := re.search(r"#\[cfg\(test\)\]\s*mod\s+tests\s*\{", text):
        open_at = m.end() - 1
        text = text[:m.start()] + text[open_at + len(block(text, open_at)) + 2:]
    return text


# A compared revision may still have the single-file layout.
MANAGER = next((p for p in (SRC + "manager/mod.rs", SRC + "manager.rs") if request.subject_exists(p)), None)

if not (request.subject_exists(MODEL) and MANAGER):
    result(entities={})
    raise SystemExit(0)

entities, relationships = {}, []

# 1. SourceKind variants and their config fields.
model = strip_comments(read(MODEL))
enum_at = model.index("pub enum SourceKind")
enum_body = block(model, enum_at)
for m in re.finditer(r"(?m)^\s*([A-Z]\w*)\s*(\{|,|\()", enum_body):
    name = m.group(1)
    fields = []
    if m.group(2) == "{":
        fields = sorted(re.findall(r"(?m)^\s*(?:pub\s+)?(\w+)\s*:", top_level(block(enum_body, m.start(2)))))
        fields = [f for f in fields if f != "serde"]
    if name in {e["data"].get("variant") for e in entities.values()}:
        continue
    entities[f"source:{name}"] = {
        "kind": "music-source",
        "label": name,
        "data": {"variant": name, "settings": fields},
        "evidence": [{"kind": "file", "source": MODEL}],
    }

# 2. Which backend SourcesManager builds for each variant.
manager = strip_comments(read(MANAGER))
factory = block(manager, manager.index("fn build_backend"))
builds = re.findall(r"SourceKind::(\w+)[^=]*=>\s*\{?\s*Ok\(Arc::new\(([\w:]+)::new", factory)
# Per-kind policies of the manager: `let cacheable = matches!(.., Some(SourceKind::A | ..))`.
for flag, kinds in re.findall(r"let\s+(\w+)\s*=\s*matches!\(((?:[^()]|\([^()]*\))*)\)", manager):
    for variant in re.findall(r"SourceKind::(\w+)", kinds):
        policies = entities.get(f"source:{variant}", {}).get("data", {}).setdefault("manager", [])
        if flag not in policies:
            policies.append(flag)
            policies.sort()

# 3. Backends: every `impl SourceBackend for X`, its overrides and its imports.
modules = {p[len(SRC):].split("/")[0].removesuffix(".rs") for p in request.files() if p.startswith(SRC)}
modules -= {"lib", "manager"}
cargo = read(CARGO).split("[dependencies]", 1)[1].split("\n[", 1)[0]
crates = {}
for dep in re.findall(r"(?m)^([\w-]+)", cargo):
    lib = LIB_NAMES.get(dep, dep.replace("-", "_"))
    if lib not in COMMON_CRATES:
        crates[lib] = dep

found = {}
files = sorted(p for p in request.files() if p.startswith(SRC) and p.endswith(".rs") and not p.endswith("tests.rs"))
for path in files:
    text = strip_comments(read(path))
    for m in re.finditer(r"impl\s+SourceBackend\s+for\s+(\w+)", text):
        backend = m.group(1)
        methods = set(re.findall(r"\bfn\s+(\w+)", top_level(block(text, m.end()))))
        module = path[len(SRC):].split("/")[0].removesuffix(".rs")
        module_text = without_tests("\n".join(
            strip_comments(read(p)) for p in files
            if p[len(SRC):].split("/")[0].removesuffix(".rs") == module))
        uses = sorted({u for u in re.findall(r"\b(?:crate|super)::(\w+)", module_text) if u in modules and u != module})
        transport = sorted({crates[c] for c in re.findall(r"\b(\w+)::", module_text) if c in crates})
        found[backend] = {
            "data": {
                "backend": backend,
                "capabilities": sorted(methods - REQUIRED),
                "transport": transport,
            },
            "uses": uses,
            "evidence": {"kind": "file", "source": path, "location": {"line": line_of(text, m.start())}},
        }

for variant, ctor in builds:
    source, backend = entities.get(f"source:{variant}"), found.get(ctor.split("::")[-1])
    if not (source and backend):
        continue
    source["data"].update(backend["data"])
    source["evidence"].append(backend["evidence"])
    for used in backend["uses"]:
        entities.setdefault(f"module:{used}", {
            "kind": "shared-module",
            "label": f"auris_sources::{used}",
            "data": {"module": used},
        })
        relationships.append({
            "id": f"uses:{variant}->{used}", "kind": "uses",
            "from": f"source:{variant}", "to": f"module:{used}",
        })

result(entities=entities, relationships=relationships)
