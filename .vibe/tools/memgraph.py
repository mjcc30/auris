#!/usr/bin/env python3
"""Requêtes sur le graphe de connaissances du projet (.vibe/memory/graph.json).

Usage :
  python3 .vibe/tools/memgraph.py --related 219        # tout ce qui référence le ticket #219
  python3 .vibe/tools/memgraph.py --file ui/src/App.tsx  # commits + tickets liés à un fichier
  python3 .vibe/tools/memgraph.py --node issue:208     # détail d'un nœud
"""
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
GRAPH = os.path.join(HERE, "..", "memory", "graph.json")


def main():
    g = json.load(open(GRAPH, encoding="utf-8"))
    nodes = {n["id"]: n for n in g["nodes"]}
    edges = g["edges"]
    args = sys.argv[1:]
    if not args:
        print(__doc__)
        return 1

    if args[0] == "--node" and len(args) > 1:
        n = nodes.get(args[1])
        print(json.dumps(n, ensure_ascii=False, indent=2) if n else f"nœud inconnu: {args[1]}")
        return 0 if n else 1

    if args[0] == "--related" and len(args) > 1:
        num = args[1].lstrip("#")
        targets = [f"issue:{num}", f"pr:{num}"]
        found = []
        for e in edges:
            if e["to"] in targets or e["from"] in targets:
                other = e["from"] if e["to"] in targets else e["to"]
                o = nodes.get(other, {})
                found.append(f"{e['type']:>8}  {other}  [{o.get('kind','?')}] {o.get('label','')[:90]}")
        print(f"Arêtes liées à #{num} :\n" + ("\n".join(sorted(set(found))) or "aucune"))
        return 0

    if args[0] == "--file" and len(args) > 1:
        fp = args[1]
        fid = f"file:{fp}"
        commits, refs = [], []
        for e in edges:
            if e["to"] == fid and e["type"] == "touches":
                c = nodes.get(e["from"], {})
                commits.append(f"{e['from']}  {c.get('label','')[:90]}")
            if e["from"] == fid:
                refs.append(e["to"])
        print(f"Commits touchant {fp} :\n" + ("\n".join(commits[:30]) or "aucun"))
        if refs:
            print(f"Référencé par : {', '.join(sorted(set(refs)))}")
        return 0

    print(__doc__)
    return 1


if __name__ == "__main__":
    sys.exit(main())
