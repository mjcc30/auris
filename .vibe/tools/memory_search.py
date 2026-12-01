#!/usr/bin/env python3
"""Recherche dans la mémoire du projet Auris (index TF-IDF sur docs + issues + PRs + commits).

Usage :
  python3 .vibe/tools/memory_search.py "barre de scroll theme"
  python3 .vibe/tools/memory_search.py "licence contournement" --kind issue
  python3 .vibe/tools/memory_search.py "perte de session handoff" --json
"""
import json
import math
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
INDEX = os.path.join(HERE, "..", "memory", "index.json")

# synonymes FR -> EN / variantes usuelles du projet
SYNONYMS = {
    "scrollbar": ["barre", "scroll", "defilement"],
    "barre de scroll": ["scrollbar", "scroll"],
    "licence": ["license", "licensing", "agpl"],
    "contournement": ["bypass", "gate", "serveur", "signé"],
    "mémoire": ["memory", "handoff", "contexte", "session"],
    "perte de session": ["handoff", "reprise", "compaction"],
    "handoff": ["reprise", "session", "contexte"],
    "update": ["mise à jour", "self-update", "mise a jour"],
    "yt-dlp": ["ytdlp", "youtube", "téléchargement"],
    "nightly": ["prerelease", "canal", "insider", "beta"],
    "abonnement": ["subscription", "catalyst", "payant", "stripe"],
    "bug": ["issue", "problème", "regression"],
    "décision": ["adr", "choix", "architecture", "decision"],
    "modale": ["modal", "dialog"],
    "a11y": ["accessibilité", "wcag", "aria"],
    "accessibilité": ["a11y", "wcag"],
}

STOP = set("""le la les un une des du de et ou à au aux en dans sur sous par pour avec sans
est sont été être avoir faire fait faut que qui que quoi dont où quand comment pourquoi
the a an and or to of in on for with without is are was be been it its this that these
those as at by from not no si ni mais donc car que il elle ils elles on nous vous je tu
ce se son sa ses leur leurs notre votre nos vos mon ma mes ton ta tes plus moins très
tout tous toute toutes chaque autres autre meme même aussi alors encore déjà jamais
""".split())
TOKEN_RE = re.compile(r"[a-zàâäéèêëîïôöùûüç0-9]+")


def tokenize(text):
    return [t for t in TOKEN_RE.findall(text.lower()) if len(t) >= 3 and t not in STOP]


def expand(query):
    terms = tokenize(query)
    low = query.lower()
    for k, vs in SYNONYMS.items():
        if k in low:
            terms += vs
    return terms


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    as_json = "--json" in sys.argv
    kind = None
    if "--kind" in sys.argv:
        kind = sys.argv[sys.argv.index("--kind") + 1]
    if not args:
        print(__doc__)
        return 1
    query = " ".join(args)
    ix = json.load(open(INDEX, encoding="utf-8"))
    df, n = ix["df"], ix["doc_count"]

    def idf(t):
        return math.log((1 + n) / (1 + df.get(t, 0))) + 1

    qtf = {}
    for t in expand(query):
        qtf[t] = qtf.get(t, 0) + 1
    qvec = {t: c * idf(t) for t, c in qtf.items()}
    qnorm = math.sqrt(sum(w * w for w in qvec.values())) or 1.0

    results = []
    for d in ix["docs"]:
        if kind and d["kind"] != kind:
            continue
        score = 0.0
        for t, qw in qvec.items():
            tf = d["tf"].get(t)
            if tf:
                score += qw * (tf * idf(t))
        if score <= 0:
            continue
        dnorm = math.sqrt(sum((c * idf(t)) ** 2 for t, c in d["tf"].items())) or 1.0
        results.append((score / (qnorm * dnorm), d))
    results.sort(key=lambda x: -x[0])
    results = results[:10]

    if as_json:
        print(json.dumps([{"score": round(s, 4), **{k: d[k] for k in ("id", "kind", "title", "source", "state") if k in d}} for s, d in results], ensure_ascii=False, indent=2))
        return 0

    print(f"🔎 {len(results)} résultat(s) pour « {query} » (index du {ix['built_at']}, {n} docs)\n")
    for s, d in results:
        snippet = d["text"].replace("\n", " ")[:160]
        extra = f" [{d['state']}]" if d.get("state") else ""
        print(f"{s:.3f}  {d['kind']:>6}  {d['id']}{extra}  {d['title'][:80]}")
        print(f"         {d['source']}")
        print(f"         {snippet}…\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
