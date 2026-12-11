#!/usr/bin/env node
// Diff visuel chiffré entre captures "avant" (main) et "après" (PR) — #478.
// 100 % self-hosted : pixelmatch + pngjs (devDependencies de ui/), aucun
// service externe (pas de Chromatic/Argos/Percy).
//
// Usage :
//   node e2e/visual-diff.mjs --before DIR --after DIR [--out DIR] [--json FILE]
//                            [--threshold 0.5] [--strict]
//
//   --before/--after  répertoires de PNG (ex: /tmp/shots-before, /tmp/shots-after)
//   --out            répertoire des PNG de diff (écrits seulement si pct > 0)
//   --json           rapport {threshold_pct, views:[{view,pct,threshold,ok,status}],
//                    summary} — consommé par tools/uxdx_score.py (entrée
//                    "visual-diff", catégorie UI, #479)
//   --threshold      % de pixels modifiés toléré par vue (défaut 0.5)
//   --strict         exit 1 si au moins une vue dépasse le seuil
//
// Cas limites :
//   - vue absente d'un côté -> pct 100, status "added" (nouvelle vue) ou
//     "removed" (vue supprimée) : jamais silencieux
//   - tailles différentes -> canvas max(w,h), l'aire en plus compte comme
//     modifiée (padding transparent, canal alpha comparé)

import pixelmatch from "pixelmatch";
import { PNG } from "pngjs";
import { mkdir, readdir, readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

const round4 = (x) => Math.round(x * 10000) / 10000;
const fmtPct = (x) => String(round4(x));

function padTo(png, width, height) {
  const out = new PNG({ width, height }); // fond transparent (0,0,0,0)
  for (let y = 0; y < png.height; y++) {
    const src = y * png.width * 4;
    const dst = y * width * 4;
    png.data.copy(out.data, dst, src, src + png.width * 4);
  }
  return out;
}

// Compare deux buffers PNG. Retourne {count, pct, width, height, diffPng} :
// diffPng = image "après" avec les pixels modifiés surlignés par pixelmatch.
export function diffPngBuffers(beforeBuf, afterBuf, options = {}) {
  const a = PNG.sync.read(beforeBuf);
  const b = PNG.sync.read(afterBuf);
  const width = Math.max(a.width, b.width);
  const height = Math.max(a.height, b.height);
  const canvasA = a.width === width && a.height === height ? a : padTo(a, width, height);
  const canvasB = b.width === width && b.height === height ? b : padTo(b, width, height);
  const out = new PNG({ width, height });
  out.data.set(canvasB.data);
  const count = pixelmatch(canvasA.data, canvasB.data, out.data, width, height, {
    threshold: options.pixelThreshold ?? 0.1,
    alpha: true, // le padding transparent des tailles différentes compte comme modifié
  });
  return {
    count,
    pct: round4((count / (width * height)) * 100),
    width,
    height,
    diffPng: PNG.sync.write(out),
  };
}

// Union triée des vues (noms de fichiers *.png sans extension) présentes dans
// au moins un des deux répertoires.
export async function collectViews(beforeDir, afterDir) {
  const names = new Set();
  for (const dir of [beforeDir, afterDir]) {
    for (const f of await readdir(dir)) {
      if (f.endsWith(".png")) names.add(f.slice(0, -".png".length));
    }
  }
  return [...names].sort();
}

// Construit le rapport pour une liste de vues. Écrit les PNG de diff dans
// outDir (si fourni) pour les vues modifiées (pct > 0) ; une vue ajoutée
// produit son propre PNG comme "diff".
export async function buildReport(beforeDir, afterDir, views, { threshold = 0.5, outDir = null } = {}) {
  if (outDir) await mkdir(outDir, { recursive: true });
  const result = [];
  for (const view of views) {
    const [beforeBuf, afterBuf] = await Promise.all([
      readFile(join(beforeDir, `${view}.png`)).catch(() => null),
      readFile(join(afterDir, `${view}.png`)).catch(() => null),
    ]);
    if (beforeBuf && afterBuf) {
      const { pct, diffPng } = diffPngBuffers(beforeBuf, afterBuf);
      if (outDir && pct > 0) await writeFile(join(outDir, `${view}.png`), diffPng);
      result.push({
        view,
        pct,
        threshold,
        ok: pct <= threshold,
        status: pct > 0 ? "changed" : "ok",
      });
    } else if (afterBuf) {
      if (outDir) await writeFile(join(outDir, `${view}.png`), afterBuf);
      result.push({ view, pct: 100, threshold, ok: false, status: "added" });
    } else {
      result.push({ view, pct: 100, threshold, ok: false, status: "removed" });
    }
  }
  const ok = result.filter((v) => v.ok).length;
  return {
    threshold_pct: threshold,
    views: result,
    summary: {
      total: result.length,
      ok,
      regressions: result.filter((v) => !v.ok).map((v) => v.view),
    },
  };
}

// Commentaire PR (markdown) — le marqueur HTML rend le commentaire idempotent
// (tools/pr-comment.mjs le retrouve et le met à jour au lieu de spammer).
export function renderComment(report, { pr, repo, branch }) {
  const raw = (view) =>
    `https://raw.githubusercontent.com/${repo}/${branch}/pr-${pr}/diff/${view}.png`;
  const rows = report.views.map((v) => {
    const link =
      v.status === "ok" ? "—" : `[diff](${raw(v.view)})`;
    return `| \`${v.view}\` | ${fmtPct(v.pct)} % | ${v.threshold} % | ${v.ok ? "OK" : "régression"} | ${link} |`;
  });
  const s = report.summary;
  const verdict =
    s.regressions.length === 0
      ? `Aucune régression visuelle (seuil ${report.threshold_pct} % par vue).`
      : `**${s.regressions.length}/${s.total} vue(s) au-delà du seuil** : ${s.regressions.map((v) => `\`${v}\``).join(", ")}`;
  return [
    "<!-- auris-visual-diff -->",
    `## Diff visuel chiffré (#478) — PR #${pr}`,
    "",
    `${verdict} ${s.ok}/${s.total} vues sous le seuil de ${report.threshold_pct} %.`,
    "",
    "| Vue | % pixels modifiés | Seuil | Statut | Diff |",
    "| --- | --- | --- | --- | --- |",
    ...rows,
    "",
    `Captures avant (main) / après (PR) : branche \`${branch}\` (\`pr-${pr}/before|after/\`).`,
    `PNG de diff téléchargeables via l'artefact CI \`pr-${pr}-visual-diff\`.`,
    "",
  ].join("\n");
}

function argValue(args, flag, fallback) {
  const i = args.indexOf(flag);
  return i >= 0 ? args[i + 1] : fallback;
}

async function main() {
  const args = process.argv.slice(2);
  const beforeDir = argValue(args, "--before");
  const afterDir = argValue(args, "--after");
  if (!beforeDir || !afterDir) {
    console.error("usage: visual-diff.mjs --before DIR --after DIR [--out DIR] [--json FILE] [--threshold 0.5] [--strict]");
    process.exit(2);
  }
  const outDir = argValue(args, "--out", null);
  const jsonFile = argValue(args, "--json", null);
  const threshold = Number(argValue(args, "--threshold", "0.5"));
  const strict = args.includes("--strict");

  const views = await collectViews(beforeDir, afterDir);
  const report = await buildReport(beforeDir, afterDir, views, { threshold, outDir });
  if (jsonFile) {
    await mkdir(join(jsonFile, ".."), { recursive: true });
    await writeFile(jsonFile, JSON.stringify(report, null, 2) + "\n");
  }
  for (const v of report.views) {
    console.log(`${v.ok ? "OK " : "!! "} ${v.view}: ${fmtPct(v.pct)}% (seuil ${threshold}%) [${v.status}]`);
  }
  console.log(`total ${report.summary.ok}/${report.summary.total} vues OK`);
  if (strict && report.summary.regressions.length > 0) process.exit(1);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  main().catch((err) => {
    console.error(err);
    process.exit(2);
  });
}
