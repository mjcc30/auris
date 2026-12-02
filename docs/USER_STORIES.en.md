# User stories — Auris

Format: *As a <role>, I want <action> in order to <benefit>.*
Each story = a kanban ticket with testable acceptance criteria.

## Listening

1. **As an audiophile with a NAS**, I want to add my NAS over SMB in the
   web interface in order to listen to my library without copying it.
   *AC: source added via the UI form, scan started, tracks listed.*
2. **As a Raspberry Pi + USB DAC user**, I want to plug in my DAC
   and hear sound without configuring anything.
   *AC: `auris serve` detects the default DAC, FLAC playback OK.*
3. **As a DSD file owner**, I want to play DSD256.
   *AC: 5.6 MHz DSF read, "DSD256" badge shown, correct DoP spectrum on the DAC side.*
4. **As a listener**, I want gapless between the tracks of an album.
   *AC: no gap between two chained 44.1 kHz FLACs.*
5. **As a user**, I want to control playback from my phone.
   *AC: from mobile Safari/Chrome, play/pause/next/volume work, real-time state over WebSocket.*

## Library

6. **As a user**, I want to find a track by its name or artist.
   *AC: search < 300 ms over 10,000 tracks, results sorted by relevance.*
7. **As a user**, I want to see my albums with their covers.
   *AC: album grid, cover extracted from metadata, icon fallback.*
8. **As a user**, I want to browse the folders of my NAS.
   *AC: tree view in the UI, play a file on click.*

## Administration

9. **As a Raspberry Pi admin**, I want Auris to update itself.
   *AC: new GitHub release detected in < 6 h, applied via the UI, binary
   replaced + checksum verified.*
10. **As an admin**, I want Auris to start automatically at Pi boot.
    *AC: `install.sh` creates the `auris.service` systemd unit, enabled at boot.*
11. **As an admin**, I want to choose which DAC is used when several are plugged in.
    *AC: DAC list in the UI, selection persisted in config.toml.*

## Community

12. **As a community developer**, I want to write a plugin (e.g. Qobuz source,
    Last.fm scrobbler) in Python without touching Rust.
    *AC: plugin packaged with `auris-plugin.toml`, installed from the registry,
    working in the UI.*
13. **As a contributor**, I want to know exactly how to contribute.
    *AC: CONTRIBUTING.md read, first PR merged in < 1 week with a
    `good first issue`.*
