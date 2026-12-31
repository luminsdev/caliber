---
name: Caliber
description: Local-first Windows System Workbench — Quiet Instrument visual system
colors:
  iris-light: "oklch(0.545 0.195 268)"
  iris-dark: "oklch(0.57 0.19 268)"
  iris-on: "oklch(1 0 0)"
  chassis-light: "oklch(0.962 0.002 268)"
  chassis-dark: "oklch(0.146 0.004 268)"
  surface-light: "oklch(0.991 0.001 268)"
  surface-dark: "oklch(0.18 0.004 268)"
  group-light: "oklch(1 0 0)"
  group-dark: "oklch(0.202 0.0045 268)"
  control-light: "oklch(1 0 0)"
  control-dark: "oklch(0.248 0.005 268)"
  nav-active-light: "oklch(0.914 0.003 268)"
  nav-active-dark: "oklch(0.232 0.005 268)"
  hairline-light: "oklch(0.925 0.002 268)"
  hairline-dark: "oklch(0.252 0.005 268)"
  ink-primary-light: "oklch(0.215 0.006 268)"
  ink-primary-dark: "oklch(0.955 0.002 268)"
  ink-secondary-light: "oklch(0.42 0.008 268)"
  ink-secondary-dark: "oklch(0.775 0.006 268)"
  ink-muted-light: "oklch(0.505 0.009 268)"
  ink-muted-dark: "oklch(0.67 0.009 268)"
  series-cpu-light: "oklch(0.52 0.2 268)"
  series-cpu-dark: "oklch(0.6 0.195 272)"
  series-gpu-light: "oklch(0.57 0.13 159)"
  series-gpu-dark: "oklch(0.695 0.16 153)"
  series-memory-light: "oklch(0.49 0.19 354)"
  series-memory-dark: "oklch(0.61 0.19 354)"
  series-fps-light: "oklch(0.63 0.125 232)"
  series-fps-dark: "oklch(0.695 0.12 226)"
typography:
  title:
    fontFamily: "Geist Variable, Segoe UI Variable, system-ui, sans-serif"
    fontSize: "1.5rem"
    fontWeight: 555
    lineHeight: 1.25
    letterSpacing: "-0.022em"
  metric:
    fontFamily: "Geist Variable, Segoe UI Variable, system-ui, sans-serif"
    fontSize: "1.3125rem"
    fontWeight: 555
    lineHeight: 1
    letterSpacing: "-0.02em"
  section:
    fontFamily: "Geist Variable, Segoe UI Variable, system-ui, sans-serif"
    fontSize: "1rem"
    fontWeight: 555
    lineHeight: 1.4
    letterSpacing: "-0.01em"
  body:
    fontFamily: "Geist Variable, Segoe UI Variable, system-ui, sans-serif"
    fontSize: "0.9375rem"
    fontWeight: 400
    lineHeight: 1.45
  label:
    fontFamily: "Geist Variable, Segoe UI Variable, system-ui, sans-serif"
    fontSize: "0.8125rem"
    fontWeight: 460
    lineHeight: 1.385
  code:
    fontFamily: "Geist Mono Variable, Cascadia Mono, ui-monospace, monospace"
    fontSize: "0.875rem"
    fontWeight: 400
    lineHeight: 1.45
rounded:
  segment: "6px"
  control: "8px"
  group: "12px"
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
    backgroundColor: "{colors.iris-dark}"
    textColor: "{colors.iris-on}"
    rounded: "{rounded.control}"
    padding: "4px 13px"
    height: "34px"
  button-secondary:
    backgroundColor: "{colors.control-dark}"
    textColor: "{colors.ink-primary-dark}"
    rounded: "{rounded.control}"
    padding: "4px 13px"
    height: "34px"
  nav-item-active:
    backgroundColor: "{colors.nav-active-dark}"
    textColor: "{colors.ink-primary-dark}"
    rounded: "{rounded.control}"
    padding: "8px 10px"
    height: "36px"
---

# Design System: Caliber

## Overview

**Creative North Star: "The Quiet Instrument"**

A good instrument has a neutral body and colored needles. Caliber works the same way. The window and the lists are neutral, so the readings, the states, and the next action stand out. The app should feel like a part of Windows that somebody took care of: precise, calm, and fast to read.

**Key characteristics:**

- **The frame is quiet, the data is not.** The window, the lists, and ordinary buttons are neutral. Readings, amounts, live states, and the primary action have color.
- **One sheet in a frame.** The titlebar and the rail are the frame. The work sits on one inset sheet with rounded corners.
- **Related rows share a surface.** A list of settings or results is one group with hairlines between its rows.
- **Values first.** Numbers are the largest text in a row, and the important ones have the color of what they measure. Their labels are small and quiet.
- **Live states are lit.** What is running, active, or failed is a tinted pill in the color of the state. What is off or not set stays gray.
- **Five states.** Every view models `loading`, `ready`, `empty`/`disabled`, `degraded`, and `error`.

The tokens live in [`src/shared/ui/tokens.css`](src/shared/ui/tokens.css). That file is authoritative for exact values. [`tokens.test.ts`](src/shared/ui/tokens.test.ts) reads it and checks contrast in both themes.

## Colors

The palette uses OKLCH, `light-dark()`, and `color-mix(in oklab, ...)`. Every neutral has hue 268 and almost no chroma.

### Neutral

- **Chassis** (`--chassis`): titlebar and navigation rail. The native window colors in `src-tauri/src/runtime/windows.rs` and `tauri.conf.json` match it, so the window never flashes a different tone. A test compares them.
- **Surface** (`--surface`): the sheet.
- **Group** (`--group`): lists, tables, and empty states on the sheet.
- **Raised** (`--surface-raised`): overlays only, such as dialogs and popovers.
- **Fill** (`--fill`, `--fill-hover`): segmented tracks, chips, the empty part of a bar, and disabled primary buttons.
- **Control** (`--control`, `--control-hover`, `--control-edge`): secondary buttons. The edge is a hairline with one pixel of light at the top in the dark theme.
- **Hairlines** (`--border-subtle`, `--border-default`, `--border-strong`): group and row edges, input edges, and the boundary of a switch that is off.
- **Grid** (`--grid-minor`, `--grid-major`): chart rules only.
- **Ink** (`--ink-primary`, `--ink-secondary`, `--ink-muted`): values and names, descriptions, and labels.

### Iris

The one accent. It means "this is the action", "this is on", or "this much".

- `--accent-solid` fills the primary button (`--primary`), a control that is on or checked, and the bar of an amount, such as used drive space. It carries white content (`--accent-on-solid`).
- `--accent` is the same hue for text and thin marks: the icon of the current section, a port number, the size of what is selected.
- `--focus-ring` is iris in both themes.

### Series

`--series-cpu` (indigo), `--series-gpu` (green), `--series-memory` (rose), and `--series-fps` (sky) identify a channel everywhere it appears: the line, its end dot, the table key, thread bars, and Mini Mode labels. A series color never means good or bad.

`--value-cpu`, `--value-gpu`, `--value-memory`, and `--value-fps` are the same hues for numbers, at 4.5:1. Use them for the main reading of a channel wherever it appears, such as the total CPU in Processes or the memory of startup apps. A reading past its limit takes the status color instead.

Check a change of these four as a set. Every pair needs an OKLab ΔE of at least 15 with full color vision and at least 8 with deuteranopia and protanopia, in both themes.

### Status

`--signal-ok`, `--signal-info`, `--signal-warn`, and `--signal-danger` report state. A status always pairs its color with text, an icon, or a shape.

### Named rules

- **The Meaning Rule.** A color carries a reading, an amount, a state, or the next action. If you cannot say which one, remove it.
- **The One Voice Rule.** In a row, color one thing: the state or the value. Names, descriptions, and paths stay ink.
- **The Quiet Danger Rule.** A destructive row action is neutral until hover or focus. Solid red appears only on the confirming button of a dialog. When a dialog offers a safer choice first, that choice is the primary button and the destructive one is red text on a secondary button.
- **The Disabled Is Neutral Rule.** A disabled primary button turns into a plain fill.
- **The Oklab Mixing Rule.** Mix translucent tints in oklab. Neutral mixes in oklch can shift toward pink.

## Typography

**UI:** `Geist Variable`, then `Segoe UI Variable`, `system-ui`.
**Code:** `Geist Mono Variable`, then `Cascadia Mono`, `Consolas`.

Geist is a variable font, so `font-medium` is 460 and `font-semibold` is 555. The standard 500 and 600 look heavy on a dark, dense screen.

Windows sets its own body text at `14px`, so controls and descriptions here do too. Sizes are at 100% interface size.

- **Title** (semibold, `1.5rem`): the page `<h1>`. It matches the navigation item that opened it. The description under it is `0.875rem` in muted ink.
- **Metric** (semibold, `1.3125rem`): the current value of a channel.
- **Section** (semibold, `1rem`): groups inside a page.
- **Body** (regular or medium, `0.9375rem`): row names. Controls, descriptions, and table cells use `0.875rem`. Running text is capped at `65ch`.
- **Label** (medium, `0.8125rem`, `text-xs`): units, chips, and status text. This is the smallest size. Mini Mode is the exception: it keeps `0.75rem`, because its text drops out at measured widths.
- **Code** (regular, `0.875rem`, or `text-xs` for a path under a name): paths, commands, IDs, and error codes.

### Named rules

- **The Mono Is Code Rule.** Monospace is for paths, commands, identifiers, and error codes. Numbers use the UI face with `tabular-nums`.
- **The No-Eyebrow Rule.** No small label above a heading, and no uppercase labels.
- **The Tabular Numerals Rule.** Every number that can change uses `tabular-nums`.

## Layout

The primary target is a 15.6-inch laptop: `1920×1080` at `125%–150%` scaling.

- **`main`:** `1200×720` by default, `720×480` minimum, clamped to the work area.
- **Titlebar:** `48px`, with the brand, rail toggle, command search, Session Mode, Mini Mode, and caption buttons.
- **Navigation rail:** modules at the top, Audit Log and Settings pinned to the bottom, then the Standard User footer. It collapses to icons below `840px`.
- **Sheet:** inset by `8px` at the right and the bottom. It is a container query context (`workspace`). Use container variants for component layout, not viewport breakpoints. The measure is capped at `1400px`.
- **`palette`:** `640×420`, centered.
- **`mini`:** `664×64` by default, `500–820px` wide.

### Interface size

Windows already scales the app for each display. On top of that, Settings offers 90%, 100%, 110%, and 125%, and `Ctrl` with `+`, `−`, or `0` does the same. It zooms the WebView of `main` and `palette` (`useInterfaceScale`), so every length, breakpoint, and plot follows. Mini Mode keeps its own size and width.

At 125% the smallest window has only `576×384` CSS pixels. Check new layouts at that size.

### Alignment

Rows that share a kind of value share a column. Header labels, values, and rules align with the page heading. A numeric column is right-aligned.

## Elevation & depth

Depth comes from small steps of lightness: chassis, sheet, group, control. Only overlays float, with a hairline ring and a layered shadow (`--shadow-overlay`): dialogs, popovers, select menus, and the Command Palette. The sheet and the buttons have a shadow of `1–3px` that only sharpens their edge.

A running Session Mode tints the border of the sheet and of the Mini Mode pill in the color of the mode.

Scrollbars are a slim thumb without arrow buttons. Contrast themes keep the Windows scrollbar.

## Shapes

- Controls and inputs: `8px`. A selected segment inside a track: `6px`.
- The sheet, groups, and overlays: `12px`. Transparent windows (`palette`, `mini`): `16px`.
- Full pills are for switches, dots, and short status chips.

## Components

### Plot (`TelemetryScope`)

- Time runs from left to right and ends at **Now**. The percent scale hangs in the page margin, so the plot aligns with the heading.
- The grid has horizontal hairlines only. Time is a tick scale on the baseline, with a longer tick at each label.
- Lines use monotone cubic segments. They pass through every sample and never overshoot, so a drawn peak is a real peak.
- Only the primary line has an area under it. Areas on top of each other mix into a color that means nothing.
- Each line ends in a dot, its current value, and its name. The text is ink and the dot carries the color. The labels move apart when lines meet.
- Pointing at the plot, or pressing the arrow keys on it, moves a cursor. The table then shows the values of that second.
- A missing sample breaks the line. It is never drawn as zero.

### Channel table (`ChannelTable`)

- One row per channel, one column per kind of value: Now, Average, Peak, Temperature, Power, Detail.
- Rows are tabs. The selected row opens its detail below the table.
- The window is one minute, the same as the plot.
- The Now value has the color of its channel. At 80% load it turns into a warning, at 92% into an alarm.
- The FPS row shows its series color while capture works, and a status dot when it does not.

### Group (`.caliber-ledger`)

A list of settings or results on `--group`: a hairline border, hairlines between rows, name and description on the left, one control on the right. If one row has an icon, every row of that group has one, in the same column. Do not nest a group in another group.

### Selection Bar

Appears only while rows are selected for a bulk action, and sticks to the bottom of the sheet: count and size on the left, Clear and the primary action on the right. It is an overlay on the list, and keyboard focus always scrolls to a row above it. Notices move up so they never cover its buttons.

### Tables

A table is a group. Its header is sticky and opaque, and pinned cells use the same `--group` color as the rows. Row actions are neutral icon buttons pinned to the right edge. A setting at its default is quieter than one that was changed.

In Processes, CPU and memory have a tint of their series color that gets stronger with the load, so heavy processes stand out while the list moves. From 20% CPU the tint is a warning, from 60% an alarm.

### Buttons (`.caliber-btn`)

- **Primary** (`.caliber-btn-primary`): iris. At most one per view region.
- **Secondary** (`.caliber-btn`): `--control` with a hairline edge.
- **Quiet** (`.caliber-btn-quiet`): text until you point at it. Use it for repeated row actions.
- **Danger** (`.caliber-btn-danger`): solid red, in confirmation dialogs only.

A button is `34px` high, `.caliber-btn-sm` is `30px`, and `.caliber-btn-icon` is square. Utilities on a button can set its width or the danger text color, but never its height or its resting fill.

### Fields (`.caliber-input`, `.caliber-select`, `.caliber-check`)

A field has a hairline edge that turns iris on focus. Where WebView2 supports `appearance: base-select`, a select opens a menu in the style of the app. Older versions open the Windows menu.

### Status pill (`StatusPill`)

A dot or icon and a few words on a 12% tint of the state: green for running, active, and applied; blue for information; orange for degraded; red for failed; gray for off. It can carry the readings of that state, such as `Running · 402 MB · 0.7% CPU`. Static facts, such as the source of a startup entry, use a gray chip instead.

### Bars

Drive space, folder sizes, scan progress, and the battery use an `8px` bar on `--fill`, next to the number it draws. The bar is iris for an amount and green for a battery. It turns orange and then red near the limit, together with the number.

### Notice (`.caliber-notice`)

A message that stays on the page, such as a missing sensor or an incomplete scan. The surface is neutral, and only the edge and the icon have the tone. `ErrorBanner` is the exception: a failed action gets a red fill.

### Segmented control (`SegmentedControl`)

A `--fill` track with a sliding `--segment` thumb: white in light, a lifted tone in dark. Use it for modes and filters with two to five options.

### Switch (`Switch`)

Iris track with a white thumb when on, `38×22px`. Outlined track when off, so state does not depend on color.

### Mini Mode (`MiniShell`)

- CPU and GPU show load, temperature, and power. Memory shows its share and used/total. FPS and battery follow.
- A GPU that Windows powered down shows `Asleep` in the muted ink instead of its values.
- Click-through mode removes every button, thins the background, and shows the shortcut that turns it off.
- The pill can lie on any game, so its text must keep 4.5:1 over black and over white. The background stays at least 88% opaque, and the labels use `--label-*`: the series color with 36% ink.
- When the pill gets narrower, text leaves in a fixed order: names, temperatures, the memory total, the memory amount, then the battery. Load and FPS always stay. Power goes last, and only below the 500px minimum, which a larger Windows text size can reach: it makes the window smaller in CSS pixels.

### States (`ModuleStateView`)

- `loading`: a skeleton that matches the final layout.
- `empty` / `disabled`: one heading, one sentence, and one action on a group surface.
- `degraded`: a notice. The content below stays usable.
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

- Don't put a group inside a group, or a box around a single value.
- Don't color a label, a border, or a card to make a screen less plain. Color the value or the state.
- Don't add a colored bar to one side of a rounded box.
- Don't hardcode hex colors in components.
- Don't show a spinner where a skeleton fits.
