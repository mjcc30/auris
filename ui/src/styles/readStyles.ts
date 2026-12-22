import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

// Test helper (#899): the stylesheet as the browser gets it, i.e. the files
// imported by styles.css, concatenated in cascade order.

const read = (rel: string) => readFileSync(fileURLToPath(new URL(`../${rel}`, import.meta.url)), "utf-8");

/** Paths imported by styles.css, in cascade order, relative to ui/src. */
export function styleImports(): string[] {
  return [...read("styles.css").matchAll(/@import "([^"]+)";/g)].map((m) => m[1]);
}

/** Every rule of the app stylesheet, in cascade order. */
export function readStyles(): string {
  return styleImports().map(read).join("");
}
