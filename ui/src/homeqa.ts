// #439 — quick actions épinglées sur l'Accueil (3 max, façon Nova) :
// encodage `kind:id` (`source:<id>` | `radio:<id>` | `folder:<src-uri>`),
// persistance côté settings dans `home.quick_actions` (PUT /api/settings).

export const QA_HOME_MAX = 3;

export type QuickActionKind = "source" | "radio" | "folder";

export function qaEncode(kind: QuickActionKind, id: string): string {
  return `${kind}:${id}`;
}

export function qaDecode(qa: string): { kind: QuickActionKind; id: string } | null {
  const i = qa.indexOf(":");
  if (i <= 0) return null;
  const kind = qa.slice(0, i);
  const id = qa.slice(i + 1);
  if ((kind !== "source" && kind !== "radio" && kind !== "folder") || !id) return null;
  return { kind: kind as QuickActionKind, id };
}

/** Bascule une action rapide : retire si présente, ajoute sinon (3 max). */
export function qaToggle(list: string[], qa: string): { list: string[]; added: boolean; full: boolean } {
  if (list.includes(qa)) return { list: list.filter((x) => x !== qa), added: false, full: false };
  if (list.length >= QA_HOME_MAX) return { list, added: false, full: true };
  return { list: [...list, qa], added: true, full: false };
}
