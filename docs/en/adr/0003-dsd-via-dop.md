# ADR-0003 — DSD delivered to the DAC via DoP (no native DSD in v1)

- Status: accepted
- Date: 2026-11-24

## Context

Native DSD (native DSD over PCM, markers 0x05/0xFA) requires a specific driver:
ASIO on Windows, `DSD` ALSA mode on Linux. On macOS/CoreAudio, only DoP
is possible. A cross-platform binary must work everywhere.

## Decision

DSF/DFF files are decoded natively (homemade parser), then encapsulated
in **DoP 24 bits** (cpal I24 stream at dsd_rate/16): DSD64→176.4 kHz, DSD128→352.8 kHz,
DSD256→705.6 kHz. The DoP-compatible DAC receives native DSD.
OS-native DSD (ASIO/ALSA direct) is deferred to v1.1 (ADR to come).

## Consequences

- + works on macOS/Windows/Linux with the same code
- + up to DSD256 supported (DoP 24 bits)
- − requires a DoP-compatible DAC (most audiophile DACs are)
- − software volume does not apply to the DoP marker (already handled: gain on
  the 16 data bits only)
