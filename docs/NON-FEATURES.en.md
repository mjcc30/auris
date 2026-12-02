# Deliberate non-features — what Auris will not do, and why

Auris is a **local, open** (AGPL v3) audiophile player. Some features common
in connected audio are deliberately absent. This page documents these
choices, their reasons, and the open alternatives where they exist.

> Guiding principle: **no DRM, no proprietary-licensed API,
> no mandatory cloud dependency**. Anything that can be done 100 % locally
> and openly is preferred; the rest is documented here rather than promised.

## Summary table

| Feature | Why Auris doesn't do it | Alternative / ticket |
|---|---|---|
| Roon Ready / RAAT | The RAAT protocol is closed (Roon Labs license). Incompatible with AGPL and the local-first philosophy. | Open network playback: AirPlay 2 + Chromecast + DLNA in progress (#28). |
| HQPlayer NAA (Network Audio Adapter) | NAA is a proprietary binary distributed by Signalyst. | Open equivalent: output to a third-party DLNA/UPnP renderer, or the browser "play here" mode (done). |
| MQA (TIDAL Masters) | MQA is a proprietary licensed codec; "full" decoding requires an MQA-certified DAC. | 24-bit Hi-Res FLAC, identical perceived quality, no license. TIDAL Hi-Res FLAC via the community API: #25. |
| Built-in Alexa / Google Assistant | Voice assistants = proprietary cloud, always-on microphones, personal data sent to third parties (GDPR). | Local controls: open REST + WebSocket API, mobile app or IR/GPIO remote planned (#43). |
| Offline playback of Qobuz/TIDAL/Spotify catalogs | The DRM of these services legally forbids local storage. No open software can do it. | Your own local library (DRM-free purchased files, ripped CDs) + personal-account services played in streaming. |
| Multi-user with accounts | A local home player has no account model; authentication adds an unnecessary attack surface. | Single local profile; multi-user with optional token studied for v1.0 (#97). |
| Video / karaoke | Auris is an **audio** player; video is out of scope (no video decoder, no TV UI). | HDMI audio-only output planned (#42); video belongs to dedicated players. |
| AI-assisted semantic super search (Volumio Premium) | Sending queries to a cloud LLM = privacy + dependency. | Local full-text search + facets (genres, decades) done; local multi-source search under study. |
| Automatic cloud backup of the config | Cloud backup = a copy of the config on third-party servers. | Local export/import of the library and settings (ZIP) done. |
| Dedicated native iOS/Android app | The responsive web UI + native API cover the need; a native app doubles maintenance cost. | Installable PWA planned for v1.0 (#95). |

## Details and nuances

### Roon Ready / RAAT — no, licensing

RAAT (Roon Advanced Audio Transport) is the proprietary protocol that makes
Roon strong. It is neither open nor free, and implementing it in an
AGPL project would create a license conflict. Auris bets on **open**
protocols: AirPlay 2, Chromecast (Cast), DLNA/UPnP (#28), and open synchronized
multiroom à la Snapcast (#23, #94). An Auris device remains usable as a
**source** from Roon (standard network output) if the user already runs a Roon server.

### HQPlayer NAA — no, proprietary software

HQPlayer's "Network Audio Adapter" is a closed binary distributed by
Signalyst. Auris will not distribute it. On the client side, Auris targets
**direct bit-perfect** (exclusive WASAPI on Windows, ALSA/ASIO elsewhere) rather
than third-party software network resampling.

### MQA — no, licensed codec

Full MQA decoding requires certified hardware (hardware unfold). Auris
reads Hi-Res FLAC 24/96 and 24/192 files — the same musical information, without
license or royalties. TIDAL Hi-Res (FLAC) support via the community API with a
personal account is still planned (#25); TIDAL's "MQA" will not be decoded.

### Voice assistants — no, privacy

Integrating Alexa or Google Home means: a microphone driven by a third-party
cloud, voice recordings and processing on external servers, complex GDPR
conditions. Auris stays locally controllable: open REST/WebSocket API,
mobile device on the same network, IR/GPIO remote (#43), keyboard shortcuts.

### Offline DRM — no, illegal

Qobuz, TIDAL and Spotify encrypt their catalogs (Widevine/FairPlay). Storing
tracks offline from these services is forbidden by their ToS and protected
by DRM; no open project does it. Auris will never try to bypass
these protections. What is legal and supported: your **own** library
(DRM-free purchased files, ripped CDs — #27 CD rip), served from a NAS or
a USB disk.

### Video — out of scope

Auris does not play video, does not do karaoke, and the UI is not designed for
a TV screen. The planned HDMI output (#42) serves **audio** only (plus a
"from afar" display mode: cover + clock, already done).

## What is planned instead

See the [kanban](https://github.com/mjcc30/auris/projects) and the
[roadmap](ROADMAP.md): AirPlay 2 / Cast / DLNA (#28), Spotify Connect via
librespot (#24), TIDAL/Qobuz Hi-Res via community APIs (#25), open
multiroom (#23/#94), installable PWA (#95), full fr/en i18n (#96), rule-based
smart playlists (#98).
