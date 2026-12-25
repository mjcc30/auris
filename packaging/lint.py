#!/usr/bin/env python3
"""Lint des artefacts de packaging (exécuté en CI, job `packaging-lint`).

Vérifie, sans les construire :
  - install.sh / uninstall.sh / build-image.sh : syntaxe bash (bash -n)
  - packaging/brew/auris.rb            : classe, url, sha256 64 hex, version
  - packaging/winget/*.yaml            : YAML valide, PackageIdentifier,
                                         PackageVersion, InstallerUrl, InstallerSha256
  - packaging/rpm/auris.spec           : tags Name/Version/Release/%files/%post
  - .github/workflows/release.yml     : jobs deb + rpm présents, le job build
                                         publie des checksums à nom unique
  - Dockerfile / docker-compose.yml / docker.yml / casaos / yunohost : YAML valide,
    Dockerfile multi-stage, manifest.toml schéma v2, scripts Yunohost en bash -n
  - docs/install.md mentionne chaque méthode (script, .deb, .rpm, brew, winget,
    image, docker, casaos, yunohost)
  - README and install pages: every `releases/download/nightly/auris-…` link
    names a file nightly.yml publishes

Usage : python3 packaging/lint.py   (exit 1 si au moins une erreur)
"""
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
errors: list[str] = []


def err(msg: str) -> None:
    errors.append(msg)
    print(f"ERREUR: {msg}")


def ok(msg: str) -> None:
    print(f"ok: {msg}")


def check_bash(path: Path) -> None:
    # Normalise CRLF -> LF dans un temporaire (checkout Windows = CRLF,
    # runners Linux = LF ; bash -n exige LF).
    import tempfile

    src = path.read_bytes().replace(b"\r\n", b"\n")
    tmp_name = f".lint-{path.name}"
    tmp = ROOT / tmp_name
    tmp.write_bytes(src)
    try:
        r = subprocess.run(
            ["bash", "-n", tmp_name], capture_output=True, text=True, cwd=ROOT
        )
    finally:
        tmp.unlink(missing_ok=True)
    if r.returncode != 0:
        err(f"{path.relative_to(ROOT)}: bash -n a échoué: {r.stderr.strip()}")
    else:
        ok(f"{path.relative_to(ROOT)}: syntaxe bash OK")


def check_brew() -> None:
    p = ROOT / "packaging/brew/auris.rb"
    src = p.read_text(encoding="utf-8")
    if not re.search(r"^class Auris < Formula", src, re.M):
        err("auris.rb: classe `Auris < Formula` manquante")
    if not re.search(r'^\s*url "https://github\.com/mjcc30/auris/releases/download/v[^"]+/auris-aarch64-apple-darwin\.tar\.gz"', src, re.M):
        err("auris.rb: url de l'asset darwin manquante ou invalide")
    m = re.search(r'^\s*sha256 "([0-9a-f]{64})"', src, re.M)
    if not m:
        err("auris.rb: sha256 (64 hex) manquant")
    if not re.search(r'^\s*version "[0-9]+\.[0-9]+\.[0-9]+"', src, re.M):
        err("auris.rb: version semver manquante")
    if m and re.search(r'^\s*version "([^"]+)"', src, re.M):
        v = re.search(r'^\s*version "([^"]+)"', src, re.M).group(1)
        url = re.search(r'^\s*url "[^"]*/(v[^/"]+)/', src, re.M)
        if url and url.group(1) != "v" + v:
            err(f"auris.rb: version {v} != tag de l'url {url.group(1)}")
    if "depends_on" not in src:
        err("auris.rb: depends_on manquant")
    ok("auris.rb: formule cohérente") if not errors else None


def check_winget() -> None:
    import yaml

    p = ROOT / "packaging/winget/mjcc30.Auris.yaml"
    data = yaml.safe_load(p.read_text(encoding="utf-8"))
    if data.get("PackageIdentifier") != "mjcc30.Auris":
        err(f"winget: PackageIdentifier invalide: {data.get('PackageIdentifier')}")
    if not re.fullmatch(r"\d+\.\d+\.\d+", str(data.get("PackageVersion", ""))):
        err(f"winget: PackageVersion invalide: {data.get('PackageVersion')}")
    installers = data.get("Installers") or []
    if not installers:
        err("winget: aucun installateur")
    for inst in installers:
        url = inst.get("InstallerUrl", "")
        if "github.com/mjcc30/auris/releases/download/" not in url:
            err(f"winget: InstallerUrl invalide: {url}")
        tag = re.search(r"/download/(v[^/]+)/", url)
        if tag and tag.group(1) != "v" + str(data.get("PackageVersion")):
            err(f"winget: PackageVersion {data.get('PackageVersion')} != tag url {tag.group(1)}")
        if not re.fullmatch(r"[0-9a-f]{64}", str(inst.get("InstallerSha256", ""))):
            err("winget: InstallerSha256 (64 hex) manquant")
    ok("winget: manifeste cohérent") if not errors else None


def check_rpm_spec() -> None:
    p = ROOT / "packaging/rpm/auris.spec"
    src = p.read_text(encoding="utf-8")
    for tag in ("Name:", "Version:", "Release:", "License:", "Source0:", "%files", "%post", "%prep", "%install"):
        if tag not in src:
            err(f"auris.spec: tag/section manquant: {tag}")
    if not re.search(r"^Version:\s+\d+\.\d+\.\d+", src, re.M):
        err("auris.spec: Version semver invalide")
    if "/usr/local/bin/auris" not in src:
        err("auris.spec: %files ne contient pas /usr/local/bin/auris")
    ok("auris.spec: cohérent") if not errors else None


def check_workflows() -> None:
    import yaml

    rel = yaml.safe_load((ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8"))
    jobs = rel.get("jobs", {})
    for j in ("build", "deb", "rpm", "installer-win", "flatpak", "release"):
        if j not in jobs:
            err(f"release.yml: job manquant: {j}")
    needs = jobs.get("release", {}).get("needs", [])
    if isinstance(needs, str):
        needs = [needs]
    for j in ("deb", "rpm", "installer-win", "flatpak"):
        if j in jobs and j not in needs:
            err(f"release.yml: le job release ne dépend pas de {j}")
    ci = yaml.safe_load((ROOT / ".github/workflows/ci.yml").read_text(encoding="utf-8"))
    if "nix" not in ci.get("jobs", {}):
        err("ci.yml: job nix manquant")
    # bug checksums : noms de fichiers uniques par target
    build_steps = jobs.get("build", {}).get("steps", [])
    uploads = [
        s.get("with", {}).get("path", "")
        for s in build_steps
        if s.get("uses", "").startswith("actions/upload-artifact")
    ]
    if any(p == "checksums.txt" for p in uploads):
        err("release.yml: un artefact checksums.txt sans suffixe de target (écrasement au merge)")
    img = ROOT / ".github/workflows/image.yml"
    if not img.exists():
        err("image.yml: workflow image disque manquant")
    else:
        d = yaml.safe_load(img.read_text(encoding="utf-8"))
        if "build-image.sh" not in str(d.get("jobs", {})):
            err("image.yml: n'appelle pas packaging/image/build-image.sh")
    ok("workflows: cohérents") if not errors else None


def check_windows_iss() -> None:
    p = ROOT / "packaging/windows/auris.iss"
    if not p.exists():
        err("packaging/windows/auris.iss manquant")
        return
    src = p.read_text(encoding="utf-8")
    for token in ("AppId=", "OutputBaseFilename=auris-setup-x64", "MyAppVersion", "auris.exe", "[Uninstall]") if "[Uninstall]" in src else ("AppId=", "OutputBaseFilename=auris-setup-x64", "MyAppVersion", "auris.exe"):
        if token not in src:
            err(f"auris.iss: manquant: {token}")
    if not re.search(r'^#define MyAppVersion "\d+\.\d+\.\d+"', src, re.M):
        err("auris.iss: MyAppVersion semver invalide")
    ok("auris.iss: cohérent") if not errors else None


def check_flatpak() -> None:
    import yaml

    d = ROOT / "packaging/flatpak"
    p = d / "audio.auris.Auris.yml"
    if not p.exists():
        err("flatpak: audio.auris.Auris.yml manquant")
        return
    data = yaml.safe_load(p.read_text(encoding="utf-8"))
    if data.get("app-id") != "audio.auris.Auris":
        err(f"flatpak: app-id invalide: {data.get('app-id')}")
    if data.get("command") != "auris":
        err("flatpak: command != auris")
    srcs = (data.get("modules") or [{}])[0].get("sources", [])
    arch = [s for s in srcs if s.get("type") == "archive"]
    if not arch or not re.fullmatch(r"[0-9a-f]{64}", str(arch[0].get("sha256", ""))):
        err("flatpak: source archive sans sha256 64 hex")
    if arch and "/releases/download/v" not in arch[0].get("url", ""):
        err("flatpak: url de la source archive invalide")
    for f in ("audio.auris.Auris.metainfo.xml", "audio.auris.Auris.desktop", "auris.svg"):
        if not (d / f).exists():
            err(f"flatpak: fichier manquant: {f}")
    ok("flatpak: manifeste cohérent") if not errors else None


def check_nix() -> None:
    p = ROOT / "packaging/nix/flake.nix"
    if not p.exists():
        err("packaging/nix/flake.nix manquant")
        return
    src = p.read_text(encoding="utf-8")
    if not re.search(r'^\s+version = "\d+\.\d+\.\d+";', src, re.M):
        err("flake.nix: version semver manquante")
    if len(re.findall(r'sha256 = "[0-9a-f]{64}"', src)) < 3:
        err("flake.nix: moins de 3 sha256 d'assets (x86_64-linux, aarch64-linux, aarch64-darwin)")
    # Canal release (v${version}) ou, avant la v1.0.0, canal nightly via `tag = "nightly"`.
    nightly = re.search(r'^\s+tag = "nightly";', src, re.M) and "releases/download/${tag}" in src
    if "releases/download/v${version}" not in src and not nightly:
        err("flake.nix: fetchurl ne pointe ni sur v${version} ni sur ${tag} (tag = \"nightly\")")
    ok("flake.nix: cohérent") if not errors else None


def check_docker() -> None:
    """Docker / CasaOS / Yunohost (#109) : YAML valide, Dockerfile multi-stage,
    scripts Yunohost en bash -n (fait dans main), manifest v2 parsable."""
    import yaml

    for f in ("docker-compose.yml", "packaging/casaos/docker-compose.yml", "packaging/umbrel/docker-compose.yml", "packaging/umbrel/umbrel-app.yml", ".github/workflows/docker.yml"):
        p = ROOT / f
        if not p.exists():
            err(f"{f} manquant")
            continue
        try:
            yaml.safe_load(p.read_text(encoding="utf-8"))
            ok(f"{f}: YAML valide")
        except yaml.YAMLError as e:
            err(f"{f}: YAML invalide: {e}")

    df = ROOT / "Dockerfile"
    if not df.exists():
        err("Dockerfile manquant")
    else:
        src = df.read_text(encoding="utf-8")
        missing = [t for t in ("FROM rust:", "FROM debian:", "cargo build --release", "ENTRYPOINT") if t not in src]
        if missing:
            err(f"Dockerfile: manquant: {', '.join(missing)}")
        else:
            ok("Dockerfile: multi-stage cohérent")

    u = ROOT / "packaging/umbrel/umbrel-app.yml"
    if not u.exists():
        err("packaging/umbrel/umbrel-app.yml manquant")
    else:
        try:
            um = yaml.safe_load(u.read_text(encoding="utf-8"))
            if um.get("manifestVersion") != 1:
                err("umbrel-app.yml: manifestVersion != 1")
            if um.get("id") != "auris":
                err("umbrel-app.yml: id != auris")
            if not re.fullmatch(r"[0-9]+[.][0-9]+[.][0-9]+", str(um.get("version", ""))):
                err("umbrel-app.yml: version semver invalide")
            compose = (ROOT / "packaging/umbrel/docker-compose.yml").read_text(encoding="utf-8")
            mimg = re.search(r"image:[ ]*ghcr[.]io/mjcc30/auris:([0-9.]+)", compose)
            if not mimg:
                err("umbrel/docker-compose.yml: image ghcr.io/mjcc30/auris:<tag> manquante")
            elif mimg.group(1) != str(um.get("version")):
                err(f"umbrel: version manifest {um.get('version')} != tag image {mimg.group(1)}")
            if not (ROOT / "packaging/umbrel/icon.svg").exists():
                err("packaging/umbrel/icon.svg manquant")
            ok("umbrel: manifeste cohérent") if not errors else None
        except yaml.YAMLError as e:
            err(f"umbrel-app.yml: YAML invalide: {e}")

    m = ROOT / "packaging/yunohost/manifest.toml"
    if not m.exists():
        err("packaging/yunohost/manifest.toml manquant")
    else:
        try:
            import tomllib

            data = tomllib.loads(m.read_text(encoding="utf-8"))
            if data.get("packaging_format") != 2:
                err("manifest.toml: packaging_format != 2")
            if data.get("id") != "auris":
                err("manifest.toml: id != auris")
            if "main" not in data.get("resources", {}).get("sources", {}):
                err("manifest.toml: [resources.sources.main] manquant")
            ok("manifest.toml: schéma v2 cohérent")
        except ImportError:
            ok("manifest.toml: tomllib indisponible (python < 3.11), non parsé")


def check_docs() -> None:
    p = ROOT / "docs/en/install.md"  # docs restructured in #253: EN primary at docs/en/
    if not p.exists():
        err("docs/en/install.md manquant")
        return
    src = p.read_text(encoding="utf-8").lower()
    for token in ("install.sh", ".deb", ".rpm", "brew", "winget", "img", ".exe", "flatpak", "nix", "docker", "casaos", "yunohost", "umbrel"):
        if token not in src:
            err(f"docs/en/install.md: undocumented install method: {token}")
    if not errors:
        ok("docs/en/install.md: all install methods documented")


def unpublished_nightly_links(nightly_yml: str, page: str) -> list[str]:
    """`auris-…` files `page` links under the nightly that nightly.yml does not publish (#1088)."""
    import yaml

    build = yaml.safe_load(nightly_yml)["jobs"]["build"]
    paths = [
        line
        for step in build["steps"]
        if step.get("uses", "").startswith("actions/upload-artifact")
        for line in step["with"]["path"].splitlines()
    ]
    targets = [m["target"] for m in build["strategy"]["matrix"]["include"]]
    published = {p.replace("${{ matrix.target }}", t) for p in paths for t in targets}
    # The publishing job signs the archives.
    published |= {f"{p}.minisig" for p in published if p.endswith(".tar.gz")}
    linked = re.findall(r"releases/download/nightly/(auris-[\w.-]*\w)", page)
    return [name for name in linked if name not in published]


def check_nightly_links() -> None:
    workflow = (ROOT / ".github/workflows/nightly.yml").read_text(encoding="utf-8")
    missing = [
        (page, name)
        for page in ("README.md", "docs/fr/README.md", "docs/en/install.md", "docs/fr/install.md")
        for name in unpublished_nightly_links(workflow, (ROOT / page).read_text(encoding="utf-8"))
    ]
    for page, name in missing:
        err(f"{page}: links {name} under the nightly release, nightly.yml does not publish it")
    if not missing:
        ok("nightly download links: all published by nightly.yml")


def main() -> int:
    bash_files = ["install.sh", "uninstall.sh", "packaging/image/build-image.sh"]
    ynh_scripts = ROOT / "packaging/yunohost/scripts"
    if ynh_scripts.is_dir():
        bash_files += [str(p.relative_to(ROOT)) for p in sorted(ynh_scripts.iterdir()) if p.is_file()]
    for f in bash_files:
        p = ROOT / f
        if p.exists():
            check_bash(p)
        else:
            err(f"{f} manquant")
    check_brew()
    check_winget()
    check_rpm_spec()
    check_windows_iss()
    check_flatpak()
    check_nix()
    check_workflows()
    check_docker()
    check_docs()
    check_nightly_links()
    if errors:
        print(f"\n{len(errors)} erreur(s)")
        return 1
    print("\npackaging-lint: OK")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
