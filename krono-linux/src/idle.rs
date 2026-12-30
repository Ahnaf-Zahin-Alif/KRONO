use std::io::ErrorKind;
use std::time::{Duration, Instant};
use wayland_client::backend::WaylandError;
use wayland_client::globals::GlobalListContents;
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::{delegate_noop, Connection, Dispatch, EventQueue, QueueHandle};
use wayland_protocols::ext::idle_notify::v1::client::ext_idle_notification_v1::{
    self, ExtIdleNotificationV1,
};
use wayland_protocols::ext::idle_notify::v1::client::ext_idle_notifier_v1::ExtIdleNotifierV1;

const RECONNECT_COOLDOWN: Duration = Duration::from_secs(10);

/// Testable interface for reporting user idle duration on Linux.
pub trait IdleTracker {
    /// Returns seconds since the user was last active at `now_unix_sec`.
    /// Must degrade gracefully to `0` if idle tracking is unavailable or disconnected.
    fn idle_sec(&mut self, now_unix_sec: i64) -> u64;
}

/// Pure state machine translating `ext-idle-notify-v1` events into `idle_sec`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdleState {
    timeout_sec: u64,
    idle_since_sec: Option<i64>,
}

impl IdleState {
    pub fn new(timeout_sec: u64) -> Self {
        Self {
            timeout_sec,
            idle_since_sec: None,
        }
    }

    /// Handles `ext_idle_notification_v1::Event::Idled` observed at `event_ts`.
    /// Because the compositor fires `Idled` only after `timeout_sec` of inactivity,
    /// `idle_since_sec` is backdated by `timeout_sec` so `krono-core` trims
    /// active time cleanly to the last input timestamp.
    pub fn on_idled(&mut self, event_ts: i64) {
        if self.idle_since_sec.is_none() {
            let offset = i64::try_from(self.timeout_sec).unwrap_or(i64::MAX);
            self.idle_since_sec = Some(event_ts.saturating_sub(offset));
        }
    }

    /// Handles `ext_idle_notification_v1::Event::Resumed`.
    pub fn on_resumed(&mut self) {
        self.idle_since_sec = None;
    }

    pub fn idle_sec(&self, now_ts: i64) -> u64 {
        match self.idle_since_sec {
            Some(since) => now_ts.saturating_sub(since).max(0) as u64,
            None => 0,
        }
    }
}

struct WaylandApp {
    state: IdleState,
    event_ts: i64,
}

impl Dispatch<WlRegistry, GlobalListContents> for WaylandApp {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(WaylandApp: ignore WlSeat);
delegate_noop!(WaylandApp: ignore ExtIdleNotifierV1);

impl Dispatch<ExtIdleNotificationV1, ()> for WaylandApp {
    fn event(
        app: &mut Self,
        _: &ExtIdleNotificationV1,
        event: ext_idle_notification_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            ext_idle_notification_v1::Event::Idled => app.state.on_idled(app.event_ts),
            ext_idle_notification_v1::Event::Resumed => app.state.on_resumed(),
            _ => {}
        }
    }
}

struct ActiveWayland {
    conn: Connection,
    queue: EventQueue<WaylandApp>,
    app: WaylandApp,
    _notification: ExtIdleNotificationV1,
}

impl ActiveWayland {
    fn connect(timeout_sec: u64, mono_now_sec: i64) -> Result<Self, String> {
        let conn = Connection::connect_to_env()
            .map_err(|e| format!("failed to connect to Wayland display: {e}"))?;
        let (globals, mut queue) =
            wayland_client::globals::registry_queue_init::<WaylandApp>(&conn)
                .map_err(|e| format!("failed to init Wayland registry: {e}"))?;
        let qh = queue.handle();

        let seat: WlSeat = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("wl_seat unavailable: {e}"))?;
        let notifier: ExtIdleNotifierV1 = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("ext_idle_notifier_v1 unavailable: {e}"))?;

        let timeout_ms = u32::try_from(timeout_sec.saturating_mul(1000)).unwrap_or(u32::MAX);
        let notification = notifier.get_idle_notification(timeout_ms, &seat, &qh, ());

        let mut app = WaylandApp {
            state: IdleState::new(timeout_sec),
            event_ts: mono_now_sec,
        };

        queue
            .roundtrip(&mut app)
            .map_err(|e| format!("Wayland roundtrip failed: {e}"))?;

        Ok(Self {
            conn,
            queue,
            app,
            _notification: notification,
        })
    }

    fn poll(&mut self, mono_now_sec: i64) -> Result<u64, String> {
        self.app.event_ts = mono_now_sec;

        self.conn
            .flush()
            .map_err(|e| format!("Wayland flush failed: {e}"))?;

        if let Some(guard) = self.queue.prepare_read() {
            match guard.read() {
                Ok(_) => {}
                Err(WaylandError::Io(ref io_err)) if is_transient_read_error(io_err.kind()) => {}
                Err(e) => return Err(format!("Wayland read failed: {e}")),
            }
        }

        self.queue
            .dispatch_pending(&mut self.app)
            .map_err(|e| format!("Wayland dispatch failed: {e}"))?;

        Ok(self.app.state.idle_sec(mono_now_sec))
    }
}

fn is_transient_read_error(kind: ErrorKind) -> bool {
    matches!(kind, ErrorKind::WouldBlock | ErrorKind::Interrupted)
}

fn should_attempt_reconnect(
    reconnect_enabled: bool,
    next_attempt: Option<Instant>,
    now: Instant,
) -> bool {
    reconnect_enabled && next_attempt.is_none_or(|at| now >= at)
}

/// Real `ext-idle-notify-v1` tracker using monotonic `Instant` clocks so
/// NTP/dual-boot wall-clock rollbacks never break idle duration or reconnect backoff.
pub struct WaylandIdleTracker {
    timeout_sec: u64,
    origin: Instant,
    active: Option<ActiveWayland>,
    reconnect_enabled: bool,
    next_reconnect_at: Option<Instant>,
}

impl WaylandIdleTracker {
    /// Connects to the current Wayland session and subscribes to `ext-idle-notify-v1`.
    /// Never panics: logs a warning and degrades to returning `0` if unavailable.
    pub fn connect(timeout_sec: u64) -> Self {
        let origin = Instant::now();
        match ActiveWayland::connect(timeout_sec, 0) {
            Ok(active) => Self {
                timeout_sec,
                origin,
                active: Some(active),
                reconnect_enabled: true,
                next_reconnect_at: None,
            },
            Err(err) => {
                eprintln!("krono-linux: wayland idle unavailable ({err}); falling back to 0");
                Self {
                    timeout_sec,
                    origin,
                    active: None,
                    reconnect_enabled: true,
                    next_reconnect_at: Some(origin + RECONNECT_COOLDOWN),
                }
            }
        }
    }

    /// Returns a disconnected tracker that always reports `0` (used for fallback and tests).
    pub fn unavailable() -> Self {
        Self {
            timeout_sec: 0,
            origin: Instant::now(),
            active: None,
            reconnect_enabled: false,
            next_reconnect_at: None,
        }
    }

    pub fn is_connected(&self) -> bool {
        self.active.is_some()
    }
}

impl IdleTracker for WaylandIdleTracker {
    fn idle_sec(&mut self, _now_unix_sec: i64) -> u64 {
        let now = Instant::now();
        let mono_now_sec =
            i64::try_from(now.saturating_duration_since(self.origin).as_secs()).unwrap_or(i64::MAX);

        if self.active.is_none() {
            if !should_attempt_reconnect(self.reconnect_enabled, self.next_reconnect_at, now) {
                return 0;
            }
            match ActiveWayland::connect(self.timeout_sec, mono_now_sec) {
                Ok(active) => {
                    eprintln!("krono-linux: wayland idle reconnected");
                    self.active = Some(active);
                    self.next_reconnect_at = None;
                }
                Err(_) => {
                    self.next_reconnect_at = Some(now + RECONNECT_COOLDOWN);
                    return 0;
                }
            }
        }

        let Some(active) = self.active.as_mut() else {
            return 0;
        };

        match active.poll(mono_now_sec) {
            Ok(sec) => sec,
            Err(err) => {
                eprintln!("krono-linux: wayland idle disconnected ({err}); falling back to 0");
                self.active = None;
                self.next_reconnect_at = Some(now + RECONNECT_COOLDOWN);
                0
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_transient_read_errors_include_would_block_and_interrupted() {
        assert!(is_transient_read_error(ErrorKind::WouldBlock));
        assert!(is_transient_read_error(ErrorKind::Interrupted));
        assert!(!is_transient_read_error(ErrorKind::BrokenPipe));
    }

    #[test]
    fn test_reconnect_cooldown_monotonic() {
        let base = Instant::now();
        assert!(!should_attempt_reconnect(false, None, base));
        assert!(should_attempt_reconnect(true, None, base));
        let retry_at = base + RECONNECT_COOLDOWN;
        assert!(!should_attempt_reconnect(true, Some(retry_at), base));
        assert!(should_attempt_reconnect(true, Some(retry_at), retry_at));
    }
}
