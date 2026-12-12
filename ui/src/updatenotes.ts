// #496 — parseur pur des notes de release GitHub (changelog en markdown light)
// pour la modale « Avis de mise à jour » : produit des blocs structurés
// (titres / puces / paragraphes), jamais de HTML injecté.

export type NotesBlock =
  | { kind: "heading"; text: string }
  | { kind: "bullet"; text: string }
  | { kind: "paragraph"; text: string };

/** Nettoie le markdown inline d'une ligne : `[texte](url)` -> texte, `**gras**`
 *  et `code` perdent leurs marqueurs, « in https://… » final des notes auto
 *  GitHub est supprimé. Les `_` des identifiants (ex. `move_source_to`) sont
 *  conservés. */
export function cleanInline(s: string): string {
  return s
    .replace(/\[([^\]]+)\]\([^)]*\)/g, "$1")
    .replace(/\*\*/g, "")
    .replace(/`/g, "")
    .replace(/\s+in https?:\/\/\S+/g, "")
    .trim();
}

/** Parse des notes de release en blocs. Ignore la ligne interne `commit:`
 *  des labels nightly (déjà filtrée côté serveur) et la ligne
 *  « **Full Changelog**: … » des notes auto-générées par GitHub. */
export function parseReleaseNotes(notes: string): NotesBlock[] {
  const blocks: NotesBlock[] = [];
  let para: string[] = [];
  const flush = () => {
    if (para.length) {
      blocks.push({ kind: "paragraph", text: cleanInline(para.join(" ")) });
      para = [];
    }
  };
  for (const raw of notes.split("\n")) {
    const line = raw.endsWith("\r") ? raw.slice(0, -1) : raw;
    const s = line.trim();
    if (!s) {
      flush();
      continue;
    }
    if (/^commit:/i.test(s)) continue;
    if (/^#{1,6}\s/.test(s)) {
      flush();
      blocks.push({ kind: "heading", text: cleanInline(s.replace(/^#+\s*/, "")) });
      continue;
    }
    if (/^[-*+](?:\s+|$)/.test(s)) {
      flush();
      blocks.push({ kind: "bullet", text: cleanInline(s.replace(/^[-*+]\s*/, "")) });
      continue;
    }
    if (/^\*\*Full Changelog\*\*/i.test(s)) continue;
    para.push(s);
  }
  flush();
  return blocks.filter((b) => b.text.length > 0);
}

/** Date de publication ISO 8601 -> « JJ/MM/AAAA » dans la locale du navigateur
 *  (locale/timeZone injectables pour les tests). Chaîne vide si invalide. */
export function formatReleaseDate(iso: string, opts?: { locale?: string; timeZone?: string }): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return "";
  return d.toLocaleDateString(opts?.locale, {
    day: "2-digit",
    month: "2-digit",
    year: "numeric",
    timeZone: opts?.timeZone,
  });
}
