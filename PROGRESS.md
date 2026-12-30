# KRONO Progress Tracker

Single source of truth for **KRONO** (Linux / Hyprland / Wayland).  
Mirrors the `krono` project (`repo_full_name: Ahnaf-Zahin-Alif/KRONO`) in **ProjectTracker (`Now · Ahnaf`)**.

> **Status key:** `Done` = shipped on `main` · `Deferred` = intentionally postponed.

## Architecture Graph

```mermaid
flowchart LR
  Core["krono-core (Done · 14 tests)"]
  Store["krono-store SQLite (Done · 4 tests)"]
  Linux["krono-linux Hyprland (Done · 14 tests)"]
  LinuxIdle["Wayland idle: ext-idle-notify-v1 (Done)"]
  LinuxSvc["systemd user service (Active)"]
  UI["KronoWindow.qml Quickshell (Live)"]
  Sync["Optional Backup / Sync (Deferred)"]

  Core --> Store
  Store --> Linux
  Linux --> LinuxIdle
  Linux --> LinuxSvc
  Linux --> UI
  Store -.-> Sync
```

## ProjectTracker Milestones (`Now · Ahnaf` `tasks`)

When synced into `ProjectTracker` (`repo_full_name = 'Ahnaf-Zahin-Alif/KRONO'`), these milestones drive the progress bar (`done / (done + open)`):

| Milestone | `tasks.status` | Notes |
| :--- | :--- | :--- |
| `krono-core: session tracker & invariants` | `done` | 14/14 tests |
| `krono-store: SQLite WAL persistence` | `done` | 4/4 tests (`busy_timeout` ordering, read-only open, `recent_sessions`, `finalize_stale`, `idx_sessions_ended_at`) |
| `krono-linux: Hyprland collector & CLI` | `done` | `daemon` + `summary [--today] [--json]` + SIGINT/SIGTERM flush |
| `krono-linux: Wayland idle (ext-idle-notify-v1)` | `done` | Monotonic `Instant` clock, `EINTR` handling, throttled reconnect |
| `krono-linux: systemd user service` | `done` | Installed at `~/.config/systemd/user/krono.service`, `active (running)` |
| `krono-linux: Quickshell UI (KronoWindow.qml)` | `done` | Styled with `Theme.qml` (`Super+K`), live-verified |

**Current milestone progress:** `6 / 6` done (`100%`).

## Branches

| Branch | State |
| :--- | :--- |
| `main` | Single canonical trunk — Linux-only (`feat/windows` and `feat/mobile` removed) |
