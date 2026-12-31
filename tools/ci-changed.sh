#!/usr/bin/env bash
# Detecte quels ensembles de fichiers ont change, pour ne lancer que les jobs CI
# utiles (#197, #485) : expose code / ui / docs / ci / tools / pkg / store dans $GITHUB_OUTPUT.
# `code` ne vaut true que pour du vrai code Rust ; tools/ et packaging/ ont leurs
# propres flags pour ne pas declencher le pipeline rust (fmt/clippy/test/fuzz...)
# sur une PR qui ne touche aucun .rs.
set -euo pipefail

if [ "${GITHUB_EVENT_NAME:-}" = "pull_request" ]; then
  RANGE="origin/${GITHUB_BASE_REF:-main}...HEAD"
else
  RANGE="${GITHUB_EVENT_BEFORE:-HEAD~1}...HEAD"
fi

FILES=$(git diff --name-only $RANGE 2>/dev/null || true)

code=false; ui=false; docs=false; ci=false; tools=false; pkg=false; store=false
while IFS= read -r f; do
  [ -z "$f" ] && continue
  case "$f" in
    crates/auris-web/src/*) code=true; tools=true ;;   # routes checked by tools/test_check_mock_routes.py
    crates/auris-store/*) code=true; store=true ;;   # also tested on macOS
    crates/*|Cargo.toml|Cargo.lock|rust-toolchain*|*.rs) code=true ;;
    tools/*|.githooks/*) tools=true ;;   # hooks are tested by tools/test_git_hooks.py
    Dockerfile|.dockerignore) tools=true ;;   # tested by tools/test_docker_workflow.py
    install.sh|uninstall.sh|.github/projections/*) tools=true ;;   # tested by tools/test_*.py
    packaging/auris-self-install*) pkg=true; tools=true ;;   # tested by tools/test_self_install.py
    packaging/nix/*) pkg=true; tools=true ;;   # tested by tools/test_nix_update.py
    packaging/*) pkg=true ;;
    ui/*) ui=true ;;
    .github/workflows/*|.gitlab-ci.yml) ci=true; tools=true ;;   # guarded by tools/test_*.py
    docs/*|mkdocs.yml|*.md) docs=true ;;
  esac
done <<< "$FILES"

echo "code=$code" >> "$GITHUB_OUTPUT"
echo "ui=$ui" >> "$GITHUB_OUTPUT"
echo "docs=$docs" >> "$GITHUB_OUTPUT"
echo "ci=$ci" >> "$GITHUB_OUTPUT"
echo "tools=$tools" >> "$GITHUB_OUTPUT"
echo "pkg=$pkg" >> "$GITHUB_OUTPUT"
echo "store=$store" >> "$GITHUB_OUTPUT"
echo "changed: code=$code ui=$ui docs=$docs ci=$ci tools=$tools pkg=$pkg store=$store"
