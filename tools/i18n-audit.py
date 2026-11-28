#!/usr/bin/env python3
"""Audit i18n de l'UI (#112) : chaque clé utilisée via t("...") / cl("...") dans
src/ doit exister dans chaque locale de ui/public/locales/*.json, et inversement
les clés orphelines sont signalées (warning).

Usage : python3 tools/i18n-audit.py   (exit 1 si des clés manquent)
"""

import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
UI = ROOT / "ui"
SRC = UI / "src"
LOCALES = UI / "public" / "locales"

# t("clé", ...) — littéraux uniquement (les clés dynamiques passent par cl())
T_RE = re.compile(r'\bt\(\s*"((?:[^"\\]|\\.)*)"')
# cl(n, "un", "plusieurs") -> t("{count} un") si n==1, t("{count} plusieurs") sinon
CL_RE = re.compile(r'\bcl\(\s*[^,]+,\s*"((?:[^"\\]|\\.)*)"\s*,\s*"((?:[^"\\]|\\.)*)"')


def used_keys() -> set[str]:
    keys: set[str] = set()
    for f in list(SRC.rglob("*.tsx")) + list(SRC.rglob("*.ts")):
        txt = f.read_text(encoding="utf-8")
        keys.update(T_RE.findall(txt))
        for a, b in CL_RE.findall(txt):
            keys.add("{count} " + a)
            keys.add("{count} " + b)
    return keys


def main() -> int:
    keys = used_keys()
    locales = sorted(LOCALES.glob("*.json"))
    if not locales:
        print("ERREUR: aucune locale dans ui/public/locales/")
        return 1
    print(f"{len(keys)} clés utilisées dans ui/src, {len(locales)} locale(s): "
          + ", ".join(p.name for p in locales))
    errors = 0
    for loc in locales:
        data = json.loads(loc.read_text(encoding="utf-8"))
        have = set(data.keys())
        missing = sorted(k for k in keys if k not in have)
        orphan = sorted(k for k in have if k not in keys)
        if missing:
            errors += len(missing)
            print(f"ERREUR {loc.name}: {len(missing)} clé(s) manquante(s):")
            for k in missing[:40]:
                print(f"  - {k[:100]}")
            if len(missing) > 40:
                print(f"  ... et {len(missing) - 40} autres")
        else:
            print(f"ok {loc.name}: toutes les clés présentes")
        if orphan:
            print(f"warning {loc.name}: {len(orphan)} clé(s) orphelines (non référencées en dur)")
    if errors:
        print(f"\n{errors} clé(s) manquante(s) au total")
        return 1
    print("\ni18n-audit: OK")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
