# KRONO Progress Tracker

Single source of truth for KRONO progress across **Linux**, **Windows**, and **Mobile**.  
Mirrors the `krono` project (`repo_full_name: Ahnaf-Zahin-Alif/KRONO`) in **ProjectTracker (`Now · Ahnaf`)**.

> **Status key:** `Done` = merged on `main` · `In PR` = open PR · `Shortcut` = working with a known limit · `Todo` = not started · `Deferred` = intentionally postponed.

## Dependency Graph

```mermaid
flowchart LR
  Core["krono-core (Done · 14 tests)"]
  Store["krono-store SQLite (Done · 3 tests)"]
  Linux["krono-linux Hyprland (Done · 12 tests)"]
  LinuxIdle["Wayland idle: ext-idle-notify-v1 (Done)"]
  LinuxSvc["systemd user service (Active)"]
  UI["KronoWindow.qml Quickshell (Live)"]
  Win["krono-windows (Todo · feat/windows)"]
  Mobile["krono-mobile Android (Todo · feat/mobile)"]
  Sync["Optional Cross-Device Sync (Deferred)"]

  Core --> Store
  Store --> Linux
  Linux --> LinuxIdle
  Linux --> LinuxSvc
  Linux --> UI
  Store --> Win
  Core -.-> Mobile
  Store -.-> Sync
  Mobile -.-> Sync
```

## Platform Parity Matrix

| Capability | Shared / Core | Linux (`main` + `dotfiles`) | Windows (`feat/windows`) | Mobile (`feat/mobile`) |
| :--- | :--- | :--- | :--- | :--- |
| **Session state machine & invariants** | `Done` (14/14) | Reuses `krono-core` | Reuses `krono-core` | `Todo` (Kotlin port) |
| **Local SQLite storage (WAL, totals)** | `Done` (3/3, RO + RW) | Reuses `krono-store` | Reuses `krono-store` | `Todo` |
| **Active app / window collector** | — | `Done` (`hyprctl`) | `Todo` (Win32) | `Todo` (`UsageStatsManager`) |
| **Lock detection** | — | `Done` (`loginctl`/`hyprlock`) | `Todo` | `Todo` |
| **Idle detection** | — | `Done` (`ext-idle-notify-v1`) | `Todo` | `Todo` |
| **Background runner / autostart** | — | `Done` (`krono.service` active) | `Todo` | `Todo` |
| **UI** | — | `Done` (`KronoWindow.qml`, `Super+K`) | `Todo` | `Todo` |
| **Cross-device sync** | `Deferred` | `Deferred` | `Deferred` | `Deferred` |

## ProjectTracker Milestone Sync (`Now · Ahnaf` `tasks`)

When synced into `ProjectTracker` (`repo_full_name = 'Ahnaf-Zahin-Alif/KRONO'`), these milestones drive the progress bar (`done / (done + open)`):

| Milestone | `tasks.status` | Notes |
| :--- | :--- | :--- |
| `krono-core: session tracker & invariants` | `done` | 14/14 tests |
| `krono-store: SQLite WAL persistence` | `done` | 3/3 tests (`busy_timeout` ordering, read-only open, `recent_sessions`, shared helpers) |
| `krono-linux: Hyprland collector & CLI` | `done` | `daemon` + `summary [--today] [--json]` + SIGINT/SIGTERM flush |
| `krono-linux: Wayland idle (ext-idle-notify-v1)` | `done` | `IdleTracker` trait, `EINTR` handling, throttled reconnect |
| `krono-linux: systemd user service` | `done` | Installed at `~/.config/systemd/user/krono.service`, `active (running)` |
| `krono-windows: Win32 collector & autostart` | `open` | Branch `feat/windows` at `4a773b6` |
| `krono-mobile: Android UsageStats tracker` | `open` | Branch `feat/mobile` at `4a773b6` |
| `Desktop UI` | `done` | `KronoWindow.qml` in `dotfiles/quickshell` styled with `Theme.qml` (`Super+K`); `krono-ui` removed |

**Current milestone progress:** `6 / 8` done (`75.0%`).

## Branches & PRs

| Branch | Commit | State |
| :--- | :--- | :--- |
| `main` | `3529f77` (+ local hardening + `--json`) | Trunk — Linux daemon, service, and Quickshell UI live |
| `feat/windows` | `4a773b6` | Behind `main`; ready to fast-forward and start |
| `feat/mobile` | `4a773b6` | Behind `main`; ready to start |
