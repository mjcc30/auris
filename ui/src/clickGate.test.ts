// #832 : arbitrage simple clic / double-clic d'une ligne de titre.
// Le navigateur envoie click, click, dblclick pour un double-clic : sans
// arbitrage, l'action du simple clic écrase la file avant que le double-clic
// n'ajoute le titre (mesuré : queue_len=1).

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { createClickGate, CLICK_GATE_MS } from "./clickGate";

describe("createClickGate (#832)", () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it("simple clic : l'action est différée puis exécutée une fois", () => {
    const gate = createClickGate(250);
    const single = vi.fn();
    gate.schedule(single);
    expect(single).not.toHaveBeenCalled();
    vi.advanceTimersByTime(249);
    expect(single).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1);
    expect(single).toHaveBeenCalledTimes(1);
  });

  it("double-clic (click, click, dblclick) : seule l'action double s'exécute", () => {
    const gate = createClickGate(250);
    const single = vi.fn();
    const dbl = vi.fn();
    gate.schedule(single); // 1er click
    gate.schedule(single); // 2e click
    gate.doubleClick(dbl); // dblclick
    vi.advanceTimersByTime(1000);
    expect(single).not.toHaveBeenCalled();
    expect(dbl).toHaveBeenCalledTimes(1);
  });

  it("click puis dblclick sans second click : l'action simple est annulée", () => {
    const gate = createClickGate(250);
    const single = vi.fn();
    const dbl = vi.fn();
    gate.schedule(single);
    vi.advanceTimersByTime(100);
    gate.doubleClick(dbl);
    vi.advanceTimersByTime(1000);
    expect(single).not.toHaveBeenCalled();
    expect(dbl).toHaveBeenCalledTimes(1);
  });

  it("deux simples clics espacés au-delà du délai exécutent chacun leur action", () => {
    // Compromis documenté dans clickGate.ts : en deçà de CLICK_GATE_MS entre
    // deux clics, le premier est annulé (traité comme un double-clic lent).
    const gate = createClickGate();
    const a = vi.fn();
    const b = vi.fn();
    gate.schedule(a);
    vi.advanceTimersByTime(CLICK_GATE_MS + 100);
    gate.schedule(b);
    vi.advanceTimersByTime(CLICK_GATE_MS + 100);
    expect(a).toHaveBeenCalledTimes(1);
    expect(b).toHaveBeenCalledTimes(1);
  });

  it("frontière (#832) : clic t=0, clic t=300, dblclick t=320 — le simple clic ne part jamais", () => {
    // Rouge avec CLICK_GATE_MS = 250 (le 1er clic part à t=250, avant le
    // dblclick), vert avec 500 : un double-clic aux clics espacés de 300 ms
    // doit rester un double-clic.
    const gate = createClickGate();
    const single = vi.fn();
    const dbl = vi.fn();
    gate.schedule(single); // clic t=0
    vi.advanceTimersByTime(300);
    gate.schedule(single); // clic t=300
    vi.advanceTimersByTime(20);
    gate.doubleClick(dbl); // dblclick t=320
    vi.advanceTimersByTime(1000);
    expect(single).not.toHaveBeenCalled();
    expect(dbl).toHaveBeenCalledTimes(1);
  });

  it("un nouveau clic remplace l'action simple en attente", () => {
    const gate = createClickGate(250);
    const a = vi.fn();
    const b = vi.fn();
    gate.schedule(a);
    vi.advanceTimersByTime(100);
    gate.schedule(b);
    vi.advanceTimersByTime(250);
    expect(a).not.toHaveBeenCalled();
    expect(b).toHaveBeenCalledTimes(1);
  });

  it("cancel abandonne l'action en attente", () => {
    const gate = createClickGate(250);
    const single = vi.fn();
    gate.schedule(single);
    gate.cancel();
    vi.advanceTimersByTime(1000);
    expect(single).not.toHaveBeenCalled();
  });

  it("doubleClick sans action en attente s'exécute immédiatement", () => {
    const gate = createClickGate(250);
    const dbl = vi.fn();
    gate.doubleClick(dbl);
    expect(dbl).toHaveBeenCalledTimes(1);
  });
});
