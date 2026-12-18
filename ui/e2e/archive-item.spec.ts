import { expect, test } from "@playwright/test";

// #665 — header actions of an archive.org item in Browse.
test.describe("Parcourir — actions d'un item archive.org (#665)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: [{ id: "mock-arch2", name: "archive.org", enabled: true, kind: "archive" }], health: {} } });
    await page.goto("/");
    await page.locator(".nav-item", { hasText: "Parcourir" }).click();
    await page.locator(".content .grid .card", { hasText: "archive.org" }).click();
    await page.locator(".content .grid .card", { hasText: "KindOfBlue" }).click();
  });

  test("lien vers la page de l'item sur archive.org", async ({ page }) => {
    const link = page.getByRole("link", { name: "Ouvrir dans archive.org" });
    await expect(link).toHaveAttribute("href", "https://archive.org/details/KindOfBlue");
    await expect(link).toHaveAttribute("target", "_blank");
    await expect(link).toHaveAttribute("rel", "noopener noreferrer");
  });

  test("« Télécharger l'album » annonce la taille et crée un job par piste filtrée", async ({ page }) => {
    const uris: string[] = [];
    page.on("request", (r) => { if (r.method() === "POST" && r.url().endsWith("/api/downloads")) uris.push(r.postDataJSON().uri); });
    await page.locator(".content .chips .chip-btn", { hasText: "FLAC" }).click();
    await expect(page.locator(".content .grid .card")).toHaveCount(2);
    const button = page.getByRole("button", { name: "Télécharger l'album dans Auris" });

    let asked = "";
    page.once("dialog", (d) => { asked = d.message(); void d.dismiss(); });
    await button.click();
    expect(asked).toBe("Télécharger 2 pistes (98.2 Mo) dans Auris ?");
    expect(uris).toEqual([]);

    page.once("dialog", (d) => void d.accept());
    await button.click();
    await expect(page.getByText("2 pistes ajoutées aux téléchargements")).toBeVisible();
    expect(uris).toEqual(["src://mock-arch2/file/KindOfBlue/01 - So What.flac", "src://mock-arch2/file/KindOfBlue/02 - Freddie Freeloader.flac"]);
  });

  test("un refus du serveur est affiché", async ({ page }) => {
    await page.route("**/api/downloads", (route) => route.fulfill({ status: 400, json: { error: "déjà en file" } }));
    page.once("dialog", (d) => void d.accept());
    await page.getByRole("button", { name: "Télécharger l'album dans Auris" }).click();
    await expect(page.getByText(/4 pistes refusées : .*déjà en file/)).toBeVisible();
  });
});
