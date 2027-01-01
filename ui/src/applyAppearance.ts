// Applies the appearance settings (theme or pack, accent, text size, background)
// to the document, and keeps the result in the browser: the inline scripts of
// index.html put it back before the first picture of a reload (#1136).
import { applyAccent } from "./accent";
import { type AppearanceSettings } from "./api";
import { isCoverBackground } from "./appearance";
import { textScaleFactor } from "./textscale";
import { themeSettingsVars } from "./themeCatalog";

const KEPT_KEY = "auris:appearance";
/** A community pack is at most 256 KiB. index.html reads with the same limit. */
const KEPT_MAX = 400_000;

/** Text of the pack sheet last read. */
let packText: { id: string; css: string } | null = null;
/** Number of the last call: a sheet read for an older one is dropped. */
let turn = 0;

/** Stores `kept`, or removes the old copy: too large, full or refused storage. */
function keep(kept: object | null) {
  try {
    const text = kept && JSON.stringify(kept);
    if (text && text.length <= KEPT_MAX) localStorage.setItem(KEPT_KEY, text);
    else localStorage.removeItem(KEPT_KEY);
  } catch {
    try { localStorage.removeItem(KEPT_KEY); } catch { /* no storage at all */ }
  }
}

export function applyAppearance(a: AppearanceSettings) {
  const now = ++turn;
  const root = document.documentElement;
  // réglages du pack de thème actif (#155) : --ts-<clé>, et accent du pack prioritaire
  const { vars: tsVars, effectiveAccent } = themeSettingsVars(a.theme_settings ?? {}, a.accent);
  // a copy put back by index.html may hold settings that are gone
  for (const name of Array.from(root.style)) if (name.startsWith("--ts-")) root.style.removeProperty(name);
  for (const [k, v] of Object.entries(tsVars)) root.style.setProperty(k, v);
  // #178 : taille du texte -> --text-scale sur <html> (consommée par `html { zoom: var(--text-scale) }`)
  root.style.setProperty("--text-scale", String(textScaleFactor(a.text_scale)));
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

  const theme = a.theme === "system"
    ? (window.matchMedia("(prefers-color-scheme: light)").matches ? "light" : "dark")
    : a.theme;
  const pack = theme !== "dark" && theme !== "light";
  // the pack sheet put back by index.html, shown until the fresh one is there
  const kept = document.getElementById("auris-kept-theme");
  if (kept) packText = { id: kept.dataset.pack ?? "", css: kept.textContent ?? "" };
  const meta = document.querySelector('meta[name="theme-color"]');

  const paint = (shown: string) => {
    // pack de thème : base sombre, le CSS du pack écrase les variables
    root.dataset.theme = shown === "light" ? "light" : "dark";
    applyAccent(root, effectiveAccent, shown === "light"); // the pack decides between light and dark (#900)
    const bg = getComputedStyle(root).getPropertyValue("--bg").trim();
    meta?.setAttribute("content", bg || (shown === "light" ? "#f5f5f5" : "#121212"));
  };
  const look = () => ({
    theme: root.dataset.theme,
    scheme: root.dataset.scheme,
    style: root.style.cssText,
    color: meta?.getAttribute("content"),
  });
  /** Keeps what is on screen, one look per preference of the system. */
  const remember = () => {
    if (pack && packText?.id !== theme) return keep(null);
    const shown = look();
    const looks = { dark: shown, light: shown };
    if (a.theme === "system") {
      // the other preference may be the one of the next visit
      const other = theme === "light" ? "dark" : "light";
      // without this, what has a transition would fade back from the other theme
      const still = document.createElement("style");
      still.textContent = "* { transition: none !important }";
      document.head.appendChild(still);
      paint(other);
      looks[other] = look();
      paint(theme);
      void root.offsetHeight; // settled before the transitions come back
      still.remove();
    }
    keep({ ...looks, pack: pack ? theme : "", css: pack ? packText?.css : "", body: document.body.style.cssText });
  };

  let link = document.getElementById("auris-theme-pack") as HTMLLinkElement | null;
  if (!pack) {
    link?.remove();
    kept?.remove();
    paint(theme);
    remember();
    return;
  }
  if (!link) {
    link = document.createElement("link");
    link.id = "auris-theme-pack";
    link.rel = "stylesheet";
    document.head.appendChild(link);
  }
  const sheet = link;
  // A new sheet is painted once it is there, not before: no flash of the default theme.
  const loaded = !!sheet.sheet;
  sheet.onload = () => {
    document.getElementById("auris-kept-theme")?.remove();
    paint(theme);
    fetch(sheet.href)
      .then((r) => (r.ok ? r.text() : Promise.reject(new Error(r.statusText))))
      .then((css) => {
        if (now !== turn) return;
        packText = { id: theme, css };
        remember();
      })
      .catch(() => { if (now === turn) keep(null); });
  };
  sheet.onerror = () => {
    // removed or unreachable: neither the sheet nor its copy stays
    sheet.remove();
    document.getElementById("auris-kept-theme")?.remove();
    packText = null;
    paint(theme);
    keep(null);
  };
  sheet.href = `/api/packs/theme/${encodeURIComponent(theme)}.css`;
  if (loaded) {
    paint(theme);
    remember();
  }
}
