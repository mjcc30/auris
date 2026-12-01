#!/usr/bin/env python3
"""Reconstruit l'index mémoire du projet Auris : .vibe/memory/index.json + graph.json.

Sources indexées (mémoire « as code », versionnée dans le dépôt) :
  - fichiers markdown du dépôt (découpés par section/titre),
  - issues + PRs GitHub (titre, corps, état, labels) via PAT,
  - 200 derniers commits (sujet + fichiers touchés).

Usage :
  python3 .vibe/tools/memory_index.py           # rebuild complet
  python3 .vibe/tools/memory_index.py --check   # vérifie que l'index commité est frais (CI)

Le PAT GitHub est lu depuis GITHUB_TOKEN, ou /tmp/tok.txt en local.
"""
import json
import math
import os
import re
import subprocess
import sys
import urllib.request
from datetime import datetime, timezone

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
MEM = os.path.join(ROOT, ".vibe", "memory")
INDEX = os.path.join(MEM, "index.json")
GRAPH = os.path.join(MEM, "graph.json")
REPO = "mjcc30/auris"

SKIP_DIRS = {".git", "node_modules", "target", "ui/dist", "playwright-report",
             "test-results", "blob-report", "memory", "__pycache__", ".cargo", "fuzz"}
MAX_BODY = 4000
MAX_COMMITS = 200

STOP = set("""le la les un une des du de et ou à au aux en dans sur sous par pour avec sans
est sont été être avoir faire fait faut que qui que quoi dont où quand comment pourquoi
the a an and or to of in on for with without is are was be been it its this that these
those as at by from not no yes si ni mais donc car que il elle ils elles on nous vous
je tu au aux d y a ça ce se son sa ses leur leurs notre votre nos vos mon ma mes ton ta tes
plus moins très tout tous toute toutes chaque autres autre meme même aussi alors donc
ici là alors ainsi encore déjà jamais toujours souvent parfois
""".split())

TOKEN_RE = re.compile(r"[a-zàâäéèêëîïôöùûüç0-9]+")


def tokenize(text):
    return [t for t in TOKEN_RE.findall(text.lower()) if len(t) >= 3 and t not in STOP]


def pat():
    if os.environ.get("GITHUB_TOKEN"):
        return os.environ["GITHUB_TOKEN"].strip()
    for p in ("/tmp/tok.txt", os.path.join(ROOT, "token.txt")):
        if os.path.exists(p):
            return open(p, encoding="utf-8").read().strip()
    return None


def gh(path, token):
    out = []
    for page in range(1, 4):
        url = f"https://api.github.com/repos/{REPO}/{path}?state=all&per_page=100&page={page}"
        r = urllib.request.Request(url, headers={
            "Authorization": f"Bearer {token}",
            "Accept": "application/vnd.github+json"})
        try:
            data = json.load(urllib.request.urlopen(r, timeout=30))
        except Exception:
            break
        out.extend(data)
        if len(data) < 100:
            break
    return out


def md_chunks():
    docs = []
    for dirpath, dirnames, filenames in os.walk(ROOT):
        dirnames[:] = [d for d in dirnames if d not in SKIP_DIRS and not d.startswith(".")]
        for fn in filenames:
            if not fn.lower().endswith((".md", ".mdx")):
                continue
            path = os.path.join(dirpath, fn)
            rel = os.path.relpath(path, ROOT).replace(os.sep, "/")
            try:
                text = open(path, encoding="utf-8", errors="replace").read()
            except OSError:
                continue
            # découpe par titres markdown
            parts = re.split(r"(?m)^(#{1,4}\s.*)$", text)
            chunks, cur = [], ""
            for p in parts:
                if p.startswith("#"):
                    if cur.strip():
                        chunks.append(cur.strip())
                    cur = p + "\n"
                else:
                    cur += p
            if cur.strip():
                chunks.append(cur.strip())
            if not chunks:
                chunks = [text]
            for i, c in enumerate(chunks):
                body = c[:MAX_BODY]
                first = c.splitlines()[0].lstrip("# ").strip() if c.splitlines() else rel
                docs.append({
                    "id": f"md:{rel}#{i}", "kind": "doc", "title": first or rel,
                    "source": rel, "text": body,
                    "tf": tf(body),
                })
    return docs


def tf(text):
    d = {}
    for t in tokenize(text):
        d[t] = d.get(t, 0) + 1
    return d


def gh_docs(token):
    docs = []
    if not token:
        return docs, []
    items = gh("issues", token)  # inclut les PRs
    for it in items:
        is_pr = "pull_request" in it
        body = (it.get("body") or "")[:MAX_BODY]
        title = it.get("title") or ""
        labels = ",".join(l["name"] for l in it.get("labels", []))
        state = it.get("state") + ("/merged" if is_pr and it.get("pull_request", {}).get("merged_at") else "")
        text = f"{title}\n{labels}\n{state}\n{body}"
        docs.append({
            "id": f"{'pr' if is_pr else 'issue'}:{it['number']}",
            "kind": "pr" if is_pr else "issue",
            "title": title, "source": it.get("html_url", ""),
            "state": state, "labels": labels, "text": text, "tf": tf(text),
        })
    return docs, items


def git_docs_and_files():
    docs, commit_files = [], {}
    log = subprocess.run(
        ["git", "log", f"-{MAX_COMMITS}", "--format=@@%H%x00%s"],
        cwd=ROOT, capture_output=True, text=True).stdout
    for block in log.split("@@"):
        block = block.strip()
        if not block:
            continue
        sha, _, subj = block.partition("\x00")
        docs.append({"id": f"commit:{sha[:10]}", "kind": "commit", "title": subj.strip(),
                     "source": sha.strip(), "text": subj[:500], "tf": tf(subj)})
    nf = subprocess.run(
        ["git", "log", f"-{MAX_COMMITS}", "--name-only", "--format=@@%H"],
        cwd=ROOT, capture_output=True, text=True).stdout
    cur = None
    for line in nf.splitlines():
        if line.startswith("@@"):
            cur = line[2:].strip()
            commit_files[cur] = []
        elif line.strip() and cur:
            commit_files[cur].append(line.strip())
    return docs, commit_files


def build():
    os.makedirs(MEM, exist_ok=True)
    docs = md_chunks()
    ghdocs, ghitems = gh_docs(pat())
    docs += ghdocs
    gitdocs, commit_files = git_docs_and_files()
    docs += gitdocs

    df = {}
    for d in docs:
        for t in d["tf"]:
            df[t] = df.get(t, 0) + 1
    index = {
        "built_at": datetime.now(timezone.utc).isoformat(timespec="seconds"),
        "repo": REPO,
        "doc_count": len(docs),
        "df": df,
        "docs": [{k: v for k, v in d.items()} for d in docs],
    }
    with open(INDEX, "w", encoding="utf-8") as f:
        json.dump(index, f, ensure_ascii=False, separators=(",", ":"))

    # ---- graphe de connaissances ----
    nodes, edges = {}, []
    def node(nid, kind, label):
        nodes.setdefault(nid, {"id": nid, "kind": kind, "label": label})
    def edge(a, b, typ):
        edges.append({"from": a, "to": b, "type": typ})
    for d in docs:
        node(d["id"], d["kind"], d["title"][:120])
        for m in re.findall(r"#(\d+)", d.get("text", "")):
            tgt = None
            for pre in ("issue:", "pr:"):
                if f"{pre}{m}" in nodes:
                    tgt = f"{pre}{m}"
            if tgt is None:
                tgt = f"issue:{m}"
            node(tgt, "issue", f"#{m}")
            edge(d["id"], tgt, "refs")
    for sha, files in commit_files.items():
        node(f"commit:{sha[:10]}", "commit", sha[:10])
        for fp in files:
            node(f"file:{fp}", "file", fp)
            edge(f"commit:{sha[:10]}", f"file:{fp}", "touches")
    # PR -> branche
    for it in ghitems:
        if "pull_request" in it:
            node(f"pr:{it['number']}", "pr", it.get("title", "")[:120])
    graph = {"built_at": index["built_at"], "nodes": list(nodes.values()), "edges": edges}
    with open(GRAPH, "w", encoding="utf-8") as f:
        json.dump(graph, f, ensure_ascii=False, separators=(",", ":"))
    print(f"index: {len(docs)} docs, {len(df)} termes, {len(edges)} arêtes -> {INDEX}")
    print(f"graph: {len(nodes)} nœuds -> {GRAPH}")


def check():
    if not os.path.exists(INDEX):
        print("FAIL: .vibe/memory/index.json absent — lancer memory_index.py")
        return 1
    old = json.load(open(INDEX, encoding="utf-8"))
    build()
    new = json.load(open(INDEX, encoding="utf-8"))
    ok = old.get("doc_count") == new.get("doc_count")
    # les 5 derniers numéros d'issues doivent être présents dans les deux index
    def max_issue(ix):
        return max((int(d["id"].split(":")[1]) for d in ix["docs"]
                    if d["kind"] in ("issue", "pr") and d["id"].split(":")[1].isdigit()), default=0)
    ok = ok and max_issue(old) == max_issue(new)
    print("memory --check:", "OK" if ok else "STALE (rebuild et committer .vibe/memory/)")
    return 0 if ok else 1


def ci():
    """Mode CI : rebuild et valide l'index (la mémoire est gitignorée, pas de --check)."""
    build()
    ix = json.load(open(INDEX, encoding="utf-8"))
    issues = [d for d in ix["docs"] if d["kind"] in ("issue", "pr")]
    ok = ix["doc_count"] > 100 and len(issues) > 10
    print("memory --ci:", "OK" if ok else "FAIL", f"({ix['doc_count']} docs, {len(issues)} issues/PRs)")
    return 0 if ok else 1


if __name__ == "__main__":
    if "--ci" in sys.argv:
        sys.exit(ci())
    sys.exit(check() if "--check" in sys.argv else (build() or 0))
