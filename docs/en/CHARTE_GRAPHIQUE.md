# Brand guidelines — Auris

Dark web UI, inspired by modern streaming players (Spotify-like),
adapted for the audiophile. Dark theme by default; light theme and custom
accent color available from Settings (v0.5).

## Identity

- **Name**: Auris (lowercase wordmark, `auris`).
- **Baseline**: "The ear before all." ("L'oreille avant tout.")
- **Logo**: wordmark + Celtic harp pictogram — white frame on dark
  rounded square, gold `#D4AF37` strings (5 strings in both the favicon
  tile and the 24 px inline icon). SVG inline, 24 px grid.

## Palette

| Role | Name | Hex | Usage |
|---|---|---|---|
| Main background | `bg` | `#121212` | global background |
| Surface | `surface` | `#181818` | cards, panels |
| Elevated surface | `surface-high` | `#282828` | hover, active cards |
| Border | `border` | `#2a2a2a` | separators |
| Main text | `text` | `#FFFFFF` | titles, now playing |
| Secondary text | `text-dim` | `#B3B3B3` | metadata, labels |
| Main accent | `accent` | `#D4AF37` (default, editable in Settings) | primary buttons, now playing, slider |
| DSD accent | `dsd` | `#FF2D40` (dark) / `#E91429` (light) | DSD badge, native indicator |
| Hi-res badge | `hires` | `#F3E5AB` | PCM 24/96+, DSD badge |
| Error | `error` | `#F5333F` (dark) / `#C81E2B` (light) | error messages |

Contrasts: `text`/`bg` = 19.4:1, `text-dim`/`bg` = 8.6:1, `accent`/`bg` = 8.9:1
(all > 7:1, WCAG AAA compliant on the background).

## Themes (v0.5)

- **Dark** (default): variables `--bg #121212`, `--surface #181818`, black sidebar.
- **Light**: `[data-theme="light"]` — `--bg #f5f5f5`, `--surface #ffffff`,
  `--text #121212`, sidebar `#ececec`, `--accent #7A5E14` (darker gold so
  text/icons keep >= 4.5:1 / 3:1 on light backgrounds, WCAG 2.1 AA).
- **System**: follows the browser's `prefers-color-scheme`.
- The accent is a CSS variable `--accent` (default `#D4AF37`), chosen in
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

- Buttons (`.btn`) are outlined, never filled with gold: 1 px border and bold text in the
  accent (`--accent-ink`), transparent ground, 14 % accent tint on hover and press, 16 px
  radius, 40 px height (32 px `sm`). `ghost`: `border` outline and `text`. `danger`: filled red.
- The label of a control cannot be selected, so a long press does not open the phone's Copy
  menu. Titles, addresses and commands stay selectable.
- Icons: inline SVG 24 px, stroke 2 px, rounded style (Material Symbols-like).
- Sliders (progress, volume): 4 px `border` track, `accent` fill,
  12 px white thumb, appears on hover.
- Quality badges: 10 px uppercase pill, `hires` (HD PCM) or `dsd` (DSD).
- Toasts: bottom-right, `surface-high` background, 3 px left border (`accent`/`error`). An
  error also has a warning icon and is announced as an alert, a message as a status.

## Motion

- Durations 150–200 ms, easing `cubic-bezier(0.4, 0, 0.2, 1)`.
- Card hover: scale(1.02) ; click: scale(0.98).
- Track change: 150 ms fade.
- `prefers-reduced-motion: reduce` → no looping animation: dots and spinners stand still, a
  bar of unknown progress is a still striped bar.

## Accessibility

- WCAG 2.1 AA: contrasts above, visible focus (2 px `accent` outline),
  full keyboard navigation, ARIA attributes on the player
  (`role="slider"` for volume/progress, `aria-live="polite"` on the current title).
- Tap targets ≥ 44 px on mobile.

## Files

- CSS tokens: `ui/src/styles/tokens.css` `:root` (variables `--bg`, `--accent`...).
- Logo: `ui/public/favicon.svg` (favicon/PWA), `ui/public/mask-icon.svg`
  (Safari), `docs/assets/logo.png` (site/mkdocs), inline icon `harp` in
  `ui/src/Icon.tsx` (sidebar).
- Showcase (site): inherits the palette, hero background `#121212` with a subtle
  `radial-gradient` gold `#D4AF37` at 8 % opacity.
