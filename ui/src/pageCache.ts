// The memory of the pages already seen (#1058): a page shows at once what is in
// memory, whatever its age, and asks again in the background when it is too old.

import { useCallback, useEffect, useState } from "react";
import type { Say } from "./components/Toast";

/** Answers kept; past it, the least recently used leaves. */
export const MAX_ENTRIES = 50;

const memory = new Map<string, { at: number; data: unknown }>(); // least recently used first
const inflight = new Map<string, Promise<unknown>>();
const watchers = new Map<string, Set<() => void>>();

/** What is in memory under `key`, whatever its age. */
export function peek<T>(key: string): T | null {
  const entry = memory.get(key);
  if (!entry) return null;
  memory.delete(key);
  memory.set(key, entry);
  return entry.data as T;
}

/** Same JSON value. Stops at the first difference, unlike comparing two texts. */
export function same(a: unknown, b: unknown): boolean {
  if (a === b) return true;
  if (typeof a !== "object" || typeof b !== "object" || !a || !b || Array.isArray(a) !== Array.isArray(b)) return false;
  const keys = Object.keys(a);
  return keys.length === Object.keys(b).length
    && keys.every((k) => same((a as Record<string, unknown>)[k], (b as Record<string, unknown>)[k]));
}

/** Puts an answer in memory. The same answer keeps the object already drawn: nothing is drawn again. */
export function remember<T>(key: string, data: T): T {
  const before = memory.get(key);
  const kept = before && same(before.data, data) ? before.data as T : data;
  inflight.delete(key); // a request sent earlier must not write over it
  memory.delete(key);
  memory.set(key, { at: Date.now(), data: kept });
  if (memory.size > MAX_ENTRIES) memory.delete(memory.keys().next().value!);
  if (kept !== before?.data) notify(key);
  return kept;
}

function notify(key: string): void {
  watchers.get(key)?.forEach((reload) => reload());
}

/** The answer in memory if it is younger than `ttlMs`, else a request, shared by its callers. */
export function cached<T>(key: string, ttlMs: number, fn: () => Promise<T>): Promise<T> {
  const entry = memory.get(key);
  if (entry && Date.now() - entry.at < ttlMs) return Promise.resolve(peek<T>(key)!);
  const asked = inflight.get(key);
  if (asked) return asked as Promise<T>;
  const p: Promise<T> = fn().then(
    // Busted while it was on its way: this answer may be older than the change.
    (d) => (inflight.get(key) === p ? remember(key, d) : cached(key, ttlMs, fn)),
    (e) => {
      if (inflight.get(key) === p) inflight.delete(key);
      throw e;
    },
  );
  inflight.set(key, p);
  return p;
}

/** Forgets the entries whose key starts with one of the prefixes; an open page asks again. */
export function bustCache(...prefixes: string[]): void {
  for (const key of new Set([...memory.keys(), ...inflight.keys(), ...watchers.keys()])) {
    if (!prefixes.some((p) => key.startsWith(p))) continue;
    memory.delete(key);
    inflight.delete(key);
    notify(key);
  }
}

/** Forgets everything: another user, language or library. Open pages do not ask again. */
export function clearCache(): void {
  memory.clear();
  inflight.clear();
}

/** A request whose answer is kept in memory under `key`. */
export type Query<A extends unknown[], T> = ((...args: A) => Promise<T>) & { key: (...args: A) => string };

/** `changed` is told when an answer is not the one in memory, to forget what was made from the old
 * one. Not after a bust: whoever made the change has already forgotten it. */
export function query<A extends unknown[], T>(key: (...args: A) => string, ttlMs: number | ((...args: A) => number), load: (...args: A) => Promise<T>, changed?: (before: T, now: T) => void): Query<A, T> {
  const ask = async (...args: A): Promise<T> => {
    const now = await load(...args);
    const before = changed && peek<T>(key(...args));
    if (before && !same(before, now)) changed(before, now);
    return now;
  };
  return Object.assign(
    (...args: A) => cached(key(...args), typeof ttlMs === "number" ? ttlMs : ttlMs(...args), () => ask(...args)),
    { key },
  );
}

type Shown<T> = { key: string | null; data: T | null; error: string | null };

/** The answer of `q` for a page: from memory at the first drawing, then refreshed.
 * `q` null asks nothing. `error` can come with `data`: what is shown stays. */
export function useCached<A extends unknown[], T>(q: Query<A, T> | null, ...args: A): Omit<Shown<T>, "key"> & { reload: () => void } {
  const key = q ? q.key(...args) : null;
  const first = (): Shown<T> => ({ key, data: key === null ? null : peek<T>(key), error: null });
  const [state, setState] = useState(first);
  let shown = state;
  if (state.key !== key) setState(shown = first());
  const reload = useCallback(() => {
    q?.(...args).then(
      (data) => setState((s) => (s.key !== key || (s.data === data && !s.error) ? s : { key, data, error: null })),
      (e: unknown) => setState((s) => (s.key !== key ? s : { ...s, error: e instanceof Error ? e.message : String(e) })),
    );
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);
  useEffect(() => {
    if (key === null) return;
    reload();
    const set = watchers.get(key) ?? new Set();
    watchers.set(key, set.add(reload));
    return () => {
      set.delete(reload);
      if (!set.size && watchers.get(key) === set) watchers.delete(key);
    };
  }, [key, reload]);
  return { data: shown.data, error: shown.error, reload };
}

/** Says the first error of a page among those that have nothing to show. */
export function useSayError(say: Say, ...results: { data: unknown; error: string | null }[]): void {
  const error = results.find((r) => r.error && r.data === null)?.error;
  useEffect(() => { if (error) say(error, "error"); }, [say, error]);
}

const idle = () => new Promise<void>((done) => {
  if (typeof requestIdleCallback === "function") requestIdleCallback(() => done());
  else setTimeout(done, 200); // Safari
});

/** Loads pages in the background, one after the other, each once nothing else is being asked. */
export async function preload(pages: (() => Promise<unknown>)[]): Promise<void> {
  for (const load of pages) {
    await Promise.allSettled(inflight.values());
    await idle();
    if ((navigator as { connection?: { saveData?: boolean } }).connection?.saveData) return;
    await load();
  }
}
