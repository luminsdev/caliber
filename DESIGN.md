---
name: Caliber
description: Local-first Windows System Workbench — Graphic Timetable visual system
colors:
  signal-plate: "oklch(0.88 0.17 96)"
  signal-plate-ink: "oklch(0.2 0.02 96)"
  chassis-light: "oklch(0.958 0.002 240)"
  chassis-dark: "oklch(0.168 0.006 235)"
  surface-light: "oklch(0.995 0 0)"
  surface-dark: "oklch(0.205 0.006 235)"
  fill-light: "oklch(0.932 0.003 240)"
  fill-dark: "oklch(0.272 0.007 235)"
  rule-light: "oklch(0.905 0.003 240)"
  rule-dark: "oklch(0.272 0.007 235)"
  ink-primary-light: "oklch(0.2 0.008 235)"
  ink-primary-dark: "oklch(0.97 0.003 235)"
  ink-secondary-light: "oklch(0.4 0.01 235)"
  ink-secondary-dark: "oklch(0.79 0.008 235)"
  ink-muted-light: "oklch(0.485 0.01 235)"
  ink-muted-dark: "oklch(0.69 0.01 235)"
  series-cpu-light: "oklch(0.555 0.125 76)"
  series-cpu-dark: "oklch(0.88 0.17 96)"
  series-gpu-light: "oklch(0.53 0.12 225)"
  series-gpu-dark: "oklch(0.79 0.12 210)"
  series-memory-light: "oklch(0.5 0.14 305)"
  series-memory-dark: "oklch(0.75 0.1 305)"
  series-fps-light: "oklch(0.52 0.115 165)"
  series-fps-dark: "oklch(0.82 0.13 160)"
typography:
  title:
    fontFamily: "Geist Variable, Segoe UI Variable, system-ui, sans-serif"
    fontSize: "1.625rem"
    fontWeight: 600
    lineHeight: 1.2
    letterSpacing: "-0.025em"
  metric:
    fontFamily: "Geist Variable, Segoe UI Variable, system-ui, sans-serif"
    fontSize: "1.375rem"
    fontWeight: 600
    lineHeight: 1.2
    letterSpacing: "-0.02em"
  section:
    fontFamily: "Geist Variable, Segoe UI Variable, system-ui, sans-serif"
    fontSize: "0.9375rem"
    fontWeight: 600
    lineHeight: 1.4
    letterSpacing: "-0.01em"
  body:
    fontFamily: "Geist Variable, Segoe UI Variable, system-ui, sans-serif"
    fontSize: "0.875rem"
    fontWeight: 400
    lineHeight: 1.45
  label:
    fontFamily: "Geist Variable, Segoe UI Variable, system-ui, sans-serif"
    fontSize: "0.75rem"
    fontWeight: 500
    lineHeight: 1.3
  code:
    fontFamily: "Geist Mono Variable, Cascadia Mono, ui-monospace, monospace"
    fontSize: "0.8125rem"
    fontWeight: 400
    lineHeight: 1.45
rounded:
  segment: "6px"
  control: "8px"
  overlay: "12px"
  window: "16px"
  pill: "9999px"
spacing:
  xs: "4px"
  sm: "8px"
  md: "12px"
  lg: "16px"
  xl: "24px"
  2xl: "40px"
components:
  button-primary:
    backgroundColor: "{colors.signal-plate}"
    textColor: "{colors.signal-plate-ink}"
    rounded: "{rounded.control}"
    padding: "6px 14px"
  button-secondary:
    backgroundColor: "{colors.fill-dark}"
    textColor: "{colors.ink-primary-dark}"
    rounded: "{rounded.control}"
    padding: "6px 12px"
  nav-item-active:
    backgroundColor: "{colors.signal-plate}"
    textColor: "{colors.signal-plate-ink}"
    rounded: "{rounded.control}"
    padding: "7px 10px"
---

# Design System: Caliber

## Overview

**Creative North Star: "The Graphic Timetable"**

Railway operators plan a whole line on one sheet: time runs along the top, every train is a line, and the numbers sit in a ruled table underneath. Caliber presents a PC the same way. The Monitor plot is the timetable, the channel table is its key, and every other screen uses the same ruled rows. Nothing is boxed unless it floats.

**Key characteristics:**

- **Ruled, not boxed.** Content sits directly on the sheet between hairlines. Cards, icon tiles, and dashed wells are not part of the system.
- **One yellow plate.** Signal yellow marks where you are, what is on, and the one primary action. Everything else is neutral.
- **Neutral paper.** The light theme is near-zero chroma. It never tints toward cream or yellow.
- **Values first.** Numbers are the largest and darkest text in a row. Their labels are small and quiet.
- **Five states.** Every view models `loading`, `ready`, `empty`/`disabled`, `degraded`, and `error`.

The tokens live in [`src/shared/ui/tokens.css`](src/shared/ui/tokens.css). That file is authoritative for exact values.

## Colors

The palette uses OKLCH, `light-dark()`, and `color-mix(in oklab, ...)`.

### Neutral

- **Chassis** (`--chassis`): titlebar and navigation rail. The native window colors in `src-tauri/src/runtime/windows.rs` and `tauri.conf.json` match it, so the window never flashes a different tone.
- **Surface** (`--surface`): the working sheet, flush with the window edge.
- **Raised** (`--surface-raised`): overlays only, such as dialogs and popovers.
- **Fill** (`--fill`, `--fill-hover`): secondary buttons, segmented tracks, chips, meters, and callouts. A control carries a tone, not an outline.
- **Rules** (`--border-subtle`, `--border-default`, `--border-strong`): row hairlines, input edges, and the boundary of a switch that is off.
- **Grid** (`--grid-minor`, `--grid-major`): chart rules only.
- **Ink** (`--ink-primary`, `--ink-secondary`, `--ink-muted`): values and names, descriptions, and labels.

### Signal plate

- `--accent-solid` is the same yellow in both themes and always carries dark text (`--accent-on-solid`).
- `--accent` is for text and thin marks. It is yellow in the dark theme and ink in the light theme, because yellow text on white is unreadable.
- `--focus-ring` is always ink, so focus is visible on yellow too.

### Series

`--series-cpu`, `--series-gpu`, `--series-memory`, and `--series-fps` identify a channel everywhere it appears: the line, its end label, the table key, thread bars, and Mini Mode labels. A series color never means good or bad.

### Status

`--signal-ok`, `--signal-info`, `--signal-warn`, and `--signal-danger` report state. Warn sits toward orange, away from the plate. A status always pairs its color with text, an icon, or a shape.

### Named rules

- **The One Plate Rule.** Yellow means selected, on, or primary. Do not use it for a storage bar, a badge, or decoration.
- **The Quiet Danger Rule.** A destructive row action is neutral until hover or focus. Solid red appears only on the confirming button of a dialog. When a dialog offers a safer choice first, that choice takes the plate and the destructive one is red text on `--fill`.
- **The Disabled Is Neutral Rule.** A disabled primary button turns into a plain fill. It never becomes a faded yellow.
- **The Oklab Mixing Rule.** Mix translucent tints in oklab. Neutral mixes in oklch can shift toward pink.

## Typography

**UI:** `Geist Variable`, then `Segoe UI Variable`, `system-ui`.
**Code:** `Geist Mono Variable`, then `Cascadia Mono`, `Consolas`.

- **Title** (`600`, `1.625rem`): the page `<h1>`. It matches the navigation item that opened it.
- **Metric** (`600`, `1.375rem`): the current value of a channel.
- **Section** (`600`, `0.9375rem`): groups inside a page.
- **Body** (`400`/`500`, `0.875rem`): row names and controls. Descriptions and table cells use `0.8125rem`, capped at `65ch`.
- **Label** (`500`, `0.75rem`): column headers, units, and chips. This is the smallest size.
- **Code** (`400`, `0.8125rem`): paths, commands, IDs, and error codes.

### Named rules

- **The Mono Is Code Rule.** Monospace is for paths, commands, identifiers, and error codes. Numbers use the UI face with `tabular-nums`.
- **The No-Eyebrow Rule.** No small label above a heading, and no uppercase labels.
- **The Tabular Numerals Rule.** Every number that can change uses `tabular-nums`.

## Layout

The primary target is a 15.6-inch laptop: `1920×1080` at `125%–150%` scaling.

- **`main`:** `1200×720` by default, `720×480` minimum, clamped to the work area.
- **Titlebar:** `44px`, with the brand, rail toggle, command search, Session Mode, Mini Mode, and caption buttons.
- **Navigation rail:** modules at the top, Audit Log and Settings pinned to the bottom, then the Standard User footer. It collapses to icons below `840px`.
- **Sheet:** a container query context (`workspace`). Use container variants for component layout, not viewport breakpoints. The measure is capped at `1400px`.
- **`palette`:** `640×420`, centered.
- **`mini`:** `664×64` by default, `500–820px` wide.

Rows that share a kind of value share a column. Header labels, values, and rules align with the page heading. A numeric column is right-aligned.

## Elevation & depth

Only overlays have a shadow (`--shadow-overlay`): dialogs, popovers, and the Command Palette. The sheet, rows, buttons, and segments have none. An overlay uses one edge treatment, either a border or a shadow, never both at full strength.

## Shapes

- Controls and inputs: `8px`. A selected segment inside a track: `6px`.
- Overlays: `12px`. Transparent windows (`palette`, `mini`): `16px`.
- Full pills are for switches, dots, and short status chips.

## Components

### Timetable plot (`TelemetryScope`)

- Time runs along the top and ends at **Now**. The scale hangs in the page margin, so the plot aligns with the heading.
- Lines use monotone cubic segments. They pass through every sample and never overshoot, so a drawn peak is a real peak.
- Each line ends in a dot, its current value, and its name. The labels move apart when lines meet.
- Pointing at the plot, or pressing the arrow keys on it, moves a cursor. The table then shows the values of that second.
- A missing sample breaks the line. It is never drawn as zero.

### Channel table (`ChannelTable`)

- One row per channel, one column per kind of value: Now, Average, Peak, Temperature, Power, Detail.
- Rows are tabs. The selected row opens its detail below the table.
- The window is one minute, the same as the plot.

### Ledger (`.caliber-ledger`)

A list of settings or results: hairlines between rows, name and description on the left, one control on the right. It has no outer box and no horizontal padding.

### Selection Bar

Appears only while rows are selected for a bulk action, and sticks to the bottom of the sheet: count and size on the left, Clear and the primary action on the right. The sheet color fills the gap below it, and keyboard focus always scrolls to a row above it. Notices move up so they never cover its buttons.

### Tables

Headers use label type on `--surface`, sticky and opaque. Row actions are neutral icon buttons pinned to the right edge.

### Buttons

- **Primary:** yellow plate. At most one per view region.
- **Secondary:** `--fill` with primary ink. No outline.
- **Danger:** `--signal-danger-solid`, in confirmation dialogs only.

### Segmented control (`SegmentedControl`)

A `--fill` track with a sliding `--segment` thumb: white paper in light, a lifted tone in dark. Use it for modes and filters with two to five options.

### Switch (`Switch`)

Yellow track with a dark thumb when on. Outlined track when off, so state does not depend on color.

### Mini Mode (`MiniShell`)

- CPU and GPU show load, temperature, and power. Memory shows its share and used/total. FPS and battery follow.
- A GPU that Windows powered down shows `Asleep` in the muted ink instead of its values.
- Click-through mode removes every button, thins the background, and shows the shortcut that turns it off.
- The pill can lie on any game, so its text must keep 4.5:1 over black and over white. The background stays at least 88% opaque, and the labels use `--label-*`: the series color with 20% ink.
- When the pill gets narrower, text leaves in a fixed order: names, temperatures, the memory total, the memory amount, then the battery. Load and FPS always stay. Power goes last, and only below the 500px minimum, which a larger Windows text size can reach: it makes the window smaller in CSS pixels.

### States (`ModuleStateView`)

- `loading`: a skeleton that matches the final layout.
- `empty` / `disabled`: one heading, one sentence, and one action between two rules.
- `degraded`: an inline banner. The content below stays usable.
- `error`: message, code, technical detail, and recovery action.

## Motion

- Transitions take `120–260ms` and always show a state change.
- View changes use View Transitions and move focus to the new `<h1>`.
- Overlays animate with `@starting-style` and `allow-discrete`.
- `prefers-reduced-motion: reduce` removes movement.

## Accessibility

- Text meets WCAG AA (`4.5:1`) on the surface it sits on, in both themes. Chart lines and control edges meet `3:1`.
- Windows contrast themes keep selection, focus, and control edges visible through system colors.
- Every chart value is also available as text in the table.

## Do and don't

### Do

- Test at `720px`, `1200×720`, and `1920px` wide, in both themes and in a contrast theme.
- Show an unknown reading as a dash, with the reason close to it.
- Use the same word for the same thing in the rail, the page title, and the Command Palette.

### Don't

- Don't put a card inside a card, or a box around a list.
- Don't add a colored bar to one side of a rounded box.
- Don't hardcode hex colors in components.
- Don't show a spinner where a skeleton fits.
