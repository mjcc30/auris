// Where each page was left (#1058): its scroll and its choices, until the app is reloaded.

import { startTransition, useEffect, useLayoutEffect, useRef, useState, type Dispatch, type ReactNode, type SetStateAction } from "react";

const scrolls = new Map<string, number>();
const choices = new Map<string, unknown>();
/** Long lists: the first item on the screen, and the height above it. */
const screens = new Map<string, { first: number; above: number }>();

/** `useState` whose value is still there when the view comes back. */
export function useKept<T>(name: string, initial: T): [T, Dispatch<SetStateAction<T>>] {
  const [value, setValue] = useState<T>(() => (choices.has(name) ? choices.get(name) as T : initial));
  useEffect(() => { choices.set(name, value); }, [name, value]);
  return [value, setValue];
}

/** The next opening of `name` (a page or a choice) starts afresh. */
export function forgetPlace(name: string): void {
  scrolls.delete(name);
  choices.delete(name);
  screens.delete(name);
}

/** Puts the scroll where `page` was left, once its content is there (`ready`).
 * "" is a page always opened at its top; null, the scroll belongs to another component. */
export function usePlace(page: string | null, ready = true): void {
  useLayoutEffect(() => {
    const box = document.querySelector(".content");
    if (page === null || !box) return;
    box.scrollTop = (ready && scrolls.get(page)) || 0;
    if (!page || !ready) return;
    const save = () => { scrolls.set(page, box.scrollTop); };
    box.addEventListener("scroll", save, { passive: true });
    return () => box.removeEventListener("scroll", save);
  }, [page, ready]);
}

/** Items drawn at once: more than a screen. */
const FIRST_ITEMS = 120;

/** The first item whose bottom is below `top`. */
function firstBelow(items: HTMLCollection, top: number): number {
  let low = 0;
  let high = items.length - 1;
  while (low < high) {
    const mid = (low + high) >> 1;
    if (items[mid].getBoundingClientRect().bottom > top) high = mid;
    else low = mid + 1;
  }
  return low;
}

/** A list of thousands of items: the screen where `page` was left is drawn at
 * once, under a blank as high as what is above it; the rest just after, twice as
 * many each time: a step interrupted by the player (twice a second) starts again. */
export function LongList<T>({ page, items, className, children }: { page: string; items: T[]; className?: string; children: (item: T) => ReactNode }) {
  const list = useRef<HTMLDivElement>(null);
  const [count, setCount] = useState(items.length <= FIRST_ITEMS ? Infinity : FIRST_ITEMS);
  const whole = count === Infinity;
  useEffect(() => {
    if (!whole) startTransition(() => setCount(count * 2 < items.length ? count * 2 : Infinity));
  }, [count, whole, items.length]);
  useEffect(() => {
    const box = document.querySelector(".content");
    if (!whole || !box) return;
    const save = () => {
      const el = list.current;
      if (!el?.children.length) return;
      const first = firstBelow(el.children, box.getBoundingClientRect().top);
      const gap = parseFloat(getComputedStyle(el).rowGap) || 0;
      const above = el.children[first].getBoundingClientRect().top - el.getBoundingClientRect().top - gap;
      screens.set(page, { first, above });
    };
    box.addEventListener("scroll", save, { passive: true });
    return () => box.removeEventListener("scroll", save);
  }, [page, whole]);
  const left = whole ? undefined : screens.get(page);
  const { first, above } = left && left.first < items.length ? left : { first: 0, above: 0 };
  return (
    <div ref={list} className={className}>
      {first > 0 && <div style={{ height: above, gridColumn: "1 / -1" }} />}
      {(whole ? items : items.slice(first, first + count)).map(children)}
    </div>
  );
}
