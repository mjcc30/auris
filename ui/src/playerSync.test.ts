import { beforeEach, describe, expect, it } from "vitest";

import type { PlayerState } from "./apiPlayer";
import { OPTIMISTIC_MAX_MS, PlayerSync } from "./playerSync";

const server = (over: Partial<PlayerState> = {}) =>
  ({ status: "playing", position_secs: 12, volume: 80, muted: false, ...over }) as PlayerState;

describe("PlayerSync (#923)", () => {
  let shown: PlayerState | null;
  let now: number;
  let sync: PlayerSync;
  beforeEach(() => {
    shown = null;
    now = 0;
    sync = new PlayerSync((s) => { shown = s; }, () => now);
    sync.onEvent(server());
  });

  it.each<Partial<PlayerState>>([{ muted: true }, { volume: 85 }, { status: "paused" }, { position_secs: 22 }])(
    "a state read before the command does not revert %o", (patch) => {
      const oldRead = sync.startRead();
      const settle = sync.optimistic(patch);
      oldRead(server());
      expect(sync.current).toMatchObject(patch);
      settle(true);
      sync.startRead()(server(patch));
      expect(shown).toEqual(server(patch));
    });

  it("a read started before the command is ignored after the read that confirmed it", () => {
    const oldRead = sync.startRead();
    sync.optimistic({ muted: true })(true);
    sync.startRead()(server({ muted: true }));
    oldRead(server());
    expect(shown).toMatchObject({ muted: true });
  });

  it("a read started before the answer does not confirm the command", () => {
    const settle = sync.optimistic({ muted: true });
    const read = sync.startRead();
    settle(true);
    read(server());
    expect(shown).toMatchObject({ muted: true });
  });

  it("an event received before the confirmation updates the other fields only", () => {
    sync.optimistic({ volume: 85 });
    sync.onEvent(server({ position_secs: 13 }));
    expect(shown).toMatchObject({ volume: 85, position_secs: 13 });
  });

  it("a read does not undo an event received since it started", () => {
    // the engine answers a seek before applying it, then publishes the new position
    sync.optimistic({ position_secs: 22 })(true);
    const read = sync.startRead();
    sync.onEvent(server({ position_secs: 22 }));
    read(server());
    expect(shown).toMatchObject({ position_secs: 22 });
    sync.onEvent(server({ position_secs: 40 })); // the command is confirmed: the server drives again
    expect(shown).toMatchObject({ position_secs: 40 });
  });

  it("a newer server state replaces the optimistic value", () => {
    sync.optimistic({ volume: 85 })(true);
    sync.startRead()(server({ volume: 30 })); // another client changed it meanwhile
    expect(shown).toMatchObject({ volume: 30 });
    sync.onEvent(server({ volume: 40 }));
    expect(shown).toMatchObject({ volume: 40 });
  });

  it("a refused command ends on the server's value", () => {
    sync.optimistic({ volume: 85 })(false);
    expect(shown).toEqual(server());
  });

  it("a refused command leaves the other pending ones in place", () => {
    sync.optimistic({ muted: true });
    sync.optimistic({ volume: 85 })(false);
    expect(shown).toMatchObject({ muted: true, volume: 80 });
  });

  it("a command that never gets an answer gives way to the server", () => {
    sync.optimistic({ volume: 85 });
    now = OPTIMISTIC_MAX_MS;
    sync.onEvent(server());
    expect(shown).toMatchObject({ volume: 80 });
  });

  it("chained shortcuts start from the last optimistic value, synchronously", () => {
    sync.optimistic({ volume: 85 });
    sync.optimistic({ volume: sync.current!.volume + 5 });
    expect(sync.current).toMatchObject({ volume: 90 });
  });

  it("stays empty until the server has answered once", () => {
    const empty = new PlayerSync(() => {});
    empty.optimistic({ volume: 85 });
    expect(empty.current).toBeNull();
  });
});
