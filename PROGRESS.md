# KRONO Progress Tracker

Single source of truth for KRONO progress across **Linux**, **Windows**, and **Mobile**.  
Mirrors the `krono` project (`repo_full_name: Ahnaf-Zahin-Alif/KRONO`) in **ProjectTracker (`Now · Ahnaf`)**.

> **Status key:** `Done` = merged on `main` · `In PR` = open PR · `Shortcut` = working with a known limit · `Todo` = not started · `Deferred` = intentionally postponed.

## Dependency Graph

```mermaid
flowchart LR
  Core["krono-core (Done · 12 tests)"]
  Store["krono-store SQLite (PR #1 · 3 tests)"]
  Linux["krono-linux Hyprland (PR #1 · 5 tests)"]
  LinuxIdle["Wayland idle: ext-idle-notify-v1 (Todo)"]
  LinuxSvc["systemd user service (Todo)"]
  Win["krono-windows (Todo · feat/windows)"]
  Mobile["krono-mobile Android (Todo · feat/mobile)"]
  UI["Desktop UI (Todo)"]
  Sync["Optional Cross-Device Sync (Deferred)"]

  Core --> Store
  Store --> Linux
  Linux --> LinuxIdle
  Linux --> LinuxSvc
  Store --> Win
  Core -.-> Mobile
  Linux --> UI
  Win --> UI
  Store -.-> Sync
  Mobile -.-> Sync
```

## Platform Parity Matrix

| Capability | Shared / Core | Linux (`feat/linux`) | Windows (`feat/windows`) | Mobile (`feat/mobile`) |
| :--- | :--- | :--- | :--- | :--- |
| **Session state machine & invariants** | `Done` (`4a773b6`, 12/12) | Reuses `krono-core` | Reuses `krono-core` | `Todo` (Kotlin port) |
| **Local SQLite storage (WAL, totals)** | `In PR` (#1, 3/3) | Reuses `krono-store` | Reuses `krono-store` | `Todo` |
| **Active app / window collector** | — | `In PR` (#1, `hyprctl`) | `Todo` (Win32) | `Todo` (`UsageStatsManager`) |
| **Lock detection** | — | `In PR` (#1, `loginctl`/`hyprlock`) | `Todo` | `Todo` |
| **Idle detection** | — | `Shortcut` (`idle_sec = 0`) | `Todo` | `Todo` |
| **Background runner / autostart** | — | `Todo` (`systemd --user`) | `Todo` | `Todo` |
| **UI** | — | `Todo` | `Todo` | `Todo` |
| **Cross-device sync** | `Deferred` | `Deferred` | `Deferred` | `Deferred` |

## ProjectTracker Milestone Sync (`Now · Ahnaf` `tasks`)

When synced into `ProjectTracker` (`repo_full_name = 'Ahnaf-Zahin-Alif/KRONO'`), these milestones drive the progress bar (`done / (done + open)`):

| Milestone | `tasks.status` | Notes |
| :--- | :--- | :--- |
| `krono-core: session tracker & invariants` | `done` | Merged on `main` (`4a773b6`), 12/12 tests |
| `krono-store: SQLite WAL persistence` | `open` | Open in PR #1 (`a945783`), 3/3 tests |
| `krono-linux: Hyprland collector & CLI` | `open` | Open in PR #1 (`a945783`), 5/5 tests |
| `krono-linux: Wayland idle (ext-idle-notify-v1)` | `open` | Currently `shortcut: idle_sec = 0` |
| `krono-linux: systemd user service` | `open` | Not started |
| `krono-windows: Win32 collector & autostart` | `open` | Branch `feat/windows` at `4a773b6` |
| `krono-mobile: Android UsageStats tracker` | `open` | Branch `feat/mobile` at `4a773b6` |
| `Desktop UI` | `open` | Not started |

**Current milestone progress:** `1 / 8` done (`12.5%`). Flip `krono-store` and `krono-linux` to `done` after merging PR #1 (`3 / 8` = `37.5%`).

## Branches & PRs

| Branch | Commit | State |
| :--- | :--- | :--- |
| `main` | `4a773b6` | Trunk — `krono-core` with clock-rollback fix |
| `feat/linux` | `a945783` | PR #1 open (20/20 tests, 0 clippy warnings, Round 3 clean) |
| `feat/windows` | `4a773b6` | Ready to start |
| `feat/mobile` | `4a773b6` | Ready to start |
