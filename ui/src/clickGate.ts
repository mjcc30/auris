// #832 : arbitrage simple clic / double-clic d'une ligne de titre.
// Pour un double-clic le navigateur envoie click, click, dblclick : l'action
// du simple clic est donc différée de `delayMs` et annulée si un second clic
// ou le dblclick arrive avant. Sans cela, le simple clic écrasait la file
// avant que le double-clic n'ajoute le titre (mesuré : queue_len=1).
// Module pur (aucun import runtime) : testable sous node.

export interface ClickGate {
  /** Programme l'action du simple clic (remplace toute action en attente). */
  schedule: (fn: () => void) => void;
  /** Annule l'action en attente et exécute celle du double-clic. */
  doubleClick: (fn: () => void) => void;
  /** Abandonne l'action du simple clic en attente (démontage, par ex.). */
  cancel: () => void;
}

/**
 * Délai d'arbitrage : au-delà, un clic est traité comme un simple clic.
 * Compromis (#832) : 500 ms, aligné sur le délai double-clic de l'OS,
 * tolère un double-clic lent (clics espacés jusqu'à ~500 ms) au prix
 * d'une latence de 500 ms sur le simple clic ; en deçà, deux clics
 * rapprochés annuleraient le premier (double « lire à partir de »).
 */
export const CLICK_GATE_MS = 500;

export function createClickGate(delayMs: number = CLICK_GATE_MS): ClickGate {
  let timer: ReturnType<typeof setTimeout> | null = null;
  const cancel = () => {
    if (timer !== null) {
      clearTimeout(timer);
      timer = null;
    }
  };
  return {
    schedule(fn) {
      cancel();
      timer = setTimeout(() => {
        timer = null;
        fn();
      }, delayMs);
    },
    doubleClick(fn) {
      cancel();
      fn();
    },
    cancel,
  };
}
