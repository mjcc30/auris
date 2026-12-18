// #788 — one Flow toggle, identical on Home and in the Queue: off it starts the
// Flow, on it stops it. Rendered via react-dom/server (static markup).

import { renderToStaticMarkup } from "react-dom/server";

import { describe, expect, it } from "vitest";

import { FlowButton } from "./FlowButton";

const render = (active: boolean) => renderToStaticMarkup(<FlowButton active={active} onStop={() => {}} />);

describe("FlowButton (#788)", () => {
  it("off: ghost button, not pressed, offers to start the Flow", () => {
    const html = render(false);
    expect(html).toMatch(/class="btn ghost sm"/);
    expect(html).toContain('aria-pressed="false"');
    expect(html).toContain("Flow");
    expect(html).not.toContain("Arrêter le Flow");
  });

  it("on: same button in active state, pressed, offers to stop the Flow", () => {
    const html = render(true);
    expect(html).toMatch(/class="btn ghost sm active"/);
    expect(html).toContain('aria-pressed="true"');
    expect(html).toContain("Arrêter le Flow");
  });
});
