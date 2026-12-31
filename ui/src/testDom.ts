// Test helper. The repository has no DOM library: just enough DOM for react-dom
// to mount a component in node; a click calls the React handler of the node.

import { vi } from "vitest";

export class El {
  childNodes: El[] = [];
  parentNode: El | null = null;
  style = { setProperty() {} };
  attributes: Record<string, string> = {};
  constructor(readonly nodeType: number, readonly nodeName: string, public nodeValue = "") {}
  get tagName() { return this.nodeName; }
  get ownerDocument() { return doc; }
  get namespaceURI() { return "http://www.w3.org/1999/xhtml"; }
  get textContent(): string { return this.nodeType === 3 ? this.nodeValue : this.childNodes.map((c) => c.textContent).join(""); }
  set textContent(v: string) { this.childNodes = v ? [new El(3, "#text", v)] : []; }
  /** Read by React when it mounts a `<select>`. */
  get options() { return this.childNodes.filter((c) => c.nodeName === "OPTION"); }
  appendChild(c: El) { return this.insertBefore(c, null); }
  insertBefore(c: El, ref: El | null) {
    c.parentNode?.removeChild(c);
    this.childNodes.splice(ref ? this.childNodes.indexOf(ref) : this.childNodes.length, 0, c);
    c.parentNode = this;
    return c;
  }
  removeChild(c: El) {
    this.childNodes.splice(this.childNodes.indexOf(c), 1);
    c.parentNode = null;
    return c;
  }
  setAttribute(name: string, value: unknown) { this.attributes[name] = String(value); }
  removeAttribute(name: string) { delete this.attributes[name]; }
  addEventListener() {}
  removeEventListener() {}
  querySelector() { return null; }
}

const doc = Object.assign(new El(9, "#document"), {
  activeElement: null,
  createElement: (name: string) => new El(1, name.toUpperCase()),
  createElementNS: (_ns: string, name: string) => new El(1, name),
  createTextNode: (text: string) => new El(3, "#text", text),
});

export const all = (el: El): El[] => [el, ...el.childNodes.flatMap(all)];

export const propsOf = (el: El) =>
  Object.entries(el).find(([k]) => k.startsWith("__reactProps$"))?.[1] as { className?: string; onClick?: () => void } | undefined;

/** Sets the globals react-dom needs, then loads it. Undone by `vi.unstubAllGlobals()`. */
export async function installDom(windowExtra: object = {}) {
  vi.stubGlobal("window", { document: doc, HTMLIFrameElement: class {}, addEventListener() {}, removeEventListener() {}, setTimeout, clearTimeout, ...windowExtra });
  vi.stubGlobal("document", doc);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  return (await import("react-dom/client")).createRoot;
}

/** A detached container to mount in. */
export const host = () => new El(1, "DIV");
