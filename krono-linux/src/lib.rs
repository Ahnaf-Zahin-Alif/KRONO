use krono_core::{ActivityCollector, ActivitySnapshot};
use serde_json::Value;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

pub struct HyprlandCollector;

impl HyprlandCollector {
    pub fn new() -> Self {
        Self
    }

    fn now_unix_sec() -> Result<i64, String> {
        let dur = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| format!("system clock before unix epoch: {e}"))?;
        i64::try_from(dur.as_secs()).map_err(|_| "unix timestamp overflow".to_string())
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

        Command::new("pgrep")
            .args(["-x", "hyprlock"])
            .status()
            .is_ok_and(|s| s.success())
    }
}

impl Default for HyprlandCollector {
    fn default() -> Self {
        Self::new()
    }
}

impl ActivityCollector for HyprlandCollector {
    fn current_activity(&mut self) -> Result<ActivitySnapshot, String> {
        let timestamp = Self::now_unix_sec()?;
        let is_locked = Self::is_screen_locked();
        let (raw_app_id, window_title) = if is_locked {
            ("locked".to_string(), None)
        } else {
            let json = Self::active_window_raw()?;
            parse_hyprland_window(&json)?
        };

        // shortcut: idle_sec is 0 on Wayland until ext-idle-notify-v1 is wired in.
        Ok(ActivitySnapshot {
            timestamp,
            raw_app_id,
            window_title,
            idle_sec: 0,
            is_locked,
        })
    }
}

pub fn parse_hyprland_window(json: &str) -> Result<(String, Option<String>), String> {
    let v: Value =
        serde_json::from_str(json).map_err(|e| format!("invalid hyprctl JSON: {e}"))?;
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
}
