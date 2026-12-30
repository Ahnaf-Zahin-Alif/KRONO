use std::collections::VecDeque;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Platform {
    Linux,
    Windows,
    Android,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub id: String,
    pub raw_app_id: String,
    pub platform: Platform,
    pub window_title: Option<String>,
    pub started_at: i64,
    pub ended_at: i64,
    pub duration_sec: i64,
    pub is_idle: bool,
    pub is_finalized: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivitySnapshot {
    pub timestamp: i64,
    pub raw_app_id: String,
    pub window_title: Option<String>,
    pub idle_sec: u64,
    pub is_locked: bool,
}

pub trait ActivityCollector {
    fn current_activity(&mut self) -> Result<ActivitySnapshot, String>;
}

pub struct MockActivityCollector {
    snapshots: VecDeque<ActivitySnapshot>,
}

impl MockActivityCollector {
    pub fn new(snapshots: Vec<ActivitySnapshot>) -> Self {
        Self {
            snapshots: VecDeque::from(snapshots),
        }
    }
}

impl ActivityCollector for MockActivityCollector {
    fn current_activity(&mut self) -> Result<ActivitySnapshot, String> {
        self.snapshots
            .pop_front()
            .ok_or_else(|| "no more mock snapshots".to_string())
    }
}

pub const DEFAULT_MAX_BACKWARD_JUMP_SEC: i64 = 10;

pub struct SessionTracker {
    platform: Platform,
    idle_threshold_sec: u64,
    max_poll_gap_sec: i64,
    max_backward_jump_sec: i64,
    active: Option<Session>,
    finalized: Vec<Session>,
    floor: Option<i64>,
    last_poll_ts: Option<i64>,
}

impl SessionTracker {
    pub fn new(platform: Platform, idle_threshold_sec: u64, max_poll_gap_sec: i64) -> Self {
        Self {
            platform,
            idle_threshold_sec,
            max_poll_gap_sec,
            max_backward_jump_sec: DEFAULT_MAX_BACKWARD_JUMP_SEC,
            active: None,
            finalized: Vec::new(),
            floor: None,
            last_poll_ts: None,
        }
    }

    pub fn with_max_backward_jump_sec(mut self, secs: i64) -> Self {
        self.max_backward_jump_sec = secs.max(0);
        self
    }

    fn alloc_id() -> String {
        Uuid::new_v4().to_string()
    }

    fn finalize_active(&mut self, end_ts: i64) {
        if let Some(mut s) = self.active.take() {
            let clamped_end = end_ts.max(s.started_at);
            s.ended_at = clamped_end;
            s.duration_sec = clamped_end - s.started_at;
            s.is_finalized = true;
            self.floor = Some(self.floor.map_or(clamped_end, |f| f.max(clamped_end)));
            self.finalized.push(s);
        }
    }

    fn start_session(
        &mut self,
        raw_app_id: String,
        window_title: Option<String>,
        started_at: i64,
        ended_at: i64,
        is_idle: bool,
    ) {
        let clamped_end = ended_at.max(started_at);
        self.active = Some(Session {
            id: Self::alloc_id(),
            raw_app_id,
            platform: self.platform.clone(),
            window_title,
            started_at,
            ended_at: clamped_end,
            duration_sec: clamped_end - started_at,
            is_idle,
            is_finalized: false,
        });
    }

    pub fn finalize_at(&mut self, end_ts: i64) {
        let clamped = self.active.as_ref().map_or(end_ts, |s| {
            if end_ts.saturating_sub(s.ended_at) > self.max_poll_gap_sec {
                s.ended_at
            } else {
                end_ts.max(s.ended_at)
            }
        });
        self.finalize_active(clamped);
    }

    pub fn poll(&mut self, collector: &mut dyn ActivityCollector) -> Result<(), String> {
        let snap = collector.current_activity()?;
        let mut effective_ts = snap.timestamp;

        if let Some(prev_ts) = self.last_poll_ts {
            let delta = snap.timestamp.saturating_sub(prev_ts);
            if delta < -self.max_backward_jump_sec {
                if let Some(last_checkpoint) = self.active.as_ref().map(|s| s.ended_at) {
                    self.finalize_active(last_checkpoint);
                }
                self.floor = Some(snap.timestamp);
                self.last_poll_ts = Some(snap.timestamp);
            } else if delta > self.max_poll_gap_sec {
                if let Some(last_checkpoint) = self.active.as_ref().map(|s| s.ended_at) {
                    self.finalize_active(last_checkpoint);
                }
                self.floor = Some(self.floor.map_or(snap.timestamp, |f| f.max(snap.timestamp)));
                self.last_poll_ts = Some(prev_ts.max(snap.timestamp));
            } else {
                if let Some(floor) = self.floor {
                    effective_ts = effective_ts.max(floor);
                }
                if let Some(active) = self.active.as_ref() {
                    effective_ts = effective_ts.max(active.ended_at);
                }
                self.last_poll_ts = Some(prev_ts.max(snap.timestamp));
            }
        } else {
            self.last_poll_ts = Some(snap.timestamp);
        }

        if snap.is_locked {
            self.finalize_active(effective_ts);
            self.floor = Some(self.floor.map_or(effective_ts, |f| f.max(effective_ts)));
            return Ok(());
        }

        if snap.idle_sec >= self.idle_threshold_sec {
            let idle_sec_i64 = i64::try_from(snap.idle_sec).unwrap_or(i64::MAX);
            let last_input_at = effective_ts.saturating_sub(idle_sec_i64);
            match self.active.as_mut() {
                Some(s) if !s.is_idle => {
                    let backdated_end = last_input_at.max(s.started_at);
                    self.finalize_active(backdated_end);
                    let idle_start = self
                        .floor
                        .map_or(backdated_end, |f| backdated_end.max(f))
                        .min(effective_ts);
                    self.start_session("idle".into(), None, idle_start, effective_ts, true);
                }
                Some(s) => {
                    s.ended_at = s.ended_at.max(effective_ts);
                    s.duration_sec = s.ended_at - s.started_at;
                }
                None => {
                    let idle_start = self
                        .floor
                        .map_or(last_input_at, |f| last_input_at.max(f))
                        .min(effective_ts);
                    self.start_session("idle".into(), None, idle_start, effective_ts, true);
                }
            }
            return Ok(());
        }

        match self.active.as_mut() {
            Some(s) if !s.is_idle && s.raw_app_id == snap.raw_app_id => {
                s.ended_at = s.ended_at.max(effective_ts);
                s.duration_sec = s.ended_at - s.started_at;
                s.window_title = snap.window_title;
            }
            Some(_) => {
                self.finalize_active(effective_ts);
                self.start_session(
                    snap.raw_app_id,
                    snap.window_title,
                    effective_ts,
                    effective_ts,
                    false,
                );
            }
            None => {
                self.start_session(
                    snap.raw_app_id,
                    snap.window_title,
                    effective_ts,
                    effective_ts,
                    false,
                );
            }
        }

        Ok(())
    }

    pub fn active_session(&self) -> Option<&Session> {
        self.active.as_ref()
    }

    pub fn finalized_sessions(&self) -> &[Session] {
        &self.finalized
    }

    pub fn drain_finalized(&mut self) -> Vec<Session> {
        std::mem::take(&mut self.finalized)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Version;

    #[test]
    fn test_desktop_session_uses_uuid_v4() {
        let mut mock = MockActivityCollector::new(vec![
            ActivitySnapshot {
                timestamp: 0,
                raw_app_id: "code-oss".into(),
                window_title: Some("lib.rs".into()),
                idle_sec: 0,
                is_locked: false,
            },
            ActivitySnapshot {
                timestamp: 10,
                raw_app_id: "brave-browser".into(),
                window_title: Some("Docs".into()),
                idle_sec: 0,
                is_locked: false,
            },
        ]);

        let mut tracker = SessionTracker::new(Platform::Linux, 300, 60);
        tracker.poll(&mut mock).unwrap();
        tracker.poll(&mut mock).unwrap();

        let first_id = &tracker.finalized_sessions()[0].id;
        let second_id = &tracker.active_session().unwrap().id;

        let u1 = Uuid::parse_str(first_id).expect("first ID must be valid UUID");
        let u2 = Uuid::parse_str(second_id).expect("second ID must be valid UUID");

        assert_eq!(u1.get_version(), Some(Version::Random));
        assert_eq!(u2.get_version(), Some(Version::Random));
        assert_ne!(u1, u2);
    }

    #[test]
    fn test_poll_gap_finalizes_at_last_checkpoint() {
        let mut mock = MockActivityCollector::new(vec![
            ActivitySnapshot {
                timestamp: 0,
                raw_app_id: "code-oss".into(),
                window_title: Some("lib.rs".into()),
                idle_sec: 0,
                is_locked: false,
            },
            ActivitySnapshot {
                timestamp: 30,
                raw_app_id: "code-oss".into(),
                window_title: Some("lib.rs".into()),
                idle_sec: 0,
                is_locked: false,
            },
            ActivitySnapshot {
                timestamp: 200,
                raw_app_id: "code-oss".into(),
                window_title: Some("lib.rs".into()),
                idle_sec: 0,
                is_locked: false,
            },
        ]);

        let mut tracker = SessionTracker::new(Platform::Linux, 300, 60);
        for _ in 0..3 {
            tracker.poll(&mut mock).unwrap();
        }

        assert_eq!(tracker.finalized_sessions().len(), 1);
        let finished = &tracker.finalized_sessions()[0];
        assert_eq!(finished.started_at, 0);
        assert_eq!(finished.ended_at, 30);
        assert_eq!(finished.duration_sec, 30);

        let resumed = tracker.active_session().expect("new session after gap");
        assert_eq!(resumed.started_at, 200);
        assert_eq!(resumed.ended_at, 200);
        assert_eq!(resumed.duration_sec, 0);
    }

    #[test]
    fn test_idle_does_not_start_before_previous_session_ends() {
        let mut mock = MockActivityCollector::new(vec![
            ActivitySnapshot {
                timestamp: 0,
                raw_app_id: "code-oss".into(),
                window_title: Some("lib.rs".into()),
                idle_sec: 0,
                is_locked: false,
            },
            ActivitySnapshot {
                timestamp: 50,
                raw_app_id: "code-oss".into(),
                window_title: Some("lib.rs".into()),
                idle_sec: 0,
                is_locked: true,
            },
            ActivitySnapshot {
                timestamp: 100,
                raw_app_id: "code-oss".into(),
                window_title: Some("lib.rs".into()),
                idle_sec: 300,
                is_locked: false,
            },
        ]);

        let mut tracker = SessionTracker::new(Platform::Linux, 300, 60);
        for _ in 0..3 {
            tracker.poll(&mut mock).unwrap();
        }

        let prev = &tracker.finalized_sessions()[0];
        let idle = tracker.active_session().expect("idle session should start");

        assert!(idle.is_idle);
        assert_eq!(prev.ended_at, 50);
        assert!(idle.started_at >= prev.ended_at);
        assert_eq!(idle.started_at, 50);
        assert_eq!(idle.ended_at, 100);
        assert_eq!(idle.duration_sec, 50);
    }

    #[test]
    fn test_idle_backdates_to_last_input() {
        let mut mock = MockActivityCollector::new(vec![
            ActivitySnapshot {
                timestamp: 0,
                raw_app_id: "code-oss".into(),
                window_title: Some("lib.rs".into()),
                idle_sec: 0,
                is_locked: false,
            },
            ActivitySnapshot {
                timestamp: 50,
                raw_app_id: "code-oss".into(),
                window_title: Some("lib.rs".into()),
                idle_sec: 0,
                is_locked: false,
            },
            ActivitySnapshot {
                timestamp: 100,
                raw_app_id: "code-oss".into(),
                window_title: Some("lib.rs".into()),
                idle_sec: 0,
                is_locked: false,
            },
            ActivitySnapshot {
                timestamp: 150,
                raw_app_id: "code-oss".into(),
                window_title: Some("lib.rs".into()),
                idle_sec: 50,
                is_locked: false,
            },
            ActivitySnapshot {
                timestamp: 200,
                raw_app_id: "code-oss".into(),
                window_title: Some("lib.rs".into()),
                idle_sec: 100,
                is_locked: false,
            },
            ActivitySnapshot {
                timestamp: 250,
                raw_app_id: "code-oss".into(),
                window_title: Some("lib.rs".into()),
                idle_sec: 150,
                is_locked: false,
            },
            ActivitySnapshot {
                timestamp: 300,
                raw_app_id: "code-oss".into(),
                window_title: Some("lib.rs".into()),
                idle_sec: 200,
                is_locked: false,
            },
            ActivitySnapshot {
                timestamp: 350,
                raw_app_id: "code-oss".into(),
                window_title: Some("lib.rs".into()),
                idle_sec: 250,
                is_locked: false,
            },
            ActivitySnapshot {
                timestamp: 400,
                raw_app_id: "code-oss".into(),
                window_title: Some("lib.rs".into()),
                idle_sec: 300,
                is_locked: false,
            },
        ]);

        let mut tracker = SessionTracker::new(Platform::Linux, 300, 60);
        for _ in 0..9 {
            tracker.poll(&mut mock).unwrap();
        }

        assert_eq!(tracker.finalized_sessions().len(), 1);
        let finished = &tracker.finalized_sessions()[0];
        assert_eq!(finished.raw_app_id, "code-oss");
        assert_eq!(finished.started_at, 0);
        assert_eq!(finished.ended_at, 100);
        assert_eq!(finished.duration_sec, 100);
        assert!(!finished.is_idle);
        assert!(finished.is_finalized);

        let idle = tracker.active_session().expect("idle session should start");
        assert!(idle.is_idle);
        assert_eq!(idle.started_at, 100);
        assert_eq!(idle.ended_at, 400);
        assert_eq!(idle.duration_sec, 300);
    }

    #[test]
    fn test_screen_lock_finalizes_and_stops_tracking() {
        let mut mock = MockActivityCollector::new(vec![
            ActivitySnapshot {
                timestamp: 0,
                raw_app_id: "code-oss".into(),
                window_title: Some("lib.rs".into()),
                idle_sec: 0,
                is_locked: false,
            },
            ActivitySnapshot {
                timestamp: 50,
                raw_app_id: "code-oss".into(),
                window_title: Some("lib.rs".into()),
                idle_sec: 0,
                is_locked: true,
            },
            ActivitySnapshot {
                timestamp: 100,
                raw_app_id: "code-oss".into(),
                window_title: Some("lib.rs".into()),
                idle_sec: 50,
                is_locked: true,
            },
            ActivitySnapshot {
                timestamp: 150,
                raw_app_id: "brave-browser".into(),
                window_title: Some("Docs".into()),
                idle_sec: 0,
                is_locked: false,
            },
        ]);

        let mut tracker = SessionTracker::new(Platform::Linux, 300, 60);
        tracker.poll(&mut mock).unwrap();
        tracker.poll(&mut mock).unwrap();
        assert!(tracker.active_session().is_none());

        tracker.poll(&mut mock).unwrap();
        assert!(tracker.active_session().is_none());
        assert_eq!(tracker.finalized_sessions().len(), 1);
        assert_eq!(tracker.finalized_sessions()[0].ended_at, 50);
        assert_eq!(tracker.finalized_sessions()[0].duration_sec, 50);

        tracker.poll(&mut mock).unwrap();
        let resumed = tracker.active_session().expect("new session after unlock");
        assert_eq!(resumed.raw_app_id, "brave-browser");
        assert_eq!(resumed.started_at, 150);
        assert!(!resumed.is_finalized);
    }

    #[test]
    fn test_locked_time_is_not_counted_as_idle() {
        let mut mock = MockActivityCollector::new(vec![
            ActivitySnapshot {
                timestamp: 0,
                raw_app_id: "code-oss".into(),
                window_title: None,
                idle_sec: 0,
                is_locked: false,
            },
            ActivitySnapshot {
                timestamp: 50,
                raw_app_id: "code-oss".into(),
                window_title: None,
                idle_sec: 0,
                is_locked: true,
            },
            ActivitySnapshot {
                timestamp: 500,
                raw_app_id: "code-oss".into(),
                window_title: None,
                idle_sec: 450,
                is_locked: true,
            },
            ActivitySnapshot {
                timestamp: 600,
                raw_app_id: "code-oss".into(),
                window_title: None,
                idle_sec: 500,
                is_locked: false,
            },
        ]);

        let mut tracker = SessionTracker::new(Platform::Linux, 300, 500);
        for _ in 0..4 {
            tracker.poll(&mut mock).unwrap();
        }

        let idle = tracker.active_session().expect("idle session should start");
        assert!(idle.is_idle);
        assert_eq!(idle.started_at, 500);
        assert_eq!(idle.ended_at, 600);
        assert_eq!(idle.duration_sec, 100);
    }

    #[test]
    fn test_sleep_gap_is_not_counted_as_idle() {
        let mut mock = MockActivityCollector::new(vec![
            ActivitySnapshot {
                timestamp: 0,
                raw_app_id: "code-oss".into(),
                window_title: None,
                idle_sec: 0,
                is_locked: false,
            },
            ActivitySnapshot {
                timestamp: 30,
                raw_app_id: "code-oss".into(),
                window_title: None,
                idle_sec: 0,
                is_locked: false,
            },
            ActivitySnapshot {
                timestamp: 36_000,
                raw_app_id: "code-oss".into(),
                window_title: None,
                idle_sec: 36_000,
                is_locked: false,
            },
        ]);

        let mut tracker = SessionTracker::new(Platform::Linux, 300, 60);
        for _ in 0..3 {
            tracker.poll(&mut mock).unwrap();
        }

        let idle = tracker.active_session().expect("idle session should start");
        assert!(idle.is_idle);
        assert_eq!(idle.started_at, 36_000);
        assert_eq!(idle.ended_at, 36_000);
        assert_eq!(idle.duration_sec, 0);
    }

    #[test]
    fn test_idle_backdating_clamps_to_started_at() {
        let mut mock = MockActivityCollector::new(vec![
            ActivitySnapshot {
                timestamp: 200,
                raw_app_id: "code-oss".into(),
                window_title: Some("lib.rs".into()),
                idle_sec: 0,
                is_locked: false,
            },
            ActivitySnapshot {
                timestamp: 250,
                raw_app_id: "code-oss".into(),
                window_title: Some("lib.rs".into()),
                idle_sec: 300,
                is_locked: false,
            },
        ]);

        let mut tracker = SessionTracker::new(Platform::Linux, 300, 60);
        tracker.poll(&mut mock).unwrap();
        tracker.poll(&mut mock).unwrap();

        assert_eq!(tracker.finalized_sessions().len(), 1);
        let finished = &tracker.finalized_sessions()[0];
        assert_eq!(finished.started_at, 200);
        assert_eq!(finished.ended_at, 200);
        assert_eq!(finished.duration_sec, 0);
        assert!(!finished.is_idle);
        assert!(finished.is_finalized);

        let idle = tracker.active_session().expect("idle session should start");
        assert!(idle.is_idle);
        assert_eq!(idle.started_at, 200);
        assert_eq!(idle.ended_at, 250);
        assert_eq!(idle.duration_sec, 50);
    }

    #[test]
    fn test_transition_from_idle_back_to_active_app() {
        let mut mock = MockActivityCollector::new(vec![
            ActivitySnapshot {
                timestamp: 0,
                raw_app_id: "code-oss".into(),
                window_title: Some("lib.rs".into()),
                idle_sec: 0,
                is_locked: false,
            },
            ActivitySnapshot {
                timestamp: 50,
                raw_app_id: "code-oss".into(),
                window_title: Some("lib.rs".into()),
                idle_sec: 0,
                is_locked: false,
            },
            ActivitySnapshot {
                timestamp: 100,
                raw_app_id: "code-oss".into(),
                window_title: Some("lib.rs".into()),
                idle_sec: 0,
                is_locked: false,
            },
            ActivitySnapshot {
                timestamp: 150,
                raw_app_id: "code-oss".into(),
                window_title: Some("lib.rs".into()),
                idle_sec: 50,
                is_locked: false,
            },
            ActivitySnapshot {
                timestamp: 200,
                raw_app_id: "code-oss".into(),
                window_title: Some("lib.rs".into()),
                idle_sec: 100,
                is_locked: false,
            },
            ActivitySnapshot {
                timestamp: 250,
                raw_app_id: "code-oss".into(),
                window_title: Some("lib.rs".into()),
                idle_sec: 150,
                is_locked: false,
            },
            ActivitySnapshot {
                timestamp: 300,
                raw_app_id: "code-oss".into(),
                window_title: Some("lib.rs".into()),
                idle_sec: 200,
                is_locked: false,
            },
            ActivitySnapshot {
                timestamp: 350,
                raw_app_id: "code-oss".into(),
                window_title: Some("lib.rs".into()),
                idle_sec: 250,
                is_locked: false,
            },
            ActivitySnapshot {
                timestamp: 400,
                raw_app_id: "code-oss".into(),
                window_title: Some("lib.rs".into()),
                idle_sec: 300,
                is_locked: false,
            },
            ActivitySnapshot {
                timestamp: 450,
                raw_app_id: "brave-browser".into(),
                window_title: Some("Docs".into()),
                idle_sec: 0,
                is_locked: false,
            },
        ]);

        let mut tracker = SessionTracker::new(Platform::Linux, 300, 60);
        for _ in 0..10 {
            tracker.poll(&mut mock).unwrap();
        }

        assert_eq!(tracker.finalized_sessions().len(), 2);
        let idle = &tracker.finalized_sessions()[1];
        assert!(idle.is_idle);
        assert!(idle.is_finalized);
        assert_eq!(idle.started_at, 100);
        assert_eq!(idle.ended_at, 450);
        assert_eq!(idle.duration_sec, 350);

        let resumed = tracker
            .active_session()
            .expect("active session should resume");
        assert!(!resumed.is_idle);
        assert!(!resumed.is_finalized);
        assert_eq!(resumed.raw_app_id, "brave-browser");
        assert_eq!(resumed.started_at, 450);
        assert_eq!(resumed.ended_at, 450);
        assert_eq!(resumed.duration_sec, 0);
    }

    #[test]
    fn test_lock_immediately_after_poll_gap() {
        let mut mock = MockActivityCollector::new(vec![
            ActivitySnapshot {
                timestamp: 0,
                raw_app_id: "code-oss".into(),
                window_title: Some("lib.rs".into()),
                idle_sec: 0,
                is_locked: false,
            },
            ActivitySnapshot {
                timestamp: 30,
                raw_app_id: "code-oss".into(),
                window_title: Some("lib.rs".into()),
                idle_sec: 0,
                is_locked: false,
            },
            ActivitySnapshot {
                timestamp: 200,
                raw_app_id: "code-oss".into(),
                window_title: Some("lib.rs".into()),
                idle_sec: 0,
                is_locked: true,
            },
            ActivitySnapshot {
                timestamp: 250,
                raw_app_id: "code-oss".into(),
                window_title: Some("lib.rs".into()),
                idle_sec: 300,
                is_locked: false,
            },
        ]);

        let mut tracker = SessionTracker::new(Platform::Linux, 300, 60);
        for _ in 0..3 {
            tracker.poll(&mut mock).unwrap();
        }

        assert!(tracker.active_session().is_none());
        assert_eq!(tracker.finalized_sessions().len(), 1);
        let finished = &tracker.finalized_sessions()[0];
        assert_eq!(finished.started_at, 0);
        assert_eq!(finished.ended_at, 30);
        assert_eq!(finished.duration_sec, 30);

        tracker.poll(&mut mock).unwrap();
        let idle = tracker
            .active_session()
            .expect("idle session should start after unlock");
        assert!(idle.is_idle);
        assert_eq!(idle.started_at, 200);
        assert_eq!(idle.ended_at, 250);
        assert_eq!(idle.duration_sec, 50);
    }

    #[test]
    fn test_clock_rollback_finalizes_and_resets() {
        let mut mock = MockActivityCollector::new(vec![
            ActivitySnapshot {
                timestamp: 10_000,
                raw_app_id: "code-oss".into(),
                window_title: Some("lib.rs".into()),
                idle_sec: 0,
                is_locked: false,
            },
            ActivitySnapshot {
                timestamp: 10_005,
                raw_app_id: "code-oss".into(),
                window_title: Some("lib.rs".into()),
                idle_sec: 0,
                is_locked: false,
            },
            ActivitySnapshot {
                timestamp: 6_400,
                raw_app_id: "code-oss".into(),
                window_title: Some("lib.rs".into()),
                idle_sec: 0,
                is_locked: false,
            },
            ActivitySnapshot {
                timestamp: 6_405,
                raw_app_id: "code-oss".into(),
                window_title: Some("lib.rs".into()),
                idle_sec: 0,
                is_locked: false,
            },
        ]);

        let mut tracker = SessionTracker::new(Platform::Linux, 300, 60);
        for _ in 0..4 {
            tracker.poll(&mut mock).unwrap();
        }

        assert_eq!(tracker.finalized_sessions().len(), 1);
        let first = &tracker.finalized_sessions()[0];
        assert!(first.is_finalized);
        assert_eq!(first.started_at, 10_000);
        assert_eq!(first.ended_at, 10_005);
        assert_eq!(first.duration_sec, 5);

        let second = tracker
            .active_session()
            .expect("new session after rollback");
        assert!(!second.is_finalized);
        assert_eq!(second.started_at, 6_400);
        assert_eq!(second.ended_at, 6_405);
        assert_eq!(second.duration_sec, 5);
    }

    #[test]
    fn test_small_backward_jitter_does_not_shrink_active_session() {
        let mut mock = MockActivityCollector::new(vec![
            ActivitySnapshot {
                timestamp: 10_000,
                raw_app_id: "code-oss".into(),
                window_title: Some("lib.rs".into()),
                idle_sec: 0,
                is_locked: false,
            },
            ActivitySnapshot {
                timestamp: 10_005,
                raw_app_id: "code-oss".into(),
                window_title: Some("lib.rs".into()),
                idle_sec: 0,
                is_locked: false,
            },
            ActivitySnapshot {
                timestamp: 10_003,
                raw_app_id: "code-oss".into(),
                window_title: Some("lib.rs".into()),
                idle_sec: 0,
                is_locked: false,
            },
        ]);

        let mut tracker = SessionTracker::new(Platform::Linux, 300, 60);
        for _ in 0..3 {
            tracker.poll(&mut mock).unwrap();
        }

        assert!(tracker.finalized_sessions().is_empty());
        let active = tracker.active_session().expect("session stays active");
        assert!(!active.is_finalized);
        assert_eq!(active.started_at, 10_000);
        assert_eq!(active.ended_at, 10_005);
        assert_eq!(active.duration_sec, 5);
    }

    #[test]
    fn test_small_backward_jitter_on_switch_and_after_lock_preserves_floor() {
        // App switch with delta = -3 must not shrink previous session.
        let mut mock = MockActivityCollector::new(vec![
            ActivitySnapshot {
                timestamp: 100,
                raw_app_id: "code-oss".into(),
                window_title: None,
                idle_sec: 0,
                is_locked: false,
            },
            ActivitySnapshot {
                timestamp: 105,
                raw_app_id: "code-oss".into(),
                window_title: None,
                idle_sec: 0,
                is_locked: false,
            },
            ActivitySnapshot {
                timestamp: 102,
                raw_app_id: "brave-browser".into(),
                window_title: None,
                idle_sec: 0,
                is_locked: false,
            },
        ]);
        let mut tracker = SessionTracker::new(Platform::Linux, 300, 60);
        for _ in 0..3 {
            tracker.poll(&mut mock).unwrap();
        }
        assert_eq!(tracker.finalized_sessions().len(), 1);
        let prev = &tracker.finalized_sessions()[0];
        assert_eq!(prev.started_at, 100);
        assert_eq!(prev.ended_at, 105);
        assert_eq!(prev.duration_sec, 5);
        let next = tracker.active_session().unwrap();
        assert_eq!(next.raw_app_id, "brave-browser");
        assert_eq!(next.started_at, 105);

        // Start from None after lock with delta = -3 must not overlap floor.
        let mut mock_lock = MockActivityCollector::new(vec![
            ActivitySnapshot {
                timestamp: 100,
                raw_app_id: "code-oss".into(),
                window_title: None,
                idle_sec: 0,
                is_locked: false,
            },
            ActivitySnapshot {
                timestamp: 105,
                raw_app_id: "code-oss".into(),
                window_title: None,
                idle_sec: 0,
                is_locked: true,
            },
            ActivitySnapshot {
                timestamp: 102,
                raw_app_id: "brave-browser".into(),
                window_title: None,
                idle_sec: 0,
                is_locked: false,
            },
        ]);
        let mut lock_tracker = SessionTracker::new(Platform::Linux, 300, 60);
        for _ in 0..3 {
            lock_tracker.poll(&mut mock_lock).unwrap();
        }
        assert_eq!(lock_tracker.finalized_sessions()[0].ended_at, 105);
        let resumed = lock_tracker.active_session().unwrap();
        assert_eq!(resumed.started_at, 105);
        assert_eq!(resumed.ended_at, 105);
    }

    #[test]
    fn test_finalize_at_flushes_and_clamps_active_session() {
        let mut mock = MockActivityCollector::new(vec![ActivitySnapshot {
            timestamp: 100,
            raw_app_id: "code-oss".into(),
            window_title: Some("lib.rs".into()),
            idle_sec: 0,
            is_locked: false,
        }]);
        let mut tracker = SessionTracker::new(Platform::Linux, 300, 60);
        tracker.poll(&mut mock).unwrap();

        tracker.finalize_at(107);
        assert!(tracker.active_session().is_none());
        let finalized = tracker.finalized_sessions();
        assert_eq!(finalized.len(), 1);
        assert!(finalized[0].is_finalized);
        assert_eq!(finalized[0].started_at, 100);
        assert_eq!(finalized[0].ended_at, 107);
        assert_eq!(finalized[0].duration_sec, 7);

        // Finalizing when no session is active is a no-op.
        tracker.finalize_at(200);
        assert_eq!(tracker.finalized_sessions().len(), 1);

        // Shutdown after a gap > max_poll_gap_sec (60) caps at the last checkpoint.
        let mut gap_mock = MockActivityCollector::new(vec![ActivitySnapshot {
            timestamp: 100,
            raw_app_id: "code-oss".into(),
            window_title: None,
            idle_sec: 0,
            is_locked: false,
        }]);
        let mut gap_tracker = SessionTracker::new(Platform::Linux, 300, 60);
        gap_tracker.poll(&mut gap_mock).unwrap();
        gap_tracker.finalize_at(10_000);
        let gap_finished = &gap_tracker.finalized_sessions()[0];
        assert_eq!(gap_finished.ended_at, 100);
        assert_eq!(gap_finished.duration_sec, 0);
    }
}
