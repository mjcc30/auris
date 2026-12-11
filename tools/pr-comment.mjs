#!/usr/bin/env node
// Poste ou met à jour UN commentaire de PR à partir d'un marqueur HTML :
// idempotent (pas de spam) — #478. Node 22 (fetch global), zéro dépendance.
//
// Usage :
//   GH_TOKEN=... node tools/pr-comment.mjs --repo owner/repo --pr 477 \
//     --marker '<!-- auris-visual-diff -->' --body-file /tmp/comment.md
//
// Si un commentaire du bot contient déjà le marqueur -> PATCH (mise à jour),
// sinon POST un nouveau commentaire. Exit 0 dans les deux cas.

import { readFile } from "node:fs/promises";

function argValue(args, flag, fallback = null) {
  const i = args.indexOf(flag);
  return i >= 0 ? args[i + 1] : fallback;
}

async function main() {
  const args = process.argv.slice(2);
  const repo = argValue(args, "--repo");
  const pr = argValue(args, "--pr");
  const marker = argValue(args, "--marker");
  const bodyFile = argValue(args, "--body-file");
  const token = process.env.GH_TOKEN || process.env.GITHUB_TOKEN;
  if (!repo || !pr || !marker || !bodyFile || !token) {
    console.error("usage: --repo owner/repo --pr N --marker M --body-file F (GH_TOKEN requis)");
    process.exit(2);
  }
  const body = (await readFile(bodyFile, "utf8")).trimEnd();
  if (!body.includes(marker)) {
    console.error(`le body ne contient pas le marqueur ${marker}`);
    process.exit(2);
  }
  const base = `https://api.github.com/repos/${repo}`;
  const headers = {
    Authorization: `Bearer ${token}`,
    Accept: "application/vnd.github+json",
    "X-GitHub-Api-Version": "2022-11-28",
  };
  const commentsUrl = `${base}/issues/${pr}/comments?per_page=100`;
  const res = await fetch(commentsUrl, { headers });
  if (!res.ok) throw new Error(`GET comments -> ${res.status}`);
  const comments = await res.json();
  const existing = comments.find(
    (c) => typeof c.body === "string" && c.body.includes(marker),
  );
  if (existing) {
    const upd = await fetch(`${base}/issues/comments/${existing.id}`, {
      method: "PATCH",
      headers: { ...headers, "Content-Type": "application/json" },
      body: JSON.stringify({ body }),
    });
    if (!upd.ok) throw new Error(`PATCH comment ${existing.id} -> ${upd.status}`);
    console.log(`commentaire ${existing.id} mis à jour (PR #${pr})`);
  } else {
    const created = await fetch(`${base}/issues/${pr}/comments`, {
      method: "POST",
      headers: { ...headers, "Content-Type": "application/json" },
      body: JSON.stringify({ body }),
    });
    if (!created.ok) throw new Error(`POST comment -> ${created.status}`);
    const data = await created.json();
    console.log(`commentaire ${data.id} créé (PR #${pr})`);
  }
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
