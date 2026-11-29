import { describe, expect, it } from "vitest";

import { kindIconName, kindLabel } from "./sources";

describe("kindIconName", () => {
  it("mappe les kinds connus vers une icône", () => {
    expect(kindIconName("usb")).toBe("usb");
    expect(kindIconName("smb")).toBe("server");
    expect(kindIconName("upnp")).toBe("server");
    expect(kindIconName("radio")).toBe("radio");
    expect(kindIconName("qobuz")).toBe("note");
    expect(kindIconName("youtube")).toBe("play");
  });

  it("retombe sur « folder » pour un kind inconnu", () => {
    expect(kindIconName("inconnu")).toBe("folder");
    expect(kindIconName("")).toBe("folder");
  });
});

describe("kindLabel", () => {
  it("libelle les kinds connus", () => {
    expect(kindLabel("smb")).toBe("SMB · CIFS");
    expect(kindLabel("usb")).toBe("USB");
  });

  it("retombe sur « Dossier local » sinon", () => {
    expect(kindLabel("local")).toBe("Dossier local");
    expect(kindLabel("kind_inconnu")).toBe("Dossier local");
  });
});
