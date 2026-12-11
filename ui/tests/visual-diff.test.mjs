// Tests unitaires (node:test) du diff visuel chiffré #478.
// Lancés par `npm run test:scripts` (node --test tests/) — volontairement
// hors de e2e/ pour ne pas être ramassés par Playwright (testDir ./e2e).
//
// Couvre : images identiques, pixels modifiés, tailles différentes,
// fichiers manquants (vue ajoutée/supprimée), collecte de l'union des vues,
// rapport JSON (seuil, ok, résumé) et le rendu du commentaire PR (marqueur
// idempotent + tableau + liens raw vers les PNG de diff).

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtemp, mkdir, writeFile, readFile, readdir } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { execFile } from "node:child_process";
import { promisify } from "node:util";

import { PNG } from "pngjs";

import {
  diffPngBuffers,
  collectViews,
  buildReport,
  renderComment,
} from "../e2e/visual-diff.mjs";

const run = promisify(execFile);
const HERE = dirname(fileURLToPath(import.meta.url));
const SCRIPT = join(HERE, "..", "e2e", "visual-diff.mjs");

function solidPng(width, height, [r, g, b]) {
  const png = new PNG({ width, height });
  for (let i = 0; i < png.data.length; i += 4) {
    png.data[i] = r;
    png.data[i + 1] = g;
    png.data[i + 2] = b;
    png.data[i + 3] = 255;
  }
  return PNG.sync.write(png);
}

function setPixel(buf, width, x, y, [r, g, b]) {
  const png = PNG.sync.read(buf);
  const i = (width * y + x) * 4;
  png.data[i] = r;
  png.data[i + 1] = g;
  png.data[i + 2] = b;
  return PNG.sync.write(png);
}

test("images identiques -> 0% modifié", () => {
  const a = solidPng(10, 10, [10, 20, 30]);
  const { pct, count, width, height, diffPng } = diffPngBuffers(a, a);
  assert.equal(count, 0);
  assert.equal(pct, 0);
  assert.equal(width, 10);
  assert.equal(height, 10);
  assert.ok(Buffer.isBuffer(diffPng), "un PNG de diff est produit");
});

test("5 pixels modifiés sur 10x10 -> pct = 5.0", () => {
  let b = solidPng(10, 10, [10, 20, 30]);
  for (const [x, y] of [[0, 0], [3, 3], [9, 9], [5, 2], [7, 8]]) {
    b = setPixel(b, 10, x, y, [200, 0, 0]);
  }
  const { pct, count } = diffPngBuffers(solidPng(10, 10, [10, 20, 30]), b);
  assert.equal(count, 5);
  assert.equal(pct, 5.0);
});

test("tailles différentes -> l'aire ajoutée compte comme modifiée", () => {
  const a = solidPng(10, 10, [0, 0, 0]); // 100 px
  const b = solidPng(12, 10, [0, 0, 0]); // 120 px, mêmes 100 px + 20 nouveaux
  const { pct, width, height } = diffPngBuffers(a, b);
  assert.equal(width, 12);
  assert.equal(height, 10);
  assert.ok(Math.abs(pct - (20 / 120) * 100) < 1e-3, `pct=${pct}`); // pct arrondi à 1e-4
});

test("collectViews = union triée des *.png avant/après", async () => {
  const dir = await mkdtemp(join(tmpdir(), "vd-"));
  const before = join(dir, "before");
  const after = join(dir, "after");
  await mkdir(before, { recursive: true });
  await mkdir(after, { recursive: true });
  await writeFile(join(before, "home.png"), solidPng(2, 2, [1, 1, 1]));
  await writeFile(join(before, "queue.png"), solidPng(2, 2, [1, 1, 1]));
  await writeFile(join(after, "home.png"), solidPng(2, 2, [1, 1, 1]));
  await writeFile(join(after, "radios.png"), solidPng(2, 2, [1, 1, 1]));
  await writeFile(join(after, "notes.txt"), "pas un png");
  const views = await collectViews(before, after);
  assert.deepEqual(views, ["home", "queue", "radios"]);
});

test("buildReport : vue supprimée = 100% (régression), vue ajoutée = 100%", async () => {
  const dir = await mkdtemp(join(tmpdir(), "vd-"));
  const before = join(dir, "before");
  const after = join(dir, "after");
  await mkdir(before, { recursive: true });
  await mkdir(after, { recursive: true });
  await writeFile(join(before, "home.png"), solidPng(2, 2, [1, 1, 1]));
  await writeFile(join(before, "old.png"), solidPng(2, 2, [1, 1, 1]));
  await writeFile(join(after, "home.png"), solidPng(2, 2, [1, 1, 1]));
  await writeFile(join(after, "new.png"), solidPng(2, 2, [1, 1, 1]));
  const views = await collectViews(before, after);
  const report = await buildReport(before, after, views, { threshold: 0.5 });
  assert.equal(report.threshold_pct, 0.5);
  const byView = Object.fromEntries(report.views.map((v) => [v.view, v]));
  assert.equal(byView.home.pct, 0);
  assert.equal(byView.home.ok, true);
  assert.equal(byView.old.status, "removed");
  assert.equal(byView.old.pct, 100);
  assert.equal(byView.old.ok, false);
  assert.equal(byView.new.status, "added");
  assert.equal(byView.new.ok, false);
  assert.equal(report.summary.total, 3);
  assert.equal(report.summary.ok, 1);
  assert.deepEqual(report.summary.regressions, ["new", "old"]);
});

test("buildReport : seuil respecté (5% modifiés, seuil 5 -> ok)", async () => {
  const dir = await mkdtemp(join(tmpdir(), "vd-"));
  const before = join(dir, "before");
  const after = join(dir, "after");
  await mkdir(before, { recursive: true });
  await mkdir(after, { recursive: true });
  let b = solidPng(10, 10, [0, 0, 0]);
  for (const [x, y] of [[0, 0], [3, 3], [9, 9], [5, 2], [7, 8]]) {
    b = setPixel(b, 10, x, y, [255, 255, 255]);
  }
  await writeFile(join(before, "home.png"), solidPng(10, 10, [0, 0, 0]));
  await writeFile(join(after, "home.png"), b);
  const report = await buildReport(before, after, ["home"], { threshold: 5 });
  assert.equal(report.views[0].pct, 5.0);
  assert.equal(report.views[0].ok, true);
});

test("renderComment : marqueur idempotent, tableau, liens raw des diff", () => {
  const report = {
    threshold_pct: 0.5,
    views: [
      { view: "home", pct: 0, ok: true, status: "ok" },
      { view: "radios", pct: 3.25, ok: false, status: "changed" },
    ],
    summary: { total: 2, ok: 1, regressions: ["radios"] },
  };
  const md = renderComment(report, {
    pr: 477,
    repo: "mjcc30/auris",
    branch: "pr-screenshots",
  });
  assert.ok(md.includes("<!-- auris-visual-diff -->"), "marqueur présent");
  assert.ok(md.includes("| Vue |"), "tableau markdown");
  assert.ok(md.includes("`radios`"), "ligne radios");
  assert.ok(md.includes("3.25"), "pct affiché");
  assert.ok(md.includes("régression"), "verdict");
  assert.ok(
    md.includes("raw.githubusercontent.com/mjcc30/auris/pr-screenshots/pr-477/diff/radios.png"),
    "lien raw vers le PNG de diff",
  );
});

test("CLI : --before/--after/--json/--out produit le JSON et les PNG de diff", async () => {
  const dir = await mkdtemp(join(tmpdir(), "vd-cli-"));
  const before = join(dir, "before");
  const after = join(dir, "after");
  const out = join(dir, "diff");
  const json = join(dir, "visual-diff.json");
  await mkdir(before, { recursive: true });
  await mkdir(after, { recursive: true });
  let b = solidPng(10, 10, [0, 0, 0]);
  b = setPixel(b, 10, 4, 4, [255, 0, 0]); // 1 px -> 1%
  await writeFile(join(before, "home.png"), solidPng(10, 10, [0, 0, 0]));
  await writeFile(join(after, "home.png"), b);
  await run("node", [
    SCRIPT,
    "--before", before,
    "--after", after,
    "--out", out,
    "--json", json,
    "--threshold", "0.5",
  ]);
  const report = JSON.parse(await readFile(json, "utf8"));
  assert.equal(report.threshold_pct, 0.5);
  assert.equal(report.views.length, 1);
  assert.equal(report.views[0].view, "home");
  assert.equal(report.views[0].pct, 1.0);
  assert.equal(report.views[0].ok, false);
  const files = await readdir(out);
  assert.deepEqual(files, ["home.png"], "PNG de diff écrit uniquement si pct > 0");
});

test("CLI : --strict sort 1 si régression au-delà du seuil, 0 sinon", async () => {
  const dir = await mkdtemp(join(tmpdir(), "vd-strict-"));
  const before = join(dir, "before");
  const after = join(dir, "after");
  await mkdir(before, { recursive: true });
  await mkdir(after, { recursive: true });
  await writeFile(join(before, "home.png"), solidPng(10, 10, [0, 0, 0]));
  await writeFile(join(after, "home.png"), solidPng(10, 10, [0, 0, 0]));
  await run("node", [SCRIPT, "--before", before, "--after", after, "--json", join(dir, "a.json"), "--strict"]);
  let b = solidPng(10, 10, [0, 0, 0]);
  b = setPixel(b, 10, 1, 1, [255, 255, 255]); // 1 px = 1% > seuil 0.5
  await writeFile(join(after, "home.png"), b);
  await assert.rejects(
    run("node", [SCRIPT, "--before", before, "--after", after, "--json", join(dir, "b.json"), "--strict", "--threshold", "0.5"]),
    (err) => err.code === 1,
  );
});
