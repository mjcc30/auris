#!/usr/bin/env bash
# Détecte quels ensembles de fichiers ont changé, pour ne lancer que les jobs CI
# utiles (#197) : expose code / ui / docs / ci dans $GITHUB_OUTPUT.
set -euo pipefail

if [ "${GITHUB_EVENT_NAME:-}" = "pull_request" ]; then
  RANGE="origin/${GITHUB_BASE_REF:-main}...HEAD"
else
  RANGE="${GITHUB_EVENT_BEFORE:-HEAD~1}...HEAD"
fi

FILES=$(git diff --name-only $RANGE 2>/dev/null || true)

code=false; ui=false; docs=false; ci=false
while IFS= read -r f; do
  [ -z "$f" ] && continue
  case "$f" in
    crates/*|Cargo.toml|Cargo.lock|rust-toolchain*|packaging/*|tools/*|*.rs) code=true ;;
    ui/*) ui=true ;;
    .github/workflows/*|.gitlab-ci.yml) ci=true ;;
    docs/*|mkdocs.yml|*.md) docs=true ;;
  esac
done <<< "$FILES"

echo "code=$code" >> "$GITHUB_OUTPUT"
echo "ui=$ui" >> "$GITHUB_OUTPUT"
echo "docs=$docs" >> "$GITHUB_OUTPUT"
echo "ci=$ci" >> "$GITHUB_OUTPUT"
echo "changed: code=$code ui=$ui docs=$docs ci=$ci"
