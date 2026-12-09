---
name: Caliber
description: Local-first Windows System Workbench — Swiss Precision Foundry visual system
colors:
  precision-cobalt-dark: "oklch(0.695 0.148 250)"
  precision-cobalt-light: "oklch(0.495 0.175 255)"
  precision-cobalt-solid-dark: "oklch(0.555 0.175 254)"
  precision-cobalt-solid-light: "oklch(0.485 0.18 255)"
  mineral-basalt-chassis: "oklch(0.14 0.004 255)"
  mineral-basalt-surface: "oklch(0.172 0.005 255)"
  mineral-basalt-raised: "oklch(0.206 0.006 255)"
  mineral-basalt-well: "oklch(0.122 0.004 255)"
  warm-stone-chassis: "oklch(0.952 0.003 95)"
  warm-stone-surface: "oklch(0.996 0.001 95)"
  warm-stone-raised: "oklch(1 0 0)"
  warm-stone-well: "oklch(0.928 0.004 95)"
  ink-primary-dark: "oklch(0.955 0.003 255)"
  ink-secondary-dark: "oklch(0.765 0.006 255)"
  ink-muted-dark: "oklch(0.635 0.006 255)"
  ink-primary-light: "oklch(0.175 0.006 255)"
  ink-secondary-light: "oklch(0.395 0.006 255)"
  ink-muted-light: "oklch(0.485 0.006 255)"
  signal-ok-dark: "oklch(0.735 0.145 155)"
  signal-warn-dark: "oklch(0.79 0.145 78)"
  signal-danger-dark: "oklch(0.705 0.18 22)"
  signal-info-dark: "oklch(0.73 0.13 225)"
typography:
  metric:
    fontFamily: "Geist Variable, Segoe UI Variable, system-ui, sans-serif"
    fontSize: "1.75rem"
    fontWeight: 500
    lineHeight: 1.15
    letterSpacing: "-0.03em"
  title:
    fontFamily: "Geist Variable, Segoe UI Variable, system-ui, sans-serif"
    fontSize: "1.25rem"
    fontWeight: 600
    lineHeight: 1.3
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
    letterSpacing: "0em"
  label:
    fontFamily: "Geist Variable, Segoe UI Variable, system-ui, sans-serif"
    fontSize: "0.75rem"
    fontWeight: 500
    lineHeight: 1.3
    letterSpacing: "0.04em"
  code:
    fontFamily: "Geist Mono Variable, Cascadia Mono, ui-monospace, monospace"
    fontSize: "0.8125rem"
    fontWeight: 400
    lineHeight: 1.45
    letterSpacing: "0em"
rounded:
  xs: "5px"
  sm: "6px"
  md: "8px"
  lg: "12px"
  xl: "16px"
  pill: "9999px"
spacing:
  xs: "4px"
  sm: "8px"
  md: "12px"
  lg: "16px"
  xl: "20px"
  2xl: "28px"
components:
  button-primary:
    backgroundColor: "{colors.precision-cobalt-solid-dark}"
    textColor: "#fcfdff"
    rounded: "{rounded.md}"
    padding: "6px 14px"
  button-secondary:
    backgroundColor: "{colors.mineral-basalt-raised}"
    textColor: "{colors.ink-primary-dark}"
    rounded: "{rounded.md}"
    padding: "6px 12px"
  workspace-sheet:
    backgroundColor: "{colors.mineral-basalt-surface}"
    textColor: "{colors.ink-primary-dark}"
    rounded: "{rounded.lg}"
    padding: "20px"
  nav-item-active:
    backgroundColor: "{colors.mineral-basalt-raised}"
    textColor: "{colors.ink-primary-dark}"
    rounded: "{rounded.md}"
    padding: "7px 10px"
---

# Design System: Caliber

## Overview

**Creative North Star: "Swiss Precision Foundry"**

Caliber is designed like a calibrated desktop instrument—quiet, tactile, and immediately legible under long daily engineering sessions. Rather than decorative SaaS cards or neon-indigo dark themes, visual hierarchy comes from mineral-tinted surface steps, one-device-pixel optical hairlines, crisp tabular typography, and disciplined spatial alignment.

The workspace borrows the structural composure of Linear and Apple Pro tools while remaining unmistakably native to Windows 11. A frameless 44px unified titlebar integrates the centered Command Palette trigger (`Alt+Space`), a collapsible navigation rail adapts automatically for 15.6-inch laptops and half-screen snap layouts, and an elevated inset workspace sheet anchors every module cleanly.

**Key Characteristics:**
- Mineral neutral architecture: Basalt dark and Warm Stone light surfaces with zero blue-purple AI cast.
- Action-only color discipline: Precision Cobalt appears exclusively on active focus rings, toggled switches, and primary actions—never on inactive chrome or sidebar icons.
- Offline-first typography: Self-hosted `Geist Variable` and `Geist Mono Variable` with `tabular-nums` on every changing metric and timestamp.
- Hardware-calibrated states: Every view explicitly models `loading` (layout-matching shimmer skeleton), `ready`, `empty`/`disabled` (Zero-Cost notice), `degraded` (inline banner), and `error` (structured code + recovery).

## Colors

The palette is built in OKLCH with CSS `light-dark()` and `color-mix(in oklab, ...)` so neutrals remain optically balanced across Dark, Light, System, and Windows Forced Colors modes without Chromium low-chroma hue drift.

### Primary
- **Precision Cobalt** (`--accent`, `--accent-solid`): Reserved exclusively for primary CTA fills, checked switches, active focus outlines, and text selection highlights. Separate solid-fill and ink/ring lightness steps guarantee WCAG AA contrast (`>= 4.5:1`) in both Dark and Light themes.

### Neutral
- **Mineral Basalt / Warm Stone Chassis** (`--chassis`): Outermost frameless window frame and navigation rail backdrop.
- **Inset Workspace Sheet** (`--surface`): Primary content sheet floating inside the chassis with a 1px hairline border and top specular rim.
- **Elevated Control Surface** (`--surface-raised`, `--surface-hover`, `--surface-active`): Grouped preference lists, active navigation items, ledger tables, and interactive buttons.
- **Recessed Well** (`--well`): Segmented control tracks, keycaps, monospace path badges, and disabled state wells.
- **Optical Hairlines** (`--border-subtle`, `--border-default`, `--border-strong`, `--specular-top`): Subtle 1px structural boundaries paired with a top-edge specular highlight (`--specular-top`).
- **Ink Hierarchy** (`--ink-primary`, `--ink-secondary`, `--ink-muted`): High-contrast primary copy, calm secondary descriptions, and AA-verified muted metadata.

### Semantic Signals
- **Signal OK** (`--signal-ok`): Active running modules and applied audit actions.
- **Signal Info** (`--signal-info`): Dry-run previews and read-only informational badges.
- **Signal Warn** (`--signal-warn`): Degraded module health, recovered configs, and active power cautions.
- **Signal Danger** (`--signal-danger`): Unrecoverable or permission errors, failed audit entries, and window close hover.

### Named Rules
**The Action-Only Accent Rule.** Never color inactive navigation icons, static badges, or decorative chrome with `--accent`. Color earns its pixels strictly by signaling live state, keyboard focus, or primary action.

**The Oklab Mixing Rule.** All dynamic tints and translucent fills use `color-mix(in oklab, ...)`—never `in oklch` on neutrals—to prevent Chromium's low-chroma powerless-hue pink shift.

## Typography

**UI Sans:** `Geist Variable` (fallback: `"Segoe UI Variable"`, `"Segoe UI"`, `system-ui`, `sans-serif`)  
**Technical Mono:** `Geist Mono Variable` (fallback: `"Cascadia Mono"`, `"Consolas"`, `ui-monospace`, `monospace`)

**Character:** Crisp geometric neo-grotesque clarity optimized for Windows ClearType at 13–14px desktop density (floor 12px for metadata/badges), paired with a matching monospace voice strictly for technical identifiers, timestamps, paths, error codes, and keycaps.

### Hierarchy
- **Metric** (`500`, `1.75rem`, `line-height: 1.15`, `letter-spacing: -0.03em`): Live numeric readouts with `font-variant-numeric: tabular-nums`.
- **Title** (`600`, `1.25rem`, `line-height: 1.3`, `letter-spacing: -0.02em`): Primary view `<h1>` headings (`tabIndex={-1}` for View Transitions focus routing).
- **Section** (`600`, `0.9375rem`, `line-height: 1.4`): Grouped settings and module sub-headings.
- **Body / UI** (`400`/`500`, `0.875rem`, `line-height: 1.45`): Default desktop control density; prose descriptions capped at `65ch`; dense table cells and secondary descriptions at `0.8125rem`.
- **Label / Micro** (`500`, `0.75rem`, `line-height: 1.3`, `letter-spacing: 0.04em`): Rail group headers, table column headers, badges, and keycap labels.
- **Code / Data** (`400`, `0.8125rem`, `line-height: 1.45`): Monospace paths, error codes, audit actions, and timestamps.

### Named Rules
**The No-Eyebrow Rule.** Never place uppercase kicker/eyebrow labels above `<h1>` or `<h2>` headings. Pair status context inline beside the heading instead.

**The Tabular Numerals Rule.** Every live metric, count badge, version tag, and UTC timestamp carries `tabular-nums` so numbers never jitter laterally during updates.

## Layout

Caliber targets **15.6-inch laptops (`1920×1080` at `125%–150%` Windows scaling)** as its primary ergonomic baseline while scaling cleanly to ultrawide monitors and half-screen Windows Snap layouts:

- **Default `main` Window:** `1200×720` (`minWidth: 720`, `minHeight: 480`), calibrated for 15.6" 1080p @ 125% scaling (`1536×816` work area) and automatically clamped to the active monitor work area on startup so 150% displays (`1280×672`) stay cleanly above the taskbar.
- **Unified Frameless Titlebar:** Fixed `44px` (`h-11`) drag region housing brand mark, sidebar toggle (`Ctrl+B`), centered Command Palette trigger (`Alt+Space` / `Ctrl+K`), quick Mini toggle, and crisp Windows 11 caption controls.
- **Responsive Navigation Rail:** `224px` (`w-56`) expanded, auto-collapsing smoothly (`180ms`) to `48px` (`w-12`) icon rail below `840px` viewport width (plus manual toggle).
- **Inset Workspace Sheet:** Floats inside an `8px` outer chassis frame, exposes CSS container context (`container: workspace / inline-size`), caps inner workbench measure at `1240px`, and reserves scrollbar width with `scrollbar-gutter: stable` + `overscroll-behavior: contain`.
- **Auxiliary Windows:** `palette` (`640×420` centered transparent overlay) and `mini` (`560×64` compact always-on-top instrument pill).

## Elevation & Depth

Depth is communicated primarily through **tonal surface steps and 1px optical hairlines**, never through stacked drop shadows on flat cards.

- **Inset Sheet Specular Rim** (`box-shadow: inset 0 1px 0 var(--specular-top)`): Subtle top-edge light catch separating the workspace canvas from the outer chassis.
- **Control Lift** (`--shadow-control`): Whisper-light 1px shadow reserved for active segmented control thumbs, switch knobs, and active rail pills.
- **Floating Overlay Shadow** (`--shadow-overlay`): Deep ambient shadow reserved strictly for top-layer overlays (`PaletteShell`, native `<dialog>`, `[popover]`).

### Named Rules
**The Single-Elevation Rule.** Declare elevation once per surface—either a crisp 1px border (flat/grouped panels) or an ambient shadow (floating overlays). Never combine heavy borders with wide soft shadows into ghost cards.

## Shapes

- **Inset Workspace Sheet:** `12px` (`0.75rem`) with progressive `corner-shape: squircle`.
- **Grouped Lists & State Panels:** `12px` (`rounded-xl`) outer container with crisp `1px` inner hairline dividers.
- **Controls, Inputs & Nav Items:** `8px` (`rounded-lg`) for unified tactile click targets.
- **Keycaps & Code Chips:** `5px–6px` (`rounded-md`) compact mechanical silhouette.
- **Switches, Status Dots & Outcome Pills:** Full pill (`9999px`) reserved strictly for small indicators and toggles.

## Components

### Navigation Rail & Titlebar
- Frameless `40px` unified header with drag region and centered Command Trigger pill (`Search commands, ports, power...` + `Alt+Space`).
- Rail splits `Workbench` (`Monitor`, `Power`, `Processes`, `Hygiene` with live `StatusDot`) and `System` (`Audit Log` with count badge, `Settings`). Active item lifts onto `--surface-raised` with subtle hairline border; inactive icons stay muted.

### Tactile Switch (`Switch`)
- Authentic desktop toggle (`40×22px` pill track, `16×16px` white thumb translating `18px` over `150ms` snappy easing). Checked state fills with `--accent-solid`; busy/disabled states lower opacity and prevent double clicks.

### Segmented Control (`SegmentedControl`)
- Recessed `--well` track hosting equal-width buttons with a single sliding `--surface-raised` indicator thumb animated via `transform` (`180ms`).

### Status Indicators (`StatusDot` & Outcome Pills)
- Shape + color dual encoding (WCAG 1.4.1): `disabled` renders as a hollow ring, `running` as solid emerald, `degraded` as amber, `error` as crimson; audit outcomes pair leading icons with concise labels.

### 5-State Module Wrapper (`ModuleStateView`)
- `loading`: Layout-matching compositor-only shimmer skeleton (`transform: translateX`), never a centered spinner.
- `empty` / `disabled`: Dashed calm well with squircle icon tile, Zero-Cost badge when disabled, and single primary button.
- `degraded`: Full-bordered warm-tinted inline banner allowing degraded content to remain accessible below.
- `error`: Full-bordered danger-tinted alert with monospace `ErrorCode` badge, technical detail block, and recovery action.

### Motion & Top-Layer Primitives
- View switches use `document.startViewTransition()` (`130ms` out / `180ms` exponential in, disabled under `prefers-reduced-motion: reduce`) with mandatory focus routing to the incoming `<h1>`.
- Destructive confirmations and flyouts use native `<dialog>` / `[popover]` animated via `@starting-style`, `transition-behavior: allow-discrete`, and `overlay`.

## Do's and Don'ts

### Do:
- **Do** use `Geist Variable` and `Geist Mono Variable` self-hosted offline—never load external font CDNs.
- **Do** keep every interactive transition within `120–180ms` and strictly tied to state feedback.
- **Do** pair every status color with shape, icon, or text so state survives color-vision deficiency and Windows Forced Colors Mode.
- **Do** use grouped hairline lists (`divide-y`) for preferences and structured tables for logs/processes.
- **Do** test layouts at `720px` (split-screen snap), `1200×720` (15.6" laptop @ 125% default), and `1440px+`.

### Don't:
- **Don't** reintroduce navy-indigo (`#07080f` / `#6366f1`) or hardcode hex colors inside components.
- **Don't** draw one-sided accent bars (`border-l-2` / `border-inline-start`) on rounded cards or alerts.
- **Don't** place uppercase eyebrow/kicker labels above view or section headings.
- **Don't** render spinners in place of layout skeletons or rectangular text buttons in place of toggle switches.
- **Don't** nest bordered cards inside bordered cards.
