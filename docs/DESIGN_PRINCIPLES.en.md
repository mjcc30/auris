# Design principles — Auris

This document turns the [brand & graphic charter](CHARTE_GRAPHIQUE.md) into
operational UX/UI rules. It draws on the practices documented on
[principles.design](https://principles.design/examples/) and on Airbnb's
user-centered approach (Medium "Design Bootcamp" case study). Each principle
is illustrated with a concrete example taken from the app (Home, Browse,
player bar, Sources): what to do, and what not to do.

Every new UI feature must be reviewed against this list (in the PR
description). Canonical components live in Storybook (`npm run storybook` in
`ui/`): it is the visual source of truth, alongside the charter's design
tokens.

## 1. One primary action per view

Each screen highlights **one** primary action button (play, add), emphasized
with the accent color. Everything else is secondary.

- Do: in the player bar, only the play/pause button is filled and accented;
  shuffle/repeat are ghost buttons.
- Don't: two equally weighted primary buttons on the same screen (the user
  no longer knows what to click).

## 2. Immediate feedback for every action

The user must know **right now** that their command was received: confirmation
toast, button state, refreshed health badge.

- Do: green/orange/red dots on sources (Sources view) with latency and
  detail on hover; "Added to queue" toast; `active` state on mode buttons
  (shuffle, repeat).
- Don't: a silent action (e.g. clicking "play" with no immediate visible
  change) or a spinner with no waiting text.

## 3. Visual hierarchy guides the eye

One `h1` per view, `h2` section titles, and Home rails ordered from most
recent/personal to most general.

- Do: Home = "Recently played" then "Cover Flow" then "Recent tracks";
  Browse = folder/cover grid first, track list after.
- Don't: flatten all sections to the same typographic level, or hide the
  current view's title.

## 4. Zero friction to start playback

Playing a track must be possible in **one click** from any screen (Home,
Browse, Files, Search results), and the queue visibly shows what comes next.

- Do: clicking a track starts playback immediately + toast; the Queue lists
  upcoming tracks with their duration.
- Don't: ask for confirmation before every play, or start playback without
  adding the track to the queue (the user loses the context of their choice).

## 5. Empty states are opportunities

An empty screen is not an error: it explains why and offers the next action.

- Do: "Empty folder." in Browse when a source returns nothing, with the
  add-source button nearby; Home with "Browse your sources" when there is no
  history yet.
- Don't: a blank/grey screen with no explanation and no CTA.

## 6. AAA accessibility by default

WCAG AAA contrast on the background (see charter: all text/background pairs
> 7:1), touch targets ≥ 44 px, full keyboard navigation, `aria-label` on every
icon-only control, descriptive `title` on hover.

- Do: every icon button in the player bar has an explicit `title` ("Shuffle",
  "Repeat", "Choose output…") and an `aria-label`; the seek slider has
  `aria-label="Seek"`.
- Don't: a control usable only with a mouse, or insufficient contrast on
  secondary text.

## 7. Quality metadata informs without overwhelming

Format, sample rate, bit depth, bitrate: shown as **discreet badges** (gold
hi-res, red DSD, bitrate in the player bar), never as full-page text.

- Do: `24/96` badge next to the current title, bitrate pill (`66 kbps`) in
  the player bar, "LIVE" badge on radio streams.
- Don't: a column of technical specs in track lists (reserved for the
  "Now playing" panel).

## 8. Stable side navigation + breadcrumb

The sidebar never moves; in Browse, the current path stays visible at all
times so you know where you are in the tree.

- Do: "All sources" rail at the root of Browse, breadcrumb
  `music / Adele — 25` above the grid.
- Don't: lose navigation context when switching sources, or reorder the main
  sidebar entries between screens.

## 9. Protect destructive or costly actions

Delete, clear queue, stop recording: always an explicit confirmation, never
a direct click.

- Do: "Clear queue" asks for confirmation; radio recording uses a dedicated
  button with a visible state (red dot + elapsed time).
- Don't: delete a source or clear the queue in one click without an
  "Are you sure?".

## 10. Consistency through tokens, not copy-paste

All colors, spacing and radii come from the CSS variables (`--bg`,
`--surface`, `--accent`, …) defined in the charter and exposed in Storybook
(`Tokens.mdx`). A new component does not reinvent a color.

- Do: a component uses `--surface-high` for its hover, `var(--accent)` for
  its active state.
- Don't: a hardcoded hex value in a component, or two "health" dots with
  different sizes across screens.

## UX audit v0.9 (issue #159)

Audit of the three main screens (Home, Browse, Player) based on the captures
`assets/screenshot-*.png` and mockups `assets/figma-*.png`. UX debt tracked as
tickets: #167 (Browse breadcrumb), #168 (quality badge on audio tiles),
#169 (now-playing panel without cover), #170 (HS source toggle), #171 (player
bar right cluster), #172 (Home sources section).

---

See also: [brand & graphic charter](CHARTE_GRAPHIQUE.md) (tokens & palette),
`ui/src/stories/DesignPrinciples.mdx` (Storybook version), and the captures in
`assets/screenshot-*.png` + mockups `assets/figma-*.png`.
