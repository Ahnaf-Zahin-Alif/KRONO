# KRONO

Local-first activity and screen-time tracker for **Linux** (working today on Hyprland/Wayland), with **Windows** and **Mobile (Android)** tracks planned on top of a shared design.

No cloud server, no browser runtime, and no account required: sessions are recorded locally into SQLite in WAL mode.

## Workspace Layout

```text
KRONO/
├── krono-core/     # SessionTracker state machine (pure Rust, uuid v4)
├── krono-store/    # Bundled SQLite storage (WAL, busy_timeout, read-only queries)
├── krono-linux/    # Hyprland collector, Wayland idle, daemon/CLI, systemd unit & Quickshell UI
│   ├── src/idle.rs
│   ├── krono.service
│   └── quickshell/KronoWindow.qml
└── PROGRESS.md     # Cross-platform milestones & dependency graph
```

### What `krono-core` Enforces
- Immutable session shape storing `raw_app_id` and `platform` (no baked-in display names or categories).
- Unique UUIDv4 IDs for desktop sessions.
- Idle backdating to `last_input_at` (clamped to `>= started_at`).
- Poll-gap finalization at the last checkpoint (never inflating across sleep/suspends).
- Lock/sleep floor protection so locked/sleep intervals never leak into idle sessions.
- Clock-rollback handling (`DEFAULT_MAX_BACKWARD_JUMP_SEC = 10`) and active-session no-shrink on small jitter.
- Shutdown `finalize_at` gap cap so `SIGTERM` after sleep never credits sleep time to the last app.

## Linux Quickstart (Hyprland / Wayland)

### 1. Build & Test
```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

### 2. Install & Enable the Daemon
```bash
cargo build --release -p krono-linux
install -Dm755 target/release/krono-linux ~/.local/bin/krono-linux
install -Dm644 krono-linux/krono.service ~/.config/systemd/user/krono.service
systemctl --user daemon-reload
systemctl --user enable --now krono.service
```

Check status:
```bash
systemctl --user status krono.service
```

### 3. CLI Usage
```bash
krono-linux summary                # all-time totals (text table)
krono-linux summary --today        # today's totals since local midnight
krono-linux summary --today --json # JSON payload (apps, recent, daemon_active)
krono-linux daemon [--db PATH] [--interval-sec N] [--once]
```

Default SQLite path: `$XDG_DATA_HOME/krono/krono.db` (fallback `~/.local/share/krono/krono.db`).

### 4. Quickshell UI (`KronoWindow.qml`)
Copy `krono-linux/quickshell/KronoWindow.qml` into `~/.config/quickshell/` (styled using your `Theme.qml` tokens, including `Theme.danger`), register it in `qmldir` and `shell.qml`, and add a Hyprland bind:

```lua
hl.bind(mainMod .. " + K", hl.dsp.global("quickshell:krono"))
```

`KronoWindow.qml` resolves `krono-linux` via `Quickshell.env("HOME") + "/.local/bin/krono-linux"`, shows `Today`, `All Time`, and `Recent` views, and refreshes every 10 seconds only while open.

## Status
See [PROGRESS.md](PROGRESS.md) for the milestone matrix across Linux (`main`), Windows (`feat/windows`), and Mobile (`feat/mobile`).
