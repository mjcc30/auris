// #1087 — body of GET /api/music-apps for the e2e mock, same contract as
// crates/auris-core/src/music_apps.rs. A test says the MPD port is taken with
// POST /api/__test/music-apps {mpd_error}.

export const NETWORK_DEFAULT = Object.freeze({ hostname: null, dlna_renderer: true, subsonic_server: true, mpd_server: true });

export function musicAppsBody(network, mpdError) {
  const on = network.mpd_server !== false;
  return {
    lan_address: "192.0.2.10",
    web_port: 3000,
    mpd: { port: 6600, listening: on && !mpdError, error: on ? mpdError : null },
  };
}
