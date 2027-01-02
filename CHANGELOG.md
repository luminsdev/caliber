# Changelog

All notable user-facing changes to **Caliber** are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [1.2.0] - 2027-01-02

Delivers a unified neutral visual system with interface sizing, read-only Space Explorer with growth history and cancellable scans, graceful window Close and port owner context in Processes, Windows sign-in launch, click-through Mini Mode, native Windows CPU package power and laptop GPU sleep awareness, and extensive runtime, safety, and UI reliability hardening.

### Changed

- **New Look for the Whole App:** Caliber now has one calm design in every screen. The window and the lists are neutral, and color marks what matters: readings, drive space, what is running, and the next action. Your work sits on one sheet, related rows share a group, and values are larger than their labels. The light theme is a neutral white and no longer looks yellow. Navigation, item names, and features stay where they were.
- **Larger Text and Controls:** Text, icons, buttons, and switches are one step larger in the main window and the Command Palette. Body text now has the same size as in Windows.
- **Heavy Processes Stand Out:** In Processes, CPU and memory have a tint that gets stronger with the load.
- **Monitor Redrawn:** Smooth lines over the last minute end in their current value and name. A table below shows now, average, peak, temperature, and power for CPU, GPU, Memory, and FPS. Pointing at the plot, or pressing the arrow keys on it, shows the values of that second in the table.
- **Mini Mode Shows Power and Memory Amounts:** CPU and GPU show their power draw next to load and temperature, and RAM shows used/total next to its share. The pill is wider by default and drops the least important text first when you make it narrower.
- **Hygiene Has Three Tabs:** **Clean Up** finds caches and build folders and is the only place that deletes. **Space** ranks what fills the drive and never deletes anything. **Startup** is the former Startup Manager. Each tab scans on its own and keeps its own results, and what you select for cleanup stays in a bar at the bottom of the window.

### Added

- **Interface Size:** Settings has a new choice of 90%, 100%, 110%, and 125% for the main window and the Command Palette, on top of the Windows display scale. `Ctrl` with `+`, `−`, or `0` works too. Mini Mode keeps its own size.
- **See What Grew:** Space Radar compares each folder with an earlier scan and shows the change, such as `+3.2 GB`, and what it sees for the first time. **Grew most** puts the biggest increases first. Caliber keeps the sizes of two scans in one small local file, writes it only when a scan you started completes, and never scans in the background.
- **All Drives and What Was Not Measured:** Space shows the capacity of every fixed drive. Below the results it names the folders that Space Radar leaves out, such as `Documents` or `AppData\Local\Programs`. Click one to look inside. It also says how many folders Windows did not let Caliber read.
- **CPU Power Without Extra Software:** Monitor and Mini Mode show how many watts the CPU package draws, read from the energy meter built into Windows. It needs no HWiNFO64, driver, or administrator rights. PCs that do not have this meter still show the value when HWiNFO64 is running. Exact CPU temperatures still need HWiNFO64.
- **Look Inside a Large Folder:** Open a Space Radar row, or choose any local folder with **Analyze Folder...**, to see its subfolders and largest files ranked by size, with their share of the folder. Click a subfolder to go in and press `Backspace` to go up. It is read-only: you can open a path in File Explorer or copy it, but not delete it. Whole drives, Windows, Program Files, links, and network folders are left out.
- **Close an App Before You Terminate It:** Apps with a window now offer **Close** in Port Finder, Processes, and File Locks. It works like the app's own close button, so the app can ask you to save first. Caliber waits and tells you when the app has closed, and never terminates it by itself. **Terminate** stays available as a separate choice, and the dialog shows how many child processes it would leave running.
- **Know Which `node.exe` Owns a Port:** Port Finder shows the command line and the parent process of each listener, and a button that jumps to its row in Processes. The filter also searches both. What Windows does not let Caliber read is marked as unavailable, and a parent that has exited is never confused with a newer process that got the same PID.
- **Start with Windows:** Turn on **Start when you sign in to Windows** in Settings, and Caliber opens in the system tray, without a window, each time you sign in. It is off by default and needs no administrator rights. Windows keeps this setting, so Settings, Startup Manager, and Task Manager always agree. You can undo a change from the Audit Log, and uninstalling Caliber removes the entry.
- **Suggested Project Folders:** While no project folder is set, Clean Up offers common ones that exist on your PC, such as `C:\Dev` or `source\repos`. Caliber adds a folder only when you pick it.
- **Click Through Mini Mode:** Press `Ctrl+Alt+M`, or use the button on the pill or the tray menu, to let clicks pass through Mini Mode to the game or app below it. Mini Mode shows the shortcut that turns this off, and always opens clickable. Caliber holds the shortcut only while Mini Mode is open. If another app already uses it, Caliber takes `Alt+Shift+M` instead, and the tray menu always works.
- **Live Progress and Cancel for Hygiene Scans:** A scan now shows which location it is measuring, how many are done, and each result as soon as it is ready. **Cancel** stops it within a second and keeps the locations that were already measured. Results also stay when you open another section before a scan or cleanup ends.

### Fixed

- **An Idle Laptop GPU Can Sleep:** Caliber read the NVIDIA GPU every second, which woke it again and again, even from the tray, and used battery for nothing. It now asks Windows for the power state first and leaves a sleeping GPU alone, also when Caliber starts. Until an app uses the GPU, Caliber does not load the NVIDIA library, which saves about 20 MB of memory. Monitor and Mini Mode show **Asleep**, and the readings return within a few seconds after an app starts to use the GPU.
- **Readable Buttons in Windows Contrast Themes:** With a contrast theme turned on, the text of primary buttons such as **Clean Selected** and **Close App** was hidden behind a plate in the background color.
- **Closing Space During Folder Selection:** A folder chosen after you left the Space tab is no longer measured in the background.
- **A Failed Start Says Why:** When Caliber could not start, for example because `config.json` came from a newer version, it ended without a word. It now shows the reason and the folder with its settings and logs.
- **Opening Caliber Twice:** Starting Caliber while it is already running now brings up the running window without starting every module a second time first.
- **Room for Larger Text:** With a larger **Text size** in Windows, Port Finder still shows the process that owns each port, and the Audit Log keeps its Undo button in view. Mini Mode drops the watts before it cuts off RAM or FPS.
- **Honest While Loading:** The Audit Log no longer says that nothing was recorded while it is still reading, and the sidebar no longer counts modules before it knows them.
- **Mini Mode Opens on the Main Display:** With several displays, the first opening of Mini Mode could land on a secondary one. After that it still returns to where you left it.
- **Nothing in Front of the Button You Need:** A notice no longer covers **Clean Selected** when the Clean Up list is scrolled to its end. The Mode menu and the other small panels now close when you move on with Tab, instead of hiding the button that has focus.
- **The Monitor Chart Keeps Real Time:** After Caliber had been in the tray, where it measures every 5 seconds, the chart squeezed up to five minutes into the minute it shows, so a spike marked `-30s` could be minutes old. The same happened after you changed the interval or the PC woke up. Each value now sits at the time it was measured, time asleep stays empty, and **Average** and **Peak** cover only what the chart shows.
- **Calmer Command Palette:** The search field no longer has a heavy frame inside its own row. With a contrast theme, the selected command now has a frame.
- **Buttons Answer to the Words They Show:** Voice Access can now press the search bar, **Specs**, and the copy buttons in Space by their visible text.
- **GPU Readings Without a Load Value:** The driver of an idle laptop GPU reports temperature and power but no load. Mini Mode now keeps showing what it reports, and Monitor says why the load is missing.
- **Nothing Cut Off in Small Windows:** The Audit Log shows the result and the Undo button of every action without scrolling sideways. The load per thread in Monitor fills even rows for any number of threads.
- **Process Groups Ignore Reused PIDs:** Windows gives the PID of a closed process to a new one. An app left behind by a closed parent no longer appears under the unrelated process that got its PID, and is no longer counted in its CPU and memory or put into Efficiency Mode with it. This applies to the process tree, Top Active in Monitor, and startup app footprints.
- **Space Radar Counts Large Folders Completely:** Folders with more than 150,000 items or very deep nesting, such as big pnpm and uv stores, no longer show a size that is too small.
- **Turning Off Hygiene No Longer Waits:** Disabling Hygiene or quitting Caliber stops a running scan at once instead of waiting for it. A running cleanup stops before its next step and is still recorded in the Audit Log.
- **CPU Temperature From Windows in Every Language:** Without HWiNFO64, Monitor can show the temperature of a Windows thermal zone. Caliber looked for the zones by their English name only, so on Windows in another language this reading could be missing.
- **When HWiNFO64 Stops Sharing:** The free version of HWiNFO64 turns off Shared Memory Support after 12 hours. Caliber could then report Monitor as degraded because of an unsupported data layout. It now falls back to the Windows thermal zone if you allow it, or asks you to turn sharing on again. A lasting sensor problem is written to the log once instead of with every reading.
- **Too Large for the Recycle Bin:** When a selected folder does not fit into the Recycle Bin, or its drive has none, Caliber leaves it in place and says why. Windows used to ask whether to delete it permanently, and Caliber then reported it as moved to the Recycle Bin.
- **Permanent Delete Handles Nested Links Safely:** Permanently deleting folders that contain nested symlinks or directory junctions (such as pnpm `node_modules` inside `%TEMP%`) now unlinks those nested links cleanly without ever following them into their targets, stops mid-folder when cancelled, and reports the actual bytes freed when a locked file leaves part of a folder behind.
- **One GPU at a Time From HWiNFO64:** On a PC with a graphics card and a second GPU in the processor, Monitor could mix the readings of both, for example the name of the card with the load of the other GPU. It now shows the graphics card only. The core clock is no longer replaced by another clock of the same card.
- **Projects You Still Work On Are Not Stale:** Clean Up judged a project by the date of its manifest, lock file, and `src` folder. Editing a file changes none of them, so a project could show as untouched for weeks and be selected together with the stale ones. Now the newest change to any project file counts. Build output and dependencies do not.
- **Cache Cleanup Keeps Sign-Ins and Settings:** Cleaning **AI Model Caches** also removed your Hugging Face sign-in, Accelerate settings, and LeRobot data such as calibrations. It now removes downloaded files only. Cleaning **Playwright Browsers** now keeps the browser profile of older Playwright MCP versions, with its signed-in accounts. **Maven Local Repository** now says that your own installed builds are not downloaded again.
- **Open Terminals Are Not Startup Apps:** A startup entry that runs a script through the full path of Command Prompt, PowerShell, or another Windows host no longer shows the memory and CPU of every open terminal as its own.
- **Clear Answer for a Folder That Cannot Be Scanned:** When you choose a whole drive, a network folder, a link, or a Windows folder as a project folder or an extra Space Radar folder, Caliber now says why it cannot use it right away. It used to save the folder and skip it in every scan. If a saved folder no longer exists, the scan now says so.
- **Undo Returns to the Right Power Plan:** When Windows or another app had changed the power plan while Caliber was running, Undo after a switch in Caliber went back to an older plan, or was missing. It now returns to the plan that was active just before the switch.
- **Smart Idle After Waking Up:** The time a PC was asleep no longer counts as idle time. A countdown that was running when the PC went to sleep starts over, instead of sending the PC back to sleep right after it wakes up.
- **Timed Keep Awake Ends on Time:** When the PC sleeps during a timed Keep Awake, for example because you closed the lid, and the time runs out meanwhile, Keep Awake now ends within half a minute after the PC wakes up. It used to stay on for the rest of the time.
- **Smart Idle Respects Other Apps' Sleep Locks:** Smart Idle no longer puts the PC to sleep while another app holds a system, display, or away-mode lock, and no longer turns the display off while another app keeps it on (for example during video playback). Background audio alone does not block display-off. If Windows does not report sleep locks, Smart Idle pauses and says so.
- **Row Actions Always Visible in Processes & Ports:** Terminate and the other row actions are no longer cut off in Port Finder, Processes, and File Locks at the default or minimum window size. The Actions column stays pinned to the right edge, the I/O and PID columns step aside in narrow windows unless the table is sorted by them, and long names keep priority over badges.
- **Honest Reclaimable Totals for Hard-Linked Packages:** The uv and Bun caches are no longer part of one-click **Safe** cleanup, because their files are shared with your Python environments and `node_modules`. They now appear in read-only Space Radar with `uv cache prune` and `bun pm cache rm`, and `clean uv` in the Command Palette opens Space Radar. pnpm-managed `node_modules` and project-local `.pnpm-store` folders still show their size, but are marked as shared and no longer count as reclaimable space.
- **Hygiene Results Stay Put:** Command Palette scans such as `clean cargo` and `clean safe` update only what they measured, instead of replacing the whole report, wiping streamed live rows, or cancelling a full scan in progress. After a cleanup, the dialog closes as soon as deletion ends and the rescan runs in the background. Items that were cleaned completely drop out of the list right away.
- **Windows-Compressed Files Counted & Inspected Properly:** CompactOS / Windows Overlay Filter (WOF) compressed regular files are no longer skipped by Space Radar, Folder Explorer, Clean Up, or File Locks, while symlinks, directory junctions, and cloud placeholders remain safely guarded.
- **Updater Cancel, Smart Idle Reset & Mini Mode Hotkey Reliability:** Cancelling an in-app update during signature verification stops cleanly without launching the installer; disabling Power resets any active Smart Idle countdown; failed session-mode switches sync in-memory state after rollback; rebinding the Command Palette shortcut no longer drops Mini Mode's click-through hotkey; and Monitor's Flight Recorder ignores stale pre-sleep spikes and wall-clock jumps.
- **Processes Stability & Narrow-Window Polish:** Eliminated a window-enumeration deadlock on quit or module disable and PID-reuse misattribution in File Locks; fixed `"Held while editing"` getting stuck after disabled row actions and made Retry show the loading state immediately; moved Monitor's FPS switch into its own column so it never overlaps **Power** at `720px` or in contrast themes; kept Startup Manager's **Running only** filter clearable on boot-tax errors; guarded Folder Explorer's picker and `Backspace` key; and cleared stale sign-in errors after a successful refresh.

## [1.1.2] - 2026-12-20

Ships verified manual 1-click **Download & Install** updates in `Settings -> About & Updates` with Ed25519 Minisign verification and publishes the first signed `.exe.sig` Windows NSIS release artifact.

### Added

- **Verified In-App Update Installer (`Settings -> About & Updates`):** Strictly user-initiated 1-click **Download & Install** over native Windows WinHTTP (`Win32_Networking_WinHttp`, zero background requests) with HTTPS-only manual redirect validation, strict GitHub release asset allowlisting, `O(1)`-memory streaming Ed25519 verification via `minisign-verify` with authenticated `version:`/`file:` anti-downgrade checks, live progress and cancellation controls, exclusive `.part` staging with gated startup cache cleanup, graceful `Open Release Page` fallback for unsigned releases, and clean `AppRuntime::shutdown()` + `AuditLog` (`shell` / `update.install`) handoff to the per-user NSIS installer (`/P /UPDATE /R`).

### Changed

- **Signed Release Pipeline (`.github/workflows/release.yml`):** Signs the Windows NSIS installer with Minisign Ed25519 (`pnpm exec tauri signer sign --app-version`) during tagged releases and publishes `<installer>.exe.sig` alongside `SHA256SUMS.txt` and `THIRD_PARTY_NOTICES.md`.

## [1.1.1] - 2026-12-19

Significantly reduces WebView2 memory footprint across cold start, active use, and system-tray idle states, eliminates redundant background IPC and rendering overhead, and hardens multi-window lifecycle concurrency.

### Changed

- **WebView2 Lifecycle & Tray Idle Memory:** Synchronized native WebView2 visibility with window hide, minimize, and restore transitions, suspended the hidden main WebView2 after 10 seconds in the system tray (`ICoreWebView2_3::TrySuspend`/`Resume`), deferred Command Palette creation until first open with automatic 5-minute idle teardown, and reclaimed Mini Mode immediately on dismiss after saving its position (`-24.8%` cold-start and `-35.0%` tray-idle Private Working Set in Release benchmarks).
- **Visibility-Gated Telemetry Routing:** Stopped broadcasting live monitor, power, audit, and incident updates to hidden windows, coalescing missed domain updates and resyncing the main window off the UI thread on restore without replaying stale audit toasts.
- **Monitor & Background Rendering Efficiency:** Removed per-second GPU compositor layer churn on per-core load bars, restricted oscilloscope and focus lens work to active channels, memoized `HardwareStatusBar` and shell callbacks, paused the hidden Keep Awake countdown timer, and bounded process icon and undo-notice caches.
- **Rust Telemetry & Collector Allocations:** Reused shared-memory buffers for read-only RTSS and HWiNFO64 reads, cached static CPU/GPU metadata once, skipped unused Prometheus snapshot updates when disabled, and compacted internal event-bus payloads.

### Fixed

- **Window Hide & Timer Concurrency:** Serialized Mini Mode and Command Palette hide/toggle transitions off the Windows UI thread, guarded idle/suspend timer scheduling against out-of-order cancellation races, and closed a restore-time event drop race on the main window.

## [1.1.0] - 2026-12-19

Adds manual GitHub Releases update checking via Windows WinHTTP, expands Command Palette/Tray/hotkey workflows, improves narrow `720px` responsiveness and titlebar ergonomics, upgrades accessibility and native top-layer UI transitions, and delivers shell/window reliability fixes since `v1.0.0`.

### Added

- **Manual Check for Updates (`Settings -> About & Updates`):** Strictly user-initiated GitHub Releases check over Windows WinHTTP (`Win32_Networking_WinHttp`, zero new crates, zero background requests) with automatic proxy resolution, HTTPS-only redirect blocking, a `256 KiB` response cap, strict SemVer 2.0.0 ordering, strict `github.com/luminsdev/caliber/releases` URL allowlisting, `SHA256SUMS.txt` reminder, and safe external browser launch.
- **Command Palette Enhancements:** Fuzzy command fallback, inline syntax hints, pinned active controls, grouped command sections, query clear button, untruncated inline error feedback, executing indicator, and a `quit` command.
- **System Tray Keep Awake & Quit Controls:** Added a tray Keep Awake submenu, click-to-toggle-off for the active Session Mode, surfaced tray action errors in the shell, and exposed `quitApp` IPC.
- **Hotkey Recorder & `Win` Key Ergonomics:** Interactive key-capture hotkey recorder with inline validation errors, `Win` key display formatting, and `Win`/`Windows` alias support.
- **Table Sorting & Search:** Added column sorting to Port Finder and live search plus sorting to the Startup Manager, with Hygiene scanner settings collapsed by default.
- **Native Session Popover & Top-Layer Transitions:** Adopted native `popover="auto"` with CSS Anchor Positioning for `SessionModePopover`, preserved top-layer exit transitions (`topLayerTransition.ts`), added Windows Forced Colors Mode styling, and introduced a layout-matching `PowerSkeleton` loading state.

### Changed

- **Settings & Calibration Organization:** Reordered Settings and Calibration sections with progressive disclosure (Prometheus Port and Self-Footprint Diagnostics disclosed on demand), humanized Audit Log timestamps/labels/error banners, and aligned Monitor header and `TelemetryScope` scrubbing interactions.
- **Accessibility & Focus Routing:** Restored crisp focus outlines, implemented roving `tabIndex` across `CoreMatrix`, `ChannelStrip`, and `TelemetryScope` lens filters, and kept `TelemetryScope`'s keyboard announcement region as polite `aria-live` without `role="status"`.

### Fixed

- **Narrow `720px` Layouts & Titlebar:** Adapted Power, Hygiene, and Processes views for `720px` split-screen snap layouts via container queries, and updated the frameless titlebar grid and version badge visibility so `Caliber`, the search pill (`Alt+Space`), and `Mode` never truncate or overlap at `720px`.
- **Window Lifecycle, Theme & Mini Mode:** Prevented dark startup flash, refreshed main window chassis color on live OS theme changes, centered the Command Palette on the active cursor monitor, persisted Mini Mode bounds in `%APPDATA%\Caliber\mini-window.json` with serialized flush on quit, switched Mini Mode navigation to single-click with a drag grip affordance, and reconciled tray Keep Awake checkmarks.
- **Module Hardening & Confirmation Safety:** Hardened confirmation dialogs and guarded incident clear actions, preserved the Keep Awake timer when toggling display-off, kept tabs accessible with inline terminate errors and hardened file lock handling in Processes, previewed active clean targets with inline read-only counts in Hygiene, polished shortcut editing and recovered session banners, and drained background events in runtime event-bus tests.

## [1.0.0] - 2026-12-19

First stable release of **Caliber** on Windows 10/11 (x64), delivering all four core modules, causal diagnostics, reversible controls, transactional Session Modes, and First-Run System Calibration.

### Added

- **Workbench Shell & Command Palette:** Swiss Precision Foundry UI (Cosmos Dark & Frost Light themes), global `Alt+Space` Command Palette, non-destructive tray hide on `Alt+F4`, transparent always-on-top `MiniShell`, per-module zero-cost runtime toggles, local Action Audit Log, and on-demand self-footprint memory diagnostics in Settings.
- **Monitor Module:** Precision Instrument Workbench with live CPU/RAM/GPU telemetry, interactive 120-sample oscilloscope, per-core matrix, read-only HWiNFO64 shared-memory sensor enrichment with filtered ACPI thermal fallback, native Rust FPS tracking (RTSS first, bundled MIT Intel PresentMon fallback with 3-layer game-only filtering and 120s idle auto-pause), and an opt-in localhost-only Prometheus exporter (`127.0.0.1:9464`).
- **Power Module:** Timed and indefinite Keep Awake controls (`SetThreadExecutionState`), Windows Power Plan switcher, and Smart Idle automation with dry-run preview.
- **Processes & Ports Module:** Native Win32 process explorer with collapsible Process Tree (detaching user-launched desktop apps from `explorer.exe`), native app icons, pinned-handle priority and termination actions, Explorer folder reveal, and live TCP/UDP Port Finder & Killer.
- **Hygiene Module:** 3-layer Cache Cleaner (Tier 1 safe caches with `%TEMP%` age guard, Tier 2 review caches, manifest-verified 7-kind Project Artifacts), strictly read-only Space Radar, reversible `Select All Safe` toggle and `Clear` selection action, Recycle Bin default deletion, and reversible Windows Startup Manager (`HKCU`/`HKLM` Run keys & Startup folders).
- **UI Scaling Calibration:** Responsive `1200×720` default main window with startup work-area clamping, stepped typography for 125% Windows display scaling, and `<meta name="text-scale" content="scale" />` accessibility support.
- **Causal Monitor-to-Processes Diagnostics:** On-demand `Top Active` culprit rollup inside `Monitor`, deep-link navigation (`top cpu`, `top ram`, `focus:<metric>:<pid>:<name>`, clickable `FPS` game badge) with ancestor auto-expand and row spotlighting.
- **Non-Destructive Process Control & Lock Inspector:** Live per-process Disk I/O (`MB/s`), reversible Windows `EcoQoS` Efficiency Mode (`Tame`/`Untame` + `tame <name>`), and an on-demand zero-driver File Lock Inspector (`lock <path>` via Windows Restart Manager) with 1-click handoff from Hygiene partial cleanups.
- **Commit Pressure & Zero-Write Flight Recorder:** Windows Commit Charge telemetry (`Commit %`, peak, system cache) in `Monitor` alongside a bounded `< 256 KB` in-memory incident ring buffer with scope markers and on-demand local Markdown export.
- **Laptop Energy & External Sleep-Lock Telemetry:** Real-time battery discharge/charge wattage, remaining runtime, wear percentage, cycle count (gracefully hidden on desktops), and detection of external `ES_SYSTEM_REQUIRED` / `ES_DISPLAY_REQUIRED` sleep locks in `Power` and `MiniShell`.
- **Windows 11 True Startup Ledger & Native Folder Picker:** Explorer-synchronized `StartupApproved` registry toggles, MSIX packaged `StartupTask` discovery, on-demand Live Boot-Tax correlation, and a native OS folder browser for Hygiene Project Scan & Space Radar roots.
- **Executable 1-Click AuditLog Undo:** Structured, backward-compatible `UndoAction` metadata on `AuditLog` entries enabling safe 1-click reversal for Power Plan, Keep Awake, Startup toggles, and PID-verified CPU priority / `EcoQoS` taming directly from toasts and the Audit Log.
- **Transactional Session Modes:** `Alt+Space` presets (`mode focus`, `mode game`, `mode battery`, `mode present`, `mode off`) with atomic `active-session.json` crash recovery, *Manual Override Wins* tracking, per-mode `tameApps` settings, and 1-click baseline restoration.
- **Event-Driven Tray & Actionable MiniShell:** Zero-polling tray tooltip and quick-action menu reflecting active Session Modes and Keep Awake state, plus double-click `MiniShell` metric navigation to matching culprit views.
- **First-Run System Calibration:** Re-openable calibration checklist (`calibrate`, Settings entry, first-run strip, and interactive trust footer; `AppConfig` v7) verifying global hotkey status, read-only HWiNFO64/RTSS probes, GPU-aware sensor guidance, `Performance Log Users` ETW setup command, Hygiene roots, and a live *Keep Awake 15m → Undo* walkthrough.

### Changed

- **CI & Release Hardening:** Added a Windows MSRV (`1.93`) build job to CI, configured Rust's bundled Windows `rust-lld` linker across Windows CI jobs while preserving MSVC linking for release LTO builds, and added a tag-only (`v*.*.*`) Windows NSIS release workflow publishing `SHA256SUMS.txt`, `THIRD_PARTY_NOTICES.md`, and transparent unsigned SmartScreen verification guidance.

### Security

- Enforced zero kernel drivers (no `WinRing0`, `PawnIO`, or ring-0 components) with automated `verify:safe-bundle` CI checks.
- Isolated all Win32 `unsafe` code inside `src-tauri/src/core/platform/` with `// SAFETY:` invariants and crate-wide `unsafe_code = "deny"`.
- Protected file cleanup with canonical path allowlisting, junction/symlink rejection, and Windows Recycle Bin deletion by default; contained bundled PresentMon inside a Win32 Job Object.
- Split `src-tauri/src/core/platform/hygiene/` into zero-`unsafe` catalog/deletion modules (`unsafe_code = "deny"`) and Windows-only Win32 FFI adapters, reducing the `#![allow(unsafe_code)]` surface in platform hygiene by 60.6%.

[Unreleased]: https://github.com/luminsdev/caliber/compare/v1.2.0...HEAD
[1.2.0]: https://github.com/luminsdev/caliber/compare/v1.1.2...v1.2.0
[1.1.2]: https://github.com/luminsdev/caliber/compare/v1.1.1...v1.1.2
[1.1.1]: https://github.com/luminsdev/caliber/compare/v1.1.0...v1.1.1
[1.1.0]: https://github.com/luminsdev/caliber/compare/v1.0.0...v1.1.0
[1.0.0]: https://github.com/luminsdev/caliber/releases/tag/v1.0.0
