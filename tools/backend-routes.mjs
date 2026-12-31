// backend-routes.mjs — the routes auris-web declares, read from every production
// source file of the crate (#621): a route moved out of lib.rs stays visible.
// Shared by tools/check-mock-routes.mjs and ui/e2e/record-mock.mjs.

import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const SRC = fileURLToPath(new URL("../crates/auris-web/src/", import.meta.url));

/** Index just after the bracket that closes the one at `open` (strings skipped). */
function closing(code, open) {
  const token = /"(?:\\.|[^"\\])*"|[([{]|[)\]}]/gs;
  token.lastIndex = open;
  let depth = 0;
  for (let m; (m = token.exec(code)); ) {
    if ("([{".includes(m[0])) depth++;
    else if (")]}".includes(m[0]) && --depth === 0) return token.lastIndex;
  }
  return code.length;
}

/** Rust source without comments, raw strings, char literals and inline test modules. */
function production(source) {
  let code = source.replace(
    /\bb?r(#*)".*?"\1|"(?:\\.|[^"\\])*"|'(?:\\[^']+|\\'|[^'\\])'|\/\/[^\n]*|\/\*.*?\*\//gsu,
    (m) => (m[0] === '"' ? m : m[0] === "/" ? " " : '""'),
  );
  for (let m; (m = /#\[cfg\(test\)\]\s*mod \w+ \{/.exec(code)); ) {
    code = code.slice(0, m.index) + code.slice(closing(code, m.index + m[0].length - 1));
  }
  return code;
}

/** Routes declared in one Rust source: [{ method, path }], chained methods included. */
export function backendRoutes(source) {
  const code = production(source);
  const routes = [];
  for (const m of code.matchAll(/\.route\(\s*"([^"]+)"\s*,/g)) {
    const handlers = code.slice(m.index + m[0].length, closing(code, m.index + ".route".length));
    const verb = /\b(get|post|put|delete|patch)\s*\(/g;
    const before = routes.length;
    for (let v; (v = verb.exec(handlers)); ) {
      routes.push({ method: v[1].toUpperCase(), path: m[1] });
      // skip the handler: a closure can call `.get()` itself
      verb.lastIndex = closing(handlers, verb.lastIndex - 1);
    }
    if (routes.length === before) throw new Error(`backend-routes: no method read for ${m[1]}`);
  }
  return routes;
}

/** Routes of the whole crate, its test files left out. */
export function readBackendRoutes() {
  return readdirSync(SRC, { recursive: true })
    .filter((f) => f.endsWith(".rs") && !/(^|[\\/])tests([\\/]|\.rs$)/.test(f))
    .sort()
    .flatMap((f) => backendRoutes(readFileSync(join(SRC, f), "utf8")));
}
