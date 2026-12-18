import { expect, test } from "@playwright/test";

// Scénarios e2e écrits en style BDD : chaque test.step est un Given / When / Then.
// Lisible par tout le monde sans la machinerie .feature (cucumber / playwright-bdd),
// qu'on pourra ajouter plus tard si des non-devs doivent éditer les scénarios.

test.describe("lecteur (contre backend mock)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
  });

  test("next / prev parcourent la file d'attente", async ({ page }) => {
    await test.step("Given une file de 3 titres en lecture, le titre 1 est affiché", async () => {
      await page.goto("/");
      await expect(page.locator("footer.player .meta .title")).toContainText("Morceau Un");
    });

    await test.step("When je clique sur « Suivant »", async () => {
      await page.locator('footer.player button[title="Suivant"]').click();
    });

    await test.step("Then le titre 2 s'affiche dans le lecteur", async () => {
      await expect(page.locator("footer.player .meta .title")).toContainText("Morceau Deux");
    });

    await test.step("When je clique sur « Précédent »", async () => {
      await page.locator('footer.player button[title="Précédent"]').click();
    });

    await test.step("Then le titre 1 revient", async () => {
      await expect(page.locator("footer.player .meta .title")).toContainText("Morceau Un");
    });
  });

  test("cliquer une ligne de la file relance la lecture à partir de ce titre", async ({ page }) => {
    await test.step("Given la vue File d'attente ouverte avec 3 lignes", async () => {
      await page.goto("/");
      await page.locator(".nav-item", { hasText: "File d'attente" }).click();
      await expect(page.locator(".topbar-title")).toContainText("File d'attente");
      await expect(page.locator("table.tracks tbody tr")).toHaveCount(3);
    });

    await test.step("When je clique sur la 3e ligne", async () => {
      await page.locator("table.tracks tbody tr").nth(2).click();
    });

    await test.step("Then le lecteur affiche le 3e titre", async () => {
      await expect(page.locator("footer.player .meta .title")).toContainText("Morceau Trois");
    });
  });

  test("le bouton répéter cycle off → all → one → off et envoie POST /api/player/repeat (#562)", async ({ page }) => {
    const modes: string[] = [];
    page.on("request", (req) => {
      if (req.method() === "POST" && new URL(req.url()).pathname === "/api/player/repeat") {
        modes.push(req.postDataJSON().mode);
      }
    });

    const btn = page.locator('footer.player button[title="Répéter"]');
    await test.step("Given le lecteur affiché (répéter = off)", async () => {
      await page.goto("/");
      await expect(btn).not.toHaveClass(/active/);
      await expect(btn).toHaveAttribute("aria-pressed", "false");
      await expect(btn).toHaveAttribute("data-repeat", "off");
    });

    await test.step("When je clique une fois (off → all)", async () => {
      await btn.click();
      await expect(btn).toHaveClass(/active/);
      await expect(btn).toHaveAttribute("aria-pressed", "true");
      await expect(btn).toHaveAttribute("data-repeat", "all");
    });

    await test.step("When je clique encore deux fois (all → one → off)", async () => {
      const allSvg = await btn.innerHTML();
      await btn.click();
      await expect(btn).toHaveClass(/active/);
      await expect(btn).toHaveAttribute("data-repeat", "one");
      expect(await btn.innerHTML()).not.toBe(allSvg);

      await btn.click();
      await expect(btn).not.toHaveClass(/active/);
      await expect(btn).toHaveAttribute("aria-pressed", "false");
      await expect(btn).toHaveAttribute("data-repeat", "off");
      expect(modes).toEqual(["all", "one", "off"]);
    });
  });

  test("le bouton aléatoire bascule active et envoie POST /api/player/shuffle (#562)", async ({ page }) => {
    const payloads: boolean[] = [];
    page.on("request", (req) => {
      if (req.method() === "POST" && new URL(req.url()).pathname === "/api/player/shuffle") {
        payloads.push(req.postDataJSON().enabled);
      }
    });

    const btn = page.locator("footer.player button.ctl-shuffle");
    await test.step("Given le lecteur affiché (aléatoire désactivé)", async () => {
      await page.goto("/");
      await expect(btn).not.toHaveClass(/active/);
      await expect(btn).toHaveAttribute("aria-pressed", "false");
    });

    await test.step("When je clique sur .ctl-shuffle", async () => {
      await btn.click();
      await expect(btn).toHaveClass(/active/);
      await expect(btn).toHaveAttribute("aria-pressed", "true");
    });

    await test.step("When je clique à nouveau sur .ctl-shuffle", async () => {
      await btn.click();
      await expect(btn).not.toHaveClass(/active/);
      await expect(btn).toHaveAttribute("aria-pressed", "false");
      expect(payloads).toEqual([true, false]);
    });
  });

  test("le slider Progression envoie POST /api/player/seek et met à jour le temps (#562)", async ({ page }) => {
    const seeks: number[] = [];
    page.on("request", (req) => {
      if (req.method() === "POST" && new URL(req.url()).pathname === "/api/player/seek") {
        seeks.push(req.postDataJSON().secs);
      }
    });

    await test.step("Given une piste en lecture (position initiale 0:12)", async () => {
      await page.goto("/");
      await expect(page.locator("footer.player .seek span").first()).toHaveText("0:12");
    });

    await test.step("When je déplace le slider Progression à 90 s", async () => {
      const slider = page.locator('footer.player input[type="range"][aria-label="Progression"]');
      await slider.fill("90");
    });

    await test.step("Then POST /api/player/seek reçoit 90 et le temps passe à 1:30", async () => {
      await expect(page.locator("footer.player .seek span").first()).toHaveText("1:30");
      expect(seeks).toContain(90);
    });
  });

  test("à 929px, les badges du lecteur ne recouvrent pas les contrôles (#368)", async ({ page }) => {

    await test.step("Given une lecture en cours à 929px de large", async () => {

      await page.setViewportSize({ width: 929, height: 900 });
      await page.goto("/");
      await expect(page.locator("footer.player .meta .title")).toContainText("Morceau Un");
    });

    await test.step("Then aucun badge de la barre droite ne chevauche un bouton de contrôle", async () => {

      const overlap = await page.evaluate(() => {
        const buttons = [...document.querySelectorAll("footer.player .controls button")].map((b) => b.getBoundingClientRect());
        return [...document.querySelectorAll("footer.player .right .badge")].some((badge) => {
          const r = badge.getBoundingClientRect();
          return r.width > 0 && buttons.some((b) => r.left < b.right && r.right > b.left && r.top < b.bottom && r.bottom > b.top);
        });
      });
      expect(overlap).toBe(false);
    });

    await test.step("When je clique sur « Pause »", async () => {

      await page.locator("footer.player button.play").click();
    });

    await test.step("Then la lecture passe en pause", async () => {

      await expect(page.locator("footer.player button.play")).toHaveAttribute("title", "Lecture");
    });
  });

  test("à 800px, le bouton « Suivant » reste cliquable (#368)", async ({ page }) => {

    await test.step("Given une lecture en cours à 800px de large", async () => {

      await page.setViewportSize({ width: 800, height: 900 });
      await page.goto("/");
      await expect(page.locator("footer.player .meta .title")).toContainText("Morceau Un");
    });

    await test.step("Then le centre du bouton « Suivant » est bien le bouton lui-même", async () => {

      const hit = await page.evaluate(() => {
        const b = document.querySelector('footer.player button[title="Suivant"]');
        if (!b) return "bouton-absent";
        const r = b.getBoundingClientRect();
        return document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2)?.closest("button")?.getAttribute("title") ?? null;
      });
      expect(hit).toBe("Suivant");
    });

    await test.step("When je clique sur « Suivant »", async () => {

      await page.locator('footer.player button[title="Suivant"]').click();
    });

    await test.step("Then le titre 2 s'affiche dans le lecteur", async () => {

      await expect(page.locator("footer.player .meta .title")).toContainText("Morceau Deux");
    });
  });

  test("à 412px (Pixel 6 Pro), la rangée seek n'est pas tronquée à droite (#470)", async ({ page }) => {

    await test.step("Given une lecture en cours à 412px de large", async () => {

      await page.setViewportSize({ width: 412, height: 915 });
      await page.goto("/");
      await expect(page.locator("footer.player .meta .title")).toContainText("Morceau Un");
    });

    await test.step("Then aucun élément du lecteur ne déborde de sa boîte", async () => {

      const overflow = await page.evaluate(() => {
        const out = [];
        for (const el of document.querySelectorAll("footer.player, footer.player *")) {
          if (el.scrollWidth > el.clientWidth + 1) out.push(`${el.tagName}.${el.className} ${el.scrollWidth}>${el.clientWidth}`);
        }
        return out;
      });
      expect(overflow).toEqual([]);
    });

    await test.step("And les deux libellés de temps sont entièrement visibles", async () => {

      const spans = await page.evaluate(() =>
        [...document.querySelectorAll("footer.player .seek span")].map((s) => ({
          text: s.textContent,
          clipped: s.scrollWidth > s.clientWidth + 1,
        }))
      );
      expect(spans.length).toBe(2);
      expect(spans.map((s) => s.text)).toEqual(["0:12", "3:21"]);
      expect(spans.every((s) => !s.clipped)).toBe(true);
    });
  });

  test("la barre ne se réduit jamais en lecture, même après inactivité (#492 : mode Calme supprimé)", async ({ page }) => {
    await page.goto("/");
    await expect(page.locator("footer.player .meta .title")).toContainText("Morceau Un");
    const bar = page.locator("footer.player");
    await expect(bar).not.toHaveClass(/calm/);
    // 6 s d'inactivité (le mode Calme réduisait la barre après 5 s)
    await page.waitForTimeout(6000);
    await expect(bar).not.toHaveClass(/calm/);
    // tout le chrome reste visible
    await expect(bar.locator(".controls button:not(.play)").first()).toBeVisible();
    await expect(bar.locator(".right .icon-btn-out").first()).toBeVisible();
    // mouvement souris + touche : aucun changement d'état
    await page.mouse.move(500, 400);
    await page.keyboard.press("Tab");
    await expect(bar).not.toHaveClass(/calm/);
  });
});
