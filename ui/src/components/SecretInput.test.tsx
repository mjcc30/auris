// #590 — SecretInput: masked secret fields never expose the stored value,
// show a "saved" placeholder when set, and expose a Remove button only when set.

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import { SecretInput } from "./SecretInput";

describe("SecretInput (#590)", () => {
  it("renders an empty password input without Remove button when unset", () => {
    const html = renderToStaticMarkup(
      <SecretInput value="" placeholder="user token" onSave={() => {}} />,
    );
    expect(html).toContain('type="password"');
    expect(html).toContain('placeholder="user token"');
    expect(html).toContain('value=""');
    expect(html).not.toContain("Retirer");
  });

  it("shows the saved placeholder and Remove button without echoing the secret when set", () => {
    const html = renderToStaticMarkup(
      <SecretInput value="********" placeholder="user token" ariaLabel="ListenBrainz token" onSave={() => {}} />,
    );
    expect(html).toContain('type="password"');
    expect(html).toContain('aria-label="ListenBrainz token"');
    expect(html).toContain('placeholder="user token (enregistré)"');
    expect(html).toContain('value=""');
    expect(html).not.toContain("********");
    expect(html).toContain("Retirer");
  });

  it("treats null and whitespace-only values as unset", () => {
    for (const val of [null, undefined, "   "]) {
      const html = renderToStaticMarkup(
        <SecretInput value={val} placeholder="token" onSave={() => {}} />,
      );
      expect(html).toContain('placeholder="token"');
      expect(html).not.toContain("Retirer");
    }
  });
});
