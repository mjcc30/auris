// #178 — réglage « Taille du texte » (Réglages → Accessibilité, parité Nova) :
// niveaux de Petit à Plus grand, appliqués via la variable CSS `--text-scale`
// posée sur <html> (voir applyAppearance dans App.tsx, consommée par
// `html { zoom: var(--text-scale) }` dans styles.css).

export const TEXT_SCALE_LEVELS = ["small", "default", "large", "xlarge"] as const;

export type TextScale = (typeof TEXT_SCALE_LEVELS)[number];

/** Facteur de zoom CSS associé à chaque niveau. */
export const TEXT_SCALE_FACTORS: Record<TextScale, number> = {
  small: 0.9,
  default: 1,
  large: 1.15,
  xlarge: 1.3,
};

/** Libellés affichés dans le sélecteur (passés à t() côté composant). */
export const TEXT_SCALE_LABELS: Record<TextScale, string> = {
  small: "Petit",
  default: "Par défaut",
  large: "Grand",
  xlarge: "Plus grand",
};

export function isTextScale(v: string): v is TextScale {
  return (TEXT_SCALE_LEVELS as readonly string[]).includes(v);
}

/** Facteur pour une valeur inconnue/absente : 1 (taille par défaut). */
export function textScaleFactor(v: string | null | undefined): number {
  return v != null && isTextScale(v) ? TEXT_SCALE_FACTORS[v] : 1;
}
