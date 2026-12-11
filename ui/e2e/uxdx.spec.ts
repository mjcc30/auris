import { expect, test } from "@playwright/test";

import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

// #479 — collecte des artifacts du scoring UX/UI/DX (tools/uxdx_score.py).
// Un seul test (mode shard-proof : le shard CI qui l'exécute écrit tous les
// fichiers) qui produit dans ui/uxdx-artifacts/ :
//   axe.json       violations axe-core (toutes, avec impact) par vue
//   console.json   erreurs console + pageerror par vue
//   labels.json    libellés visibles dupliqués par vue (ex. « Recherche » x3)
//   perf.json      LCP / INP / CLS (Web Vitals) sur l'accueil
//   overflow.json  overflow horizontal par vue (412px et 1600px)

const AXE_PATH = fileURLToPath(new URL("../node_modules/axe-core/axe.min.js", import.meta.url));
const ART_DIR = join(process.cwd(), "uxdx-artifacts");

function writeArtifact(name: string, data: unknown) {
  mkdirSync(ART_DIR, { recursive: true });
  writeFileSync(join(ART_DIR, name), JSON.stringify(data, null, 2));
}

const SOURCES = [
  { id: "mock-ok", name: "NAS OK", enabled: true, kind: "smb", host: "192.168.1.10" },
];
const HEALTH = {
  "mock-ok": { source_id: "mock-ok", ok: true, latency_ms: 87, bytes_read: 0, detail: "sonde OK", checked_at: 0 },
};

// [view id (== ui/src/views/<Id>.tsx), libellé nav]
const VIEWS: Array<[string, string]> = [
  ["home", "Accueil"],
  ["library", "Bibliothèque"],
  ["browse", "Parcourir"],
  ["search", "Recherche"],
  ["radios", "Radios"],
  ["queue", "File d'attente"],
  ["settings", "Réglages"],
];

async function gotoView(page: import("@playwright/test").Page, view: string, label: string) {
  if (view !== "home") {
    // sous 880px la sidebar est repliée : ouvrir via le bouton « Menu » du topbar
    const toggle = page.locator(".topbar button.nav-toggle").first();
    if (await toggle.isVisible().catch(() => false)) await toggle.click();
    await page.locator(".nav-item", { hasText: label }).click();
    await expect(page.locator(".topbar-title")).toContainText(label);
  }
  await page.waitForLoadState("networkidle");
}

async function axeViolations(page: import("@playwright/test").Page) {
  await page.addScriptTag({ path: AXE_PATH });
  return page.evaluate(async () => {
    const w = window as unknown as { axe: any };
    const results = await w.axe.run(document, {
      runOnly: { type: "tag", values: ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"] },
    });
    return results.violations.map((v: any) => ({ id: v.id as string, impact: v.impact as string }));
  });
}

test.describe("artifacts scoring UX/UI/DX (#479)", () => {
  test("collecte axe + console + labels + perf + overflow", async ({ page }) => {
    test.slow();
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: SOURCES, health: HEALTH } });

    // console errors / pageerrors par vue
    const consoleByView: Record<string, string[]> = {};
    let current = "home";
    page.on("console", (m) => {
      if (m.type() !== "error") return;
      const url = m.location()?.url ?? "";
      // bruit d'environnement mock : 404 de ressource statique (favicon, font…)
      // hors /api/*, et assets de thème /api/packs/* (servis par le binaire en
      // prod, pas par le mock) — une erreur sur une autre route /api/* est un
      // vrai bug, on la garde
      if (/^Failed to load resource/.test(m.text())
          && (!url.includes("/api/") || url.includes("/api/packs/"))) return;
      (consoleByView[current] ??= []).push(`${url || "?"} :: ${m.text()}`);
    });
    page.on("pageerror", (e) => {
      (consoleByView[current] ??= []).push(String(e));
    });

    await page.goto("/");
    await expect(page.locator("footer.player .meta .title")).toContainText("Morceau Un");

    const axeScreens: Array<{ name: string; violations: Array<{ id: string; impact: string }> }> = [];
    const labelsViews: Array<{ view: string; duplicates: Array<{ text: string; count: number }> }> = [];
    const overflowViews: Array<{ view: string; overflow: boolean }> = [];

    for (const [view, label] of VIEWS) {
      current = view;
      await gotoView(page, view, label);

      axeScreens.push({ name: view, violations: await axeViolations(page) });

      const dups = await page.evaluate(() => {
        const texts: string[] = [];
        // contenu principal + titre de page (la sidebar nav est exclue : répéter
        // le nom de la vue dans nav + topbar est normal, pas un défaut UX)
        document.querySelectorAll(".content h1, .content h2, .topbar-title, .content button, .content input[placeholder]").forEach((el) => {
          const t = ((el as HTMLInputElement).placeholder || el.textContent || "").trim().replace(/\s+/g, " ");
          if (t) texts.push(t);
        });
        const counts = new Map<string, number>();
        for (const t of texts) counts.set(t, (counts.get(t) ?? 0) + 1);
        return [...counts.entries()].filter(([, c]) => c > 1).map(([text, count]) => ({ text, count }));
      });
      labelsViews.push({ view, duplicates: dups });

      const overflow = await page.evaluate(() => {
        const de = document.documentElement;
        return de.scrollWidth > window.innerWidth + 1;
      });
      overflowViews.push({ view, overflow });
    }

    // overflow au format mobile 412px
    await page.setViewportSize({ width: 412, height: 915 });
    for (const [view, label] of VIEWS) {
      current = view;
      await gotoView(page, view, label);
      const overflow = await page.evaluate(() => {
        const de = document.documentElement;
        return de.scrollWidth > window.innerWidth + 1;
      });
      const prev = overflowViews.find((v) => v.view === view);
      if (prev) prev.overflow = prev.overflow || overflow;
    }
    await page.setViewportSize({ width: 1600, height: 900 });

    // Web Vitals sur l'accueil (LCP/CLS bufferisés + INP après 2 clics de nav)
    await gotoView(page, "home", "Accueil");
    await page.locator(".nav-item", { hasText: "Bibliothèque" }).click();
    await page.locator(".nav-item", { hasText: "Accueil" }).click();
    await page.waitForLoadState("networkidle");
    const vitals = await page.evaluate(async () => {
      const out = { lcp: 0, cls: 0, inp: 0 };
      await new Promise<void>((res) => {
        new PerformanceObserver((l) => {
          for (const e of l.getEntries()) out.lcp = Math.max(out.lcp, (e as any).startTime);
        }).observe({ type: "largest-contentful-paint", buffered: true });
        new PerformanceObserver((l) => {
          for (const e of l.getEntries()) if (!(e as any).hadRecentInput) out.cls += (e as any).value;
        }).observe({ type: "layout-shift", buffered: true });
        new PerformanceObserver((l) => {
          for (const e of l.getEntries()) out.inp = Math.max(out.inp, (e as any).duration);
        }).observe({ type: "event", buffered: true, durationThreshold: 16 });
        setTimeout(res, 500);
      });
      return out;
    });

    writeArtifact("axe.json", { screens: axeScreens });
    writeArtifact("console.json", {
      views: Object.entries(consoleByView).map(([view, errors]) => ({ view, errors })),
    });
    writeArtifact("labels.json", { views: labelsViews });
    writeArtifact("perf.json", { lcp_ms: vitals.lcp, inp_ms: vitals.inp, cls: vitals.cls });
    writeArtifact("overflow.json", { views: overflowViews });

    // le spec lui-même ne bloque pas sur les seuils (le ratchet est dans
    // tools/uxdx_score.py) — on vérifie juste que les artifacts sont écrits
    expect(axeScreens.length).toBe(VIEWS.length);
    expect(labelsViews.length).toBe(VIEWS.length);
    expect(overflowViews.length).toBe(VIEWS.length);
  });
});
