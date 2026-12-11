// Tests unitaires (node:test) de tools/pages-assemble.mjs (#480) : nommage des
// artefacts, chemins /pr/<n>/, échappement HTML de la page d'index et assemblage
// effectif des dossiers previews dans le site. Lancés par `npm run test:scripts`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtemp, mkdir, writeFile, readFile, readdir } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

import {
  artifactName,
  prPath,
  escapeHtml,
  siteUrl,
  pickArtifact,
  buildIndexHtml,
  assemblePreviews,
} from "../../tools/pages-assemble.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));

test("artifactName / prPath", () => {
  assert.equal(artifactName(488), "pr-preview-488");
  assert.equal(artifactName("main"), "pr-preview-main");
  assert.equal(prPath(488), "pr/488");
});

test("pickArtifact choisit le plus récent non expiré correspondant au nom", () => {
  const arts = [
    { name: "pr-preview-489", expired: false, created_at: "2026-12-01T00:00:00Z", id: 1 },
    { name: "pr-preview-489", expired: true, created_at: "2026-12-10T00:00:00Z", id: 2 }, // expiré : ignoré
    { name: "pr-preview-489", expired: false, created_at: "2026-12-05T00:00:00Z", id: 3 },
    { name: "pr-preview-490", expired: false, created_at: "2026-12-11T00:00:00Z", id: 4 },
  ];
  assert.equal(pickArtifact(arts, "pr-preview-489").id, 3); // plus récent non expiré (id 2 expiré, id 1 plus vieux)
  assert.equal(pickArtifact(arts, "pr-preview-490").id, 4);
  assert.equal(pickArtifact(arts, "pr-preview-999"), null);
  assert.equal(pickArtifact([], "x"), null);
  assert.equal(pickArtifact(null, "x"), null);
});

test("escapeHtml échappe & < > \" '", () => {
  assert.equal(escapeHtml(`<b>"&'</b>`), "&lt;b&gt;&quot;&amp;&#39;&lt;/b&gt;");
});

test("siteUrl déduit l'URL project-pages du dépôt", () => {
  assert.equal(siteUrl("mjcc30/auris"), "https://mjcc30.github.io/auris");
});

test("buildIndexHtml liste les previews avec titres échappés et liens absolus", () => {
  const html = buildIndexHtml(
    [
      { n: 488, title: 'Recherche v2 <script>alert(1)</script>' },
      { n: "main", title: "main" },
    ],
    "https://mjcc30.github.io/auris",
  );
  assert.ok(html.includes('href="https://mjcc30.github.io/auris/pr/488/"'));
  assert.ok(html.includes("/pr/main/"));
  assert.ok(html.includes("&lt;script&gt;"));
  assert.ok(!html.includes("<script>alert"));
});

test("assemblePreviews copie les artefacts des PR ouvertes et ignore les autres", async () => {
  const tmp = await mkdtemp(join(tmpdir(), "pages-assemble-"));
  const site = join(tmp, "site");
  const previews = join(tmp, "previews");
  await mkdir(join(site), { recursive: true });
  await mkdir(join(previews, "pr-preview-488"), { recursive: true });
  await writeFile(join(previews, "pr-preview-488", "index.html"), "<html>pr 488</html>");
  await mkdir(join(previews, "pr-preview-999"), { recursive: true }); // PR fermée : artefact encore là
  await writeFile(join(previews, "pr-preview-999", "index.html"), "<html>pr 999</html>");
  await mkdir(join(previews, "pr-preview-main"), { recursive: true });
  await writeFile(join(previews, "pr-preview-main", "index.html"), "<html>main</html>");

  const entries = await assemblePreviews({
    siteDir: site,
    previewsDir: previews,
    open: [
      { n: 488, title: "PR 488" },
      { n: 999, title: "PR fermée" }, // ne doit PAS être copiée (pas dans la liste? si -> test ci-dessous
      { n: "main", title: "main" },
    ].filter((p) => p.n !== 999),
  });

  assert.deepEqual(entries.map((e) => e.n).sort(), ["488", "main"]);
  assert.equal(await readFile(join(site, "pr", "488", "index.html"), "utf8"), "<html>pr 488</html>");
  assert.equal(await readFile(join(site, "pr", "main", "index.html"), "utf8"), "<html>main</html>");
  await assert.rejects(readdir(join(site, "pr", "999"))); // jamais copié
});

test("assemblePreviews tolère un dossier previews inexistant (site docs seul)", async () => {
  const tmp = await mkdtemp(join(tmpdir(), "pages-assemble-"));
  const entries = await assemblePreviews({
    siteDir: join(tmp, "site"),
    previewsDir: join(tmp, "inexistant"),
    open: [{ n: 488, title: "PR 488" }],
  });
  assert.deepEqual(entries, []);
});
