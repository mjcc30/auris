import { describe, expect, it } from "vitest";
import { CF_VISIBLE, flowStyle, offsetOf, uniqueAlbums } from "./coverflow";

describe("coverflow", () => {
  it("offsetOf : distance signée au centre", () => {
    expect(offsetOf(3, 3)).toBe(0);
    expect(offsetOf(5, 3)).toBe(2);
    expect(offsetOf(1, 3)).toBe(-2);
  });

  it("flowStyle : le centre est plein et au premier plan", () => {
    const s = flowStyle(2, 2);
    expect(s.opacity).toBe(1);
    expect(s.zIndex).toBe(100);
    expect(s.transform).toContain("scale(1)");
    expect(s.transform).toContain("translateX(0px)");
  });

  it("flowStyle : les côtés se déplacent, rétrécissent et passent derrière", () => {
    const right = flowStyle(3, 2);
    expect(right.zIndex).toBe(99);
    expect(right.opacity).toBeLessThan(1);
    expect(right.transform).toContain("rotateY(-28deg)");
    const left = flowStyle(1, 2);
    expect(left.transform).toContain("rotateY(28deg)");
    expect(left.zIndex).toBe(99);
  });

  it("flowStyle : au-delà de la fenêtre visible, opacity 0", () => {
    const far = flowStyle(2 + CF_VISIBLE + 1, 2);
    expect(far.opacity).toBe(0);
    expect(far.zIndex).toBe(0);
  });

  it("uniqueAlbums : dédoublonne par album en gardant l'ordre récent", () => {
    const h = [
      { id: "t1", album: "A", title: "x", artist: "ar" },
      { id: "t2", album: "B", title: "y", artist: "ar" },
      { id: "t3", album: "A", title: "z", artist: "ar" },
      { id: "t4", album: "", title: "single", artist: "ar" },
    ];
    const out = uniqueAlbums(h);
    expect(out.map((a) => a.key)).toEqual(["A", "B", "single"]);
    expect(out[0].trackId).toBe("t1");
    expect(out[2].title).toBe("single");
  });
});
