// Applies the appearance settings (theme or pack, accent, text size, background)
// to the document.
import { applyAccent } from "./accent";
import { type AppearanceSettings } from "./api";
import { isCoverBackground } from "./appearance";
import { textScaleFactor } from "./textscale";
import { themeSettingsVars } from "./themeCatalog";

export function applyAppearance(a: AppearanceSettings) {
  const root = document.documentElement;
  // réglages du pack de thème actif (#155) : --ts-<clé>, et accent du pack prioritaire
  const { vars: tsVars, effectiveAccent } = themeSettingsVars(a.theme_settings ?? {}, a.accent);
  for (const [k, v] of Object.entries(tsVars)) root.style.setProperty(k, v);
  // #178 : taille du texte -> --text-scale sur <html> (consommée par `html { zoom: var(--text-scale) }`)
  root.style.setProperty("--text-scale", String(textScaleFactor(a.text_scale)));
  const theme = a.theme === "system"
    ? (window.matchMedia("(prefers-color-scheme: light)").matches ? "light" : "dark")
    : a.theme;
  let packLink: HTMLLinkElement | null = null;
  if (theme === "dark" || theme === "light") {
    root.dataset.theme = theme;
    document.getElementById("auris-theme-pack")?.remove();
  } else {
    // pack de thème : base sombre, le CSS du pack écrase les variables
    root.dataset.theme = "dark";
    packLink = document.getElementById("auris-theme-pack") as HTMLLinkElement | null;
    if (!packLink) {
      packLink = document.createElement("link");
      packLink.id = "auris-theme-pack";
      packLink.rel = "stylesheet";
      document.head.appendChild(packLink);
    }
    packLink.href = `/api/packs/theme/${encodeURIComponent(a.theme)}.css`;
  }
  const setAccent = () => applyAccent(root, effectiveAccent, theme === "light");
  if (packLink) packLink.onload = setAccent; // the pack decides between light and dark (#900)
  setAccent();
  const metaTc = document.querySelector('meta[name="theme-color"]');
  if (metaTc) metaTc.setAttribute("content", theme === "light" ? "#f5f5f5" : "#121212");
  if (a.background && !isCoverBackground(a.background)) {
    document.body.style.backgroundImage = `linear-gradient(rgba(0,0,0,0.55), rgba(0,0,0,0.8)), url("${a.background}")`;
    document.body.style.backgroundSize = "cover";
    document.body.style.backgroundAttachment = "fixed";
  } else {
    // « Pochette (glow) » (#435) : le fond est rendu par la div .bg-glow floutée
    document.body.style.backgroundImage = "";
    document.body.style.backgroundSize = "";
    document.body.style.backgroundAttachment = "";
  }
}
