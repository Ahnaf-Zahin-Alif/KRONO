pub mod idle;

pub use idle::{IdleState, IdleTracker, WaylandIdleTracker};
use krono_core::{ActivityCollector, ActivitySnapshot};
use serde_json::Value;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

pub const DEFAULT_IDLE_THRESHOLD_SEC: u64 = 300;

pub struct HyprlandCollector {
    idle_tracker: Box<dyn IdleTracker>,
}

impl HyprlandCollector {
    pub fn new(idle_timeout_sec: u64) -> Self {
        Self {
            idle_tracker: Box::new(WaylandIdleTracker::connect(idle_timeout_sec)),
        }
    }

    fn active_window_raw() -> Result<String, String> {
        let output = Command::new("hyprctl")
            .args(["activewindow", "-j"])
            .output()
            .map_err(|e| format!("failed to run hyprctl: {e}"))?;
        if !output.status.success() {
            return Err(format!("hyprctl exited with status {}", output.status));
        }
        String::from_utf8(output.stdout).map_err(|e| format!("hyprctl output not utf-8: {e}"))
    }

    fn is_screen_locked() -> bool {
        let session = std::env::var("XDG_SESSION_ID")
            .ok()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "self".to_string());

        if let Ok(output) = Command::new("loginctl")
            .args(["show-session", &session, "-p", "LockedHint", "--value"])
            .output()
        {
            if output.status.success() {
                if let Ok(text) = std::str::from_utf8(&output.stdout) {
                    if parse_locked_hint(text) {
                        return true;
                    }
                }
            }
        }

        let mut cmd = Command::new("pgrep");
        if let Ok(user) = std::env::var("USER") {
            if !user.is_empty() {
                cmd.args(["-u", &user]);
            }
        }
        cmd.args(["-x", "hyprlock"])
            .status()
            .is_ok_and(|s| s.success())
    }
}

impl Default for HyprlandCollector {
    fn default() -> Self {
        Self::new(DEFAULT_IDLE_THRESHOLD_SEC)
    }
}

impl ActivityCollector for HyprlandCollector {
    fn current_activity(&mut self) -> Result<ActivitySnapshot, String> {
        let timestamp = now_unix_sec()?;
        let mut is_locked = Self::is_screen_locked();
        let (raw_app_id, window_title) = if is_locked {
            ("locked".to_string(), None)
        } else {
            let json = Self::active_window_raw()?;
            let (app, title) = parse_hyprland_window(&json)?;
            if app == "desktop" && Self::is_screen_locked() {
                is_locked = true;
                ("locked".to_string(), None)
            } else {
                (app, title)
            }
        };
        let idle_sec = self.idle_tracker.idle_sec(timestamp);

        Ok(ActivitySnapshot {
            timestamp,
            raw_app_id,
            window_title,
            idle_sec,
            is_locked,
        })
    }
}

pub fn now_unix_sec() -> Result<i64, String> {
    let dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| format!("system clock before unix epoch: {e}"))?;
    i64::try_from(dur.as_secs()).map_err(|_| "unix timestamp overflow".to_string())
}

pub fn parse_hyprland_window(json: &str) -> Result<(String, Option<String>), String> {
    let v: Value = serde_json::from_str(json).map_err(|e| format!("invalid hyprctl JSON: {e}"))?;
    let obj = v
        .as_object()
        .ok_or_else(|| "hyprctl activewindow JSON must be an object".to_string())?;
    if obj.is_empty() {
        return Ok(("desktop".to_string(), None));
    }

    let raw_app_id = obj
        .get("class")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            obj.get("initialClass")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
        })
        .unwrap_or("unknown")
        .to_string();

    let window_title = obj
        .get("title")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(ToOwned::to_owned);

    Ok((raw_app_id, window_title))
}

pub fn parse_locked_hint(value: &str) -> bool {
    value.trim().eq_ignore_ascii_case("yes")
}

#[cfg(test)]
mod tests {
    use super::*;
    use krono_core::{MockActivityCollector, Platform, SessionTracker};

    #[test]
    fn test_parse_active_window_normal() {
        let sample = r#"{"class":"antigravity-app","initialClass":"fallback","title":"Krono"}"#;
        let (app, title) = parse_hyprland_window(sample).unwrap();
        assert_eq!(app, "antigravity-app");
        assert_eq!(title, Some("Krono".to_string()));
    }

    #[test]
    fn test_parse_active_window_empty_object() {
        let (app, title) = parse_hyprland_window("{}").unwrap();
        assert_eq!(app, "desktop");
        assert_eq!(title, None);
    }

    #[test]
    fn test_parse_active_window_falls_back_to_initial_class() {
        let sample = r#"{"class":"","initialClass":"code-oss","title":""}"#;
        let (app, title) = parse_hyprland_window(sample).unwrap();
        assert_eq!(app, "code-oss");
        assert_eq!(title, None);
    }

    #[test]
    fn test_parse_active_window_rejects_invalid_json() {
        assert!(parse_hyprland_window("not json").is_err());
    }

    #[test]
    fn test_parse_locked_hint() {
        assert!(parse_locked_hint("yes\n"));
        assert!(parse_locked_hint("YES"));
        assert!(!parse_locked_hint("no\n"));
        assert!(!parse_locked_hint(""));
    }

    #[test]
    fn test_idle_state_active_to_idle() {
        let mut state = IdleState::new(300);
        assert_eq!(state.idle_sec(100), 0);

        // Compositor notifies Idled at t=400 (300s after last input at t=100).
        state.on_idled(400);
        assert_eq!(state.idle_sec(400), 300);
        assert_eq!(state.idle_sec(450), 350);

        // Repeated Idled events must not push idle_since forward.
        state.on_idled(450);
        assert_eq!(state.idle_sec(450), 350);
    }

    #[test]
    fn test_idle_state_idle_to_resume() {
        let mut state = IdleState::new(300);
        state.on_idled(400);
        assert_eq!(state.idle_sec(420), 320);

        state.on_resumed();
        assert_eq!(state.idle_sec(425), 0);
        assert_eq!(state.idle_sec(500), 0);
    }

    #[test]
    fn test_idle_backdating_with_krono_core() {
        let mut idle_state = IdleState::new(300);
        let mut snaps = Vec::new();

        for ts in [0, 50, 100, 150, 200, 250, 300, 350] {
            snaps.push(ActivitySnapshot {
                timestamp: ts,
                raw_app_id: "code-oss".into(),
                window_title: Some("lib.rs".into()),
                idle_sec: idle_state.idle_sec(ts),
                is_locked: false,
            });
        }

        // Wayland fires Idled at t=400 (last input was at t=100).
        idle_state.on_idled(400);
        snaps.push(ActivitySnapshot {
            timestamp: 400,
            raw_app_id: "code-oss".into(),
            window_title: Some("lib.rs".into()),
            idle_sec: idle_state.idle_sec(400),
            is_locked: false,
        });

        // User resumes activity at t=450.
        idle_state.on_resumed();
        snaps.push(ActivitySnapshot {
            timestamp: 450,
            raw_app_id: "zen".into(),
            window_title: Some("Docs".into()),
            idle_sec: idle_state.idle_sec(450),
            is_locked: false,
        });

        let mut collector = MockActivityCollector::new(snaps);
        let mut tracker = SessionTracker::new(Platform::Linux, 300, 60);
        for _ in 0..10 {
            tracker.poll(&mut collector).unwrap();
        }

        let finalized = tracker.finalized_sessions();
        assert_eq!(finalized.len(), 2);

        let work = &finalized[0];
        assert!(!work.is_idle);
        assert_eq!(work.raw_app_id, "code-oss");
        assert_eq!(work.started_at, 0);
        assert_eq!(work.ended_at, 100);
        assert_eq!(work.duration_sec, 100);

        let idle = &finalized[1];
        assert!(idle.is_idle);
        assert_eq!(idle.started_at, 100);
        assert_eq!(idle.ended_at, 450);
        assert_eq!(idle.duration_sec, 350);

        let resumed = tracker.active_session().expect("resumed active session");
        assert!(!resumed.is_idle);
        assert_eq!(resumed.raw_app_id, "zen");
        assert_eq!(resumed.started_at, 450);
    }

    #[test]
    fn test_wayland_idle_protocol_unavailable_fallback() {
        let mut tracker = WaylandIdleTracker::unavailable();
        assert!(!tracker.is_connected());
        assert_eq!(tracker.idle_sec(100), 0);
        assert_eq!(tracker.idle_sec(10_000), 0);
    }
}
