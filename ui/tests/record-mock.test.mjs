// Tests unitaires (node:test) des fonctions pures de e2e/record-mock.mjs (#480) :
// échantillonnage des {param}, nommage des
// fichiers d'enregistrement, détection des routes binaires.
// Lancés par `npm run test:scripts`.

import { test } from "node:test";
import assert from "node:assert/strict";

import {
  samplePath,
  recordFileName,
  routeKey,
  isBinaryPath,
  EXTRA_GETS,
} from "../e2e/record-mock.mjs";

test("samplePath remplace les {param} par les id du contexte", () => {
  const ctx = { albumId: "sa1", trackId: "s2", playlistId: "p1", sourceId: "mock-local" };
  assert.equal(samplePath("/api/library/albums/{id}", ctx), "/api/library/albums/sa1");
  assert.equal(samplePath("/api/library/cover/{track_id}", ctx), "/api/library/cover/s2");
  assert.equal(samplePath("/api/playlists/{playlist_id}/tracks", ctx), "/api/playlists/p1/tracks");
  assert.equal(samplePath("/api/sources/{source_id}/scan", ctx), "/api/sources/mock-local/scan");
  assert.equal(samplePath("/api/packs/theme/{id}", ctx), "/api/packs/theme/dark");
  assert.equal(samplePath("/api/state", ctx), "/api/state");
  // repli x1 sans contexte
  assert.equal(samplePath("/api/library/albums/{id}", {}), "/api/library/albums/x1");
});

test("recordFileName / routeKey sont stables et sans collision method", () => {
  assert.equal(recordFileName("GET", "/api/state"), "GET_api_state.json");
  assert.equal(recordFileName("GET", "/api/library/search?q=metallica"), "GET_api_library_search_q_metallica.json");
  assert.notEqual(recordFileName("GET", "/api/x"), recordFileName("POST", "/api/x"));
  assert.equal(routeKey("GET", "/api/state"), "GET /api/state");
});

test("isBinaryPath exclut pochettes, logs et backup du recording", () => {
  assert.equal(isBinaryPath("/api/library/cover/t1"), true);
  assert.equal(isBinaryPath("/api/library/album_image/sa1"), true);
  assert.equal(isBinaryPath("/api/system/logs"), true);
  assert.equal(isBinaryPath("/api/settings/backup"), true);
  assert.equal(isBinaryPath("/api/state"), false);
  assert.equal(isBinaryPath("/api/library/search?q=cover"), false);
});

test("EXTRA_GETS couvre la recherche démo (metallica, donna, vide)", () => {
  assert.ok(EXTRA_GETS.some((p) => p.includes("q=metallica")));
  assert.ok(EXTRA_GETS.some((p) => p.endsWith("q=")));
});
