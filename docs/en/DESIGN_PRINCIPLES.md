# Design principles — Auris

This document turns the [brand & graphic charter](CHARTE_GRAPHIQUE.md) into
operational UX/UI rules. It draws on proven principle sets catalogued on
[principles.design](https://principles.design/examples/) (236 sets, 1661
principles) — retained for Auris: **Dieter Rams** ("less but better"),
**Amber Case** (Calm Technology), **Golden Krishna** (No UI), **Natalia
Rozycka** (systems for expert users), **John Maeda** (laws of simplicity),
**Apple** (Human Interface Guidelines) and **Spotify** (our direct
Volumio-Nova/Spotify inspiration).

Each principle is stated, turned into a concrete UI rule, illustrated with an
example from the app (Home, Browse, player bar, Sources) and attributed to its
source. Do not copy-paste the sources: they are rewritten for Auris
(bit-perfect, local-first, AGPL — see MANIFESTO).

Every new UI feature must be reviewed against this list (in the PR
description). Canonical components live in Storybook (`npm run storybook` in
`ui/`): it is the visual source of truth, alongside the charter's design
tokens.

## 1. Less, but better (Rams)

Remove the accessory, keep the essential. One screen highlights **one**
primary action button; starting a track takes **one click** from any screen.

- Do: in the player bar, only play/pause is filled and accented;
  shuffle/repeat are ghost buttons; clicking a track = immediate playback +
  toast.
- Don't: two equally weighted primary buttons on the same screen, or a
  confirmation before every playback.
- Source: Dieter Rams, *Ten Principles of Good Design* ("Weniger, aber
  besser").

## 2. Calm technology (Calm Technology)

The player must **disappear during playback**: essential information stays at
the periphery of attention (toast, dot, badge), not dead-center as a modal.

- Do: "Added to queue" toast, green/orange/red dots on sources with latency
  on hover, discreet "LIVE" badge on radios; the "Calm" player mode (#214)
  pushes this principle further.
- Don't: a modal or blocking spinner for an action that can be undone, or a
  full-page error with no proposed action.
- Source: Amber Case & Eric Bergman, *Principles of Calm Technology*.

## 3. No unnecessary UI (No UI)

The interface gets out of the way of the action: act directly on content
instead of going through dialogs. Confirmation only appears when the action is
**irreversible**.

- Do: "Clear queue", "Delete file" (#208) and stopping a recording ask for
  explicit confirmation; everything else runs immediately with feedback.
- Don't: ask "Are you sure?" before playing, or hide the result of an action
  behind an extra click.
- Source: Golden Krishna, *The Best Interface Is No Interface*.

## 4. Designed for expert users

Our users are audiophiles: full keyboard control (Space, ←/→ ±10 s, ↑/↓
volume, M mute — #176), open REST API, MPD server on port 6600, advanced
settings reachable without being buried, no infantilizing guardrails.

- Do: documented keyboard shortcuts, stable `/api/*`, Settings organized by
  skill level (basics visible, expert one click away — progressive disclosure,
  #215), failing sources explained on hover (#170).
- Don't: a step-by-step wizard that blocks advanced use, or burying the
  bit-perfect output setting three levels deep.
- Source: Natalia Rozycka, *Principles for Designing Systems for Expert
  Users*.

## 5. Clarity, depth, authenticity (Apple HIG)

One `h1` per view, section `h2`s; depth comes from content (Cover Flow,
breadcrumb tree), not chrome; quality metadata (FLAC 24/96, DSD, bitrate)
informs via discreet badges, never as a column of specs.

- Do: Home = "Recently played" then Cover Flow then "Your sources" (#172);
  breadcrumb `local music / Radio recordings / 24-7 Psychedelic Rock` always
  visible in Browse; `24/96` badge next to the title.
- Don't: flatten sections at the same typographic level, or a track list
  overloaded with technical specs.
- Source: Apple, *Human Interface Guidelines* (clarity, deference, depth).

## 6. The laws of simplicity (Maeda)

Remove, hide, organize: complexity exists but stays one click away, never
displayed permanently.

- Do: advanced settings (plugins, multiroom, karaoke DSP #119, Automix #121,
  Flow #120) tucked into Settings Obsidian-style; explanatory empty states
  with a CTA ("Empty folder." + add-source button).
- Don't: a cluttered home screen, or an expert setting that cannot be found.
- Source: John Maeda, *The Laws of Simplicity*.

## 7. Accessibility AAA by default
Contrast WCAG AAA on the background (text/background pairs > 7:1, see
charter), touch targets ≥ 44 px, full keyboard navigation, `aria-label` on
every icon control, descriptive `title` on hover, `prefers-reduced-motion`
honored. Pre-v1 audit tracked in #216.

- Do: every player-bar icon button has an explicit `title` and `aria-label`;
  the seek slider has `aria-label="Progress"`.
- Don't: a control available only with the mouse, or insufficient contrast on
  secondary text.
- Source: Jakob Nielsen's heuristics + WCAG 2.1 level AAA.

## 8. Consistency through tokens, not copy

All colors, spacing, radii and **the scrollbar** (#207) come from the CSS
variables (`--bg`, `--surface`, `--accent`, …) defined in the charter and
exposed in Storybook (`Tokens.mdx`). A new component does not reinvent a color.

- Do: a component borrows `--surface-high` for its hover, `var(--accent)` for
  its active state and its scrollbar.
- Don't: a hard-coded hex value in a component, or two "health" dots of
  different sizes across screens.
- Source: Spotify Design Principles (consistent design system, shared
  components — Storybook plays this role).

## 9. Protect the irreversible

File deletion (#208), queue clearing, stopping a recording: always an
explicit confirmation, never a direct click.

- Do: "Clear queue" and "Delete file" ask for confirmation; radio recording
  has a dedicated button with a visible state (red dot + duration).
- Don't: delete a local file in one click without "Are you sure?".

## 10. Local-first, bit-perfect
The user's files stay on their machine: no account required, no telemetry,
local/USB/UPnP/archive.org sources on equal footing. Bit-perfect playback
takes priority over software convenience (no hidden resampling, output mode
visible in the player).

- Do: the build stamp `v<version> · <commit>` (#192) and system settings in
  the sidebar make the install auditable; `auris update` only applies to
  installed builds (#206).
- Don't: force account creation to listen to your own music, or silently
  resample a 24/96 FLAC.
- Source: project manifesto (AGPL) + "bit-perfect" graphic charter.

## UX audit v0.9

Audit of the main screens (Home, Browse, Player) from the
`assets/screenshot-*.png` captures and `assets/figma-*.png` mockups. UX debt
cleared: #167 (Browse breadcrumb), #168 (quality badge on tiles), #169
(now-playing panel without cover), #170 (failing source toggle), #171 (player
bar right cluster), #172 (Home sources section), #176 (keyboard shortcuts),
#192 (build stamp), #206 (`auris update`), #207 (themed scrollbar), #208 (local
file deletion). Pre-v1 improvements tracked: #213 (this document), #214
(Calm mode), #215 (progressive disclosure), #216 (a11y audit), #217 (motion
consistency), #218 (plain language).

---

See also: [graphic charter](CHARTE_GRAPHIQUE.md) (tokens and palette),
`ui/src/stories/DesignPrinciples.mdx` (Storybook version), and the captures in
`assets/screenshot-*.png` + mockups `assets/figma-*.png`.
