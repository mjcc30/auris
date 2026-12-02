# Brand guidelines — Auris

Dark web UI, inspired by modern streaming players (Spotify-like),
adapted for the audiophile. Dark theme by default; light theme and custom
accent color available from Settings (v0.5).

## Identity

- **Name**: Auris (lowercase wordmark, `auris`).
- **Baseline**: "The ear before all." ("L'oreille avant tout.")
- **Logo**: wordmark + "wave/ear" pictogram — 5 vertical bars of
  increasing then decreasing heights (sound wave), accent color.
  Inline SVG, 24 px grid, 2 px radius.

## Palette

| Role | Name | Hex | Usage |
|---|---|---|---|
| Main background | `bg` | `#121212` | global background |
| Surface | `surface` | `#181818` | cards, panels |
| Elevated surface | `surface-high` | `#282828` | hover, active cards |
| Border | `border` | `#2a2a2a` | separators |
| Main text | `text` | `#FFFFFF` | titles, now playing |
| Secondary text | `text-dim` | `#B3B3B3` | metadata, labels |
| Main accent | `accent` | `#1ED760` (default, editable in Settings) | primary buttons, now playing, slider |
| DSD accent | `dsd` | `#E91429` | DSD badge, native indicator |
| Hi-res badge | `hires` | `#D4AF37` | PCM 24/96+, DSD badge |
| Error | `error` | `#E22134` | error messages |

Contrasts: `text`/`bg` = 19.4:1, `text-dim`/`bg` = 8.6:1, `accent`/`bg` = 8.9:1
(all > 7:1, WCAG AAA compliant on the background).

## Themes (v0.5)

- **Dark** (default): variables `--bg #121212`, `--surface #181818`, black sidebar.
- **Light**: `[data-theme="light"]` — `--bg #f5f5f5`, `--surface #ffffff`,
  `--text #121212`, sidebar `#ececec`.
- **System**: follows the browser's `prefers-color-scheme`.
- The accent is a CSS variable `--accent` (default `#1ED760`), chosen in
  Settings in `#RRGGBB` format; `--accent-dark` is derived from it (darkened by 20).

## Typography

- System stack (no embedded font, works offline):
  `Inter, -apple-system, "Segoe UI", Roboto, "Helvetica Neue", Arial, sans-serif`.
- Headings: 600/700 ; body: 400/500.
- Player numbers (time, volume): `font-variant-numeric: tabular-nums`.
- Sizes: 12 (labels) / 14 (body) / 16 (UI) / 20–24 (page titles) / 32 (showcase hero).

## Layout (desktop)

```
┌────────────┬──────────────────────────────────────┐
│  sidebar   │  content (card grid)                 │
│  280 px    │  grid 180 px, gap 16 px              │
│  logo      │                                      │
│  nav       ├──────────────────────────────────────┤
│  sources   │  player bar (fixed bottom, 90 px)   │
└────────────┴──────────────────────────────────────┘
```

- Fixed left sidebar 280 px: logo, nav (Home, Library, Sources, Plugins,
  Settings), source list.
- Fixed bottom player bar, 90 px: 56 px cover, title/artist, controls
  (previous, play/pause, next, shuffle, repeat), full-width progress bar
  above, volume on the right.
- Cards (album/artist): 180 px, square cover, **8 px** radius, shadow
  `0 8px 24px rgba(0,0,0,.5)`, hover: `surface-high` background + elevation.
- Mobile (< 768 px): sidebar → bottom nav, compact player bar, 140 px cards.

## Components

- Primary buttons: `accent` background, black text, 500 px radius (pill), 40 px height.
- Icons: inline SVG 24 px, stroke 2 px, rounded style (Material Symbols-like).
- Sliders (progress, volume): 4 px `border` track, `accent` fill,
  12 px white thumb, appears on hover.
- Quality badges: 10 px uppercase pill, `hires` (HD PCM) or `dsd` (DSD).
- Toasts: bottom-right, `surface-high` background, 3 px left border (`accent`/`error`).

## Motion

- Durations 150–200 ms, easing `cubic-bezier(0.4, 0, 0.2, 1)`.
- Card hover: scale(1.02) ; click: scale(0.98).
- Track change: 150 ms fade.
- `prefers-reduced-motion: reduce` → no animation.

## Accessibility

- WCAG 2.1 AA: contrasts above, visible focus (2 px `accent` outline),
  full keyboard navigation, ARIA attributes on the player
  (`role="slider"` for volume/progress, `aria-live="polite"` on the current title).
- Tap targets ≥ 44 px on mobile.

## Files

- CSS tokens: `ui/src/styles/tokens.css` (variables `--bg`, `--accent`...).
- Logo: `ui/src/assets/logo.svg` (+ `logo-dark.svg` if needed).
- Showcase (site): inherits the palette, hero background `#121212` with a subtle
  `radial-gradient` green `#1ED760` at 8 % opacity.
