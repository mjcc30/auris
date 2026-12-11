#!/usr/bin/env node
// Assemble le site GitHub Pages pour les previews de PR (#480) :
// le site déployé = doc mkdocs (site/) + une preview par PR sous /pr/<n>/
// + une page d'index /pr/. Le déploiement Pages (build_type: workflow) remplace
// tout le site à chaque déploiement : on reassemble donc à chaque fois à
// partir des artefacts `pr-preview-<n>` des PR ouvertes (+ `main`), téléchargés
// via l'API (tous runs confondus) pour que les previews persistent entre les
// déploiements déclenchés par main.
//
// Usage :
//   node tools/pages-assemble.mjs --site site --previews /tmp/previews --repo owner/repo
//   node tools/pages-assemble.mjs --delete-artifact <n> --repo owner/repo   # cleanup fermeture PR
//
// Zéro dépendance npm (Node 22, fetch global + `unzip` présent sur les runners
// ubuntu). Les fonctions pures sont exportées et testées par
// ui/tests/pages-assemble.test.mjs.

import { cp, mkdir, readdir, writeFile, rm } from "node:fs/promises";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { execFile } from "node:child_process";
import { promisify } from "node:util";

const run = promisify(execFile);

// --- fonctions pures (testées) ---

export function artifactName(n) {
  return `pr-preview-${String(n)}`;
}

export function prPath(n) {
  return `pr/${String(n)}`;
}

export function escapeHtml(s) {
  return String(s).replace(/[&<>\"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
}

/** URL publique du site Pages du dépôt (project pages : owner.github.io/repo). */
export function siteUrl(repo) {
  const [owner, name] = String(repo).split("/");
  return `https://${owner}.github.io/${name}`;
}

/** Choisit l'artefact correspondant au nom : non expiré, le plus récent d'abord. */
export function pickArtifact(artifacts, name) {
  return (artifacts ?? [])
    .filter((a) => a && a.name === name && !a.expired)
    .sort((a, b) => String(b.created_at ?? "").localeCompare(String(a.created_at ?? "")))[0] ?? null;
}

export function buildIndexHtml(entries, url) {
  const items = entries
    .map((e) => `      <li><a href=\"${url}/pr/${escapeHtml(e.n)}/\">/pr/${escapeHtml(e.n)}/</a> — ${escapeHtml(e.title)}</li>`)
    .join("\n");
  return `<!doctype html>
<html lang="fr">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>auris — previews de PR</title>
<style>
  body { background: #0b0b0b; color: #e8e8e8; font: 15px/1.6 Inter, system-ui, sans-serif; max-width: 720px; margin: 48px auto; padding: 0 16px; }
  h1 { font-size: 20px; } h1 .accent { color: #d4af37; }
  a { color: #d4af37; }
  li { margin: 6px 0; }
  .note { color: #999; font-size: 13px; }
</style>
</head>
<body>
  <h1><span class="accent">auris</span> — previews de PR (#480)</h1>
  <ul>
${items}
  </ul>
  <p class="note">Previews self-hosted (GitHub Pages) : UI buildée en mode démo (données mock, sans backend).
  Chaque dossier <code>/pr/&lt;n&gt;/</code> est supprimé automatiquement à la fermeture de la PR #n.</p>
</body>
</html>
`;
}

/**
 * Copie les artefacts previews présents dans le site. Retourne les entrées
 * effectivement assemblées (une par PR ouverte ayant un artefact, + main).
 * @param {{siteDir: string, previewsDir: string, open: Array<{n: string|number, title: string}>}} o
 */
export async function assemblePreviews({ siteDir, previewsDir, open }) {
  const entries = [];
  let available = [];
  try {
    available = await readdir(previewsDir);
  } catch { /* pas d'artefact téléchargé : site docs seul */ }
  for (const pr of open) {
    const n = String(pr.n);
    const src = join(previewsDir, artifactName(n));
    if (!available.includes(artifactName(n))) continue;
    const dest = join(siteDir, prPath(n));
    await mkdir(join(siteDir, "pr"), { recursive: true });
    await cp(src, dest, { recursive: true });
    entries.push({ n, title: pr.title });
  }
  return entries;
}

// --- API GitHub + main ---

function argValue(args, flag, fallback = null) {
  const i = args.indexOf(flag);
  return i >= 0 ? args[i + 1] : fallback;
}

async function gh(token, repo, path, init) {
  const res = await fetch(`https://api.github.com/repos/${repo}${path}`, {
    ...init,
    headers: {
      Authorization: `Bearer ${token}`,
      Accept: "application/vnd.github+json",
      "X-GitHub-Api-Version": "2022-11-28",
      ...(init?.headers ?? {}),
    },
  });
  return res;
}

async function listOpenPrs(token, repo) {
  const out = [];
  for (let page = 1; page <= 5; page++) {
    const res = await gh(token, repo, `/pulls?state=open&per_page=100&page=${page}`);
    if (!res.ok) throw new Error(`GET pulls -> ${res.status}`);
    const prs = await res.json();
    out.push(...prs.map((p) => ({ n: p.number, title: p.title })));
    if (prs.length < 100) break;
  }
  return out;
}

async function listArtifacts(token, repo) {
  const out = [];
  for (let page = 1; page <= 10; page++) {
    const res = await gh(token, repo, `/actions/artifacts?per_page=100&page=${page}`);
    if (!res.ok) throw new Error(`GET artifacts -> ${res.status}`);
    const arts = (await res.json()).artifacts ?? [];
    out.push(...arts);
    if (arts.length < 100) break;
  }
  return out;
}

/** Télécharge le zip de l'artefact et l'extrait dans destDir. */
export async function downloadArtifact(token, art, destDir) {
  const res = await fetch(art.archive_download_url, {
    redirect: "manual",
    headers: {
      Authorization: `Bearer ${token}`,
      Accept: "application/vnd.github+json",
      "User-Agent": "auris-pages-assemble",
    },
  });
  const loc = res.headers.get("location");
  if (res.status !== 302 || !loc) {
    throw new Error(`artefact ${art.name}: archive_download_url -> ${res.status} (pas de redirection)`);
  }
  const zip = await fetch(loc, { headers: { "User-Agent": "auris-pages-assemble" } });
  if (!zip.ok) throw new Error(`artefact ${art.name}: téléchargement zip -> ${zip.status}`);
  const buf = Buffer.from(await zip.arrayBuffer());
  const zipPath = join(destDir, "..", `${art.name}.zip`);
  await mkdir(destDir, { recursive: true });
  await writeFile(zipPath, buf);
  try {
    await run("unzip", ["-q", "-o", zipPath, "-d", destDir]);
  } finally {
    await rm(zipPath, { force: true });
  }
}

async function deleteArtifact(token, repo, n) {
  const name = artifactName(n);
  for (let page = 1; page <= 5; page++) {
    const res = await gh(token, repo, `/actions/artifacts?per_page=100&page=${page}`);
    if (!res.ok) {
      console.warn(`delete-artifact: GET artifacts -> ${res.status} (ignoré)`);
      return;
    }
    const arts = (await res.json()).artifacts ?? [];
    for (const a of arts.filter((a) => a.name === name)) {
      const del = await gh(token, repo, `/actions/artifacts/${a.id}`, { method: "DELETE" });
      console.log(`delete-artifact: ${name} (id ${a.id}) -> ${del.status === 204 ? "supprimé" : del.status}`);
    }
    if (arts.length < 100) break;
  }
}

async function main() {
  const args = process.argv.slice(2);
  const repo = argValue(args, "--repo");
  const token = process.env.GH_TOKEN || process.env.GITHUB_TOKEN;
  if (!repo || !token) {
    console.error("usage: --repo owner/repo (GH_TOKEN requis) + --site/--previews ou --delete-artifact");
    process.exit(2);
  }
  const del = argValue(args, "--delete-artifact");
  if (del) {
    await deleteArtifact(token, repo, del);
    return;
  }
  const siteDir = argValue(args, "--site", "site");
  const previewsDir = argValue(args, "--previews", "/tmp/previews");
  await mkdir(previewsDir, { recursive: true });
  let available = [];
  try { available = await readdir(previewsDir); } catch { /* dossier vide */ }
  const open = await listOpenPrs(token, repo);
  open.push({ n: "main", title: "main (dernière version mergée)" });
  // Télécharge via l'API les artefacts manquants (tous runs confondus) :
  // les previews persistent ainsi entre les déploiements déclenchés par main.
  const arts = await listArtifacts(token, repo);
  for (const pr of open) {
    const name = artifactName(pr.n);
    if (available.includes(name)) continue;
    const art = pickArtifact(arts, name);
    if (!art) {
      console.warn(`pages-assemble: pas d'artefact ${name} (jamais buildé ou expiré)`);
      continue;
    }
    await downloadArtifact(token, art, join(previewsDir, name));
    console.log(`pages-assemble: artefact ${name} téléchargé (id ${art.id})`);
  }
  const entries = await assemblePreviews({ siteDir, previewsDir, open });
  await mkdir(join(siteDir, "pr"), { recursive: true });
  await writeFile(join(siteDir, "pr", "index.html"), buildIndexHtml(entries, siteUrl(repo)));
  console.log(`pages-assemble: ${entries.length} preview(s) dans le site: ${entries.map((e) => `/pr/${e.n}/`).join(", ") || "(aucune)"}`);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  main().catch((err) => {
    console.error(err);
    process.exit(2);
  });
}
