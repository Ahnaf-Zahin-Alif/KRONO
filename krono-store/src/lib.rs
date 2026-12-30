use krono_core::{Platform, Session, SessionTracker};
use rusqlite::{params, Connection, OpenFlags};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppTotal {
    pub raw_app_id: String,
    pub total_sec: i64,
    pub session_count: i64,
}

pub struct SessionStore {
    conn: Connection,
}

impl SessionStore {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref();
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create db directory {}: {e}", parent.display()))?;
        }
        let conn = Connection::open(path)
            .map_err(|e| format!("failed to open sqlite db {}: {e}", path.display()))?;
        Self::init(conn)
    }

    pub fn open_read_only(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref();
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|e| format!("failed to open sqlite db read-only {}: {e}", path.display()))?;
        conn.execute_batch("PRAGMA busy_timeout = 3000;")
            .map_err(|e| format!("failed to set busy_timeout: {e}"))?;
        Ok(Self { conn })
    }

    pub fn open_in_memory() -> Result<Self, String> {
        let conn = Connection::open_in_memory()
            .map_err(|e| format!("failed to open in-memory sqlite db: {e}"))?;
        Self::init(conn)
    }

    fn init(conn: Connection) -> Result<Self, String> {
        conn.execute_batch(
            "PRAGMA busy_timeout = 3000;
             PRAGMA journal_mode = WAL;
             CREATE TABLE IF NOT EXISTS sessions (
                id TEXT PRIMARY KEY,
                raw_app_id TEXT NOT NULL,
                platform TEXT NOT NULL,
                window_title TEXT,
                started_at INTEGER NOT NULL,
                ended_at INTEGER NOT NULL,
                duration_sec INTEGER NOT NULL,
                is_idle INTEGER NOT NULL,
                is_finalized INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_sessions_ended_at ON sessions(ended_at);
            DROP INDEX IF EXISTS idx_sessions_started_at;",
        )
        .map_err(|e| format!("failed to initialize schema: {e}"))?;
        Ok(Self { conn })
    }

    pub fn upsert_session(&self, s: &Session) -> Result<(), String> {
        upsert_with(&self.conn, s)
    }

    pub fn finalize_stale(&self) -> Result<usize, String> {
        self.conn
            .execute(
                "UPDATE sessions SET is_finalized = 1 WHERE is_finalized = 0",
                [],
            )
            .map_err(|e| format!("failed to finalize stale sessions: {e}"))
    }

    pub fn sync_tracker(&mut self, tracker: &mut SessionTracker) -> Result<(), String> {
        let tx = self
            .conn
            .transaction()
            .map_err(|e| format!("failed to begin sqlite transaction: {e}"))?;

        for s in tracker.finalized_sessions() {
            upsert_with(&tx, s)?;
        }
        if let Some(active) = tracker.active_session() {
            upsert_with(&tx, active)?;
        }

        tx.commit()
            .map_err(|e| format!("failed to commit sqlite transaction: {e}"))?;
        tracker.drain_finalized();
        Ok(())
    }

    pub fn app_totals(&self, since_ts: Option<i64>) -> Result<Vec<AppTotal>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT raw_app_id,
                        SUM(CASE WHEN ?1 IS NULL THEN duration_sec ELSE ended_at - MAX(started_at, ?1) END) AS total_sec,
                        COUNT(*) AS session_count
                 FROM sessions
                 WHERE is_idle = 0 AND (?1 IS NULL OR ended_at > ?1)
                 GROUP BY raw_app_id
                 ORDER BY total_sec DESC, raw_app_id ASC",
            )
            .map_err(|e| format!("failed to prepare app_totals query: {e}"))?;

        let rows = stmt
            .query_map(params![since_ts], |row| {
                Ok(AppTotal {
                    raw_app_id: row.get(0)?,
                    total_sec: row.get(1)?,
                    session_count: row.get(2)?,
                })
            })
            .map_err(|e| format!("failed to query app_totals: {e}"))?;

        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("failed to read app_totals row: {e}"))
    }

    pub fn recent_sessions(&self, limit: usize) -> Result<Vec<Session>, String> {
        let limit_i64 = i64::try_from(limit).unwrap_or(i64::MAX);
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, raw_app_id, platform, window_title,
                        started_at, ended_at, duration_sec, is_idle, is_finalized
                 FROM sessions
                 ORDER BY ended_at DESC, started_at DESC
                 LIMIT ?1",
            )
            .map_err(|e| format!("failed to prepare recent_sessions query: {e}"))?;

        let rows = stmt
            .query_map(params![limit_i64], |row| {
                let platform_raw: String = row.get(2)?;
                let platform = match platform_raw.as_str() {
                    "windows" => Platform::Windows,
                    "android" => Platform::Android,
                    _ => Platform::Linux,
                };
                Ok(Session {
                    id: row.get(0)?,
                    raw_app_id: row.get(1)?,
                    platform,
                    window_title: row.get(3)?,
                    started_at: row.get(4)?,
                    ended_at: row.get(5)?,
                    duration_sec: row.get(6)?,
                    is_idle: row.get::<_, i64>(7)? != 0,
                    is_finalized: row.get::<_, i64>(8)? != 0,
                })
            })
            .map_err(|e| format!("failed to query recent_sessions: {e}"))?;

        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("failed to read recent_sessions row: {e}"))
    }

    pub fn session_count(&self) -> Result<i64, String> {
        self.conn
            .query_row("SELECT COUNT(*) FROM sessions", [], |r| r.get(0))
            .map_err(|e| format!("failed to count sessions: {e}"))
    }
}

fn upsert_with(conn: &Connection, s: &Session) -> Result<(), String> {
    conn.execute(
        "INSERT INTO sessions (
            id, raw_app_id, platform, window_title,
            started_at, ended_at, duration_sec, is_idle, is_finalized
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
        ON CONFLICT(id) DO UPDATE SET
            raw_app_id = excluded.raw_app_id,
            platform = excluded.platform,
            window_title = excluded.window_title,
            started_at = excluded.started_at,
            ended_at = excluded.ended_at,
            duration_sec = excluded.duration_sec,
            is_idle = excluded.is_idle,
            is_finalized = excluded.is_finalized",
        params![
            s.id,
            s.raw_app_id,
            platform_str(&s.platform),
            s.window_title,
            s.started_at,
            s.ended_at,
            s.duration_sec,
            i64::from(s.is_idle),
            i64::from(s.is_finalized),
        ],
    )
    .map_err(|e| format!("failed to upsert session {}: {e}", s.id))?;
    Ok(())
}

fn platform_str(platform: &Platform) -> &'static str {
    match platform {
        Platform::Linux => "linux",
        Platform::Windows => "windows",
        Platform::Android => "android",
    }
}

pub fn default_db_path() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg).join("krono").join("krono.db");
        }
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
    PathBuf::from(home)
        .join(".local")
        .join("share")
        .join("krono")
        .join("krono.db")
}

pub fn format_duration(sec: i64) -> String {
    let clamped = sec.max(0);
    let h = clamped / 3600;
    let m = (clamped % 3600) / 60;
    let s = clamped % 60;
    if h > 0 {
        format!("{h}h {m:02}m {s:02}s")
    } else if m > 0 {
        format!("{m}m {s:02}s")
    } else {
        format!("{s}s")
    }
}

pub fn local_midnight_unix_sec() -> Result<i64, String> {
    let output = Command::new("date")
        .args(["-d", "today 00:00:00", "+%s"])
        .output()
        .map_err(|e| format!("failed to run date: {e}"))?;
    if !output.status.success() {
        return Err(format!("date exited with status {}", output.status));
    }
    let text =
        std::str::from_utf8(&output.stdout).map_err(|e| format!("date output not utf-8: {e}"))?;
    text.trim()
        .parse::<i64>()
        .map_err(|e| format!("invalid timestamp from date: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use krono_core::{ActivitySnapshot, MockActivityCollector};

    #[test]
    fn test_upsert_active_then_finalize_single_row() {
        let store = SessionStore::open_in_memory().unwrap();
        let active = Session {
            id: "00000000-0000-4000-8000-000000000001".into(),
            raw_app_id: "code-oss".into(),
            platform: Platform::Linux,
            window_title: Some("lib.rs".into()),
            started_at: 100,
            ended_at: 120,
            duration_sec: 20,
            is_idle: false,
            is_finalized: false,
        };
        store.upsert_session(&active).unwrap();

        let finalized = Session {
            ended_at: 150,
            duration_sec: 50,
            is_finalized: true,
            ..active
        };
        store.upsert_session(&finalized).unwrap();

        assert_eq!(store.session_count().unwrap(), 1);
        let totals = store.app_totals(None).unwrap();
        assert_eq!(
            totals,
            vec![AppTotal {
                raw_app_id: "code-oss".into(),
                total_sec: 50,
                session_count: 1,
            }]
        );
    }

    #[test]
    fn test_sync_tracker_drains_finalized_and_totals_exclude_idle() {
        let mut store = SessionStore::open_in_memory().unwrap();
        let mut tracker = SessionTracker::new(Platform::Linux, 300, 60);

        let mut mock = MockActivityCollector::new(vec![
            ActivitySnapshot {
                timestamp: 0,
                raw_app_id: "code-oss".into(),
                window_title: Some("a".into()),
                idle_sec: 0,
                is_locked: false,
            },
            ActivitySnapshot {
                timestamp: 30,
                raw_app_id: "code-oss".into(),
                window_title: Some("b".into()),
                idle_sec: 0,
                is_locked: false,
            },
            ActivitySnapshot {
                timestamp: 60,
                raw_app_id: "zen".into(),
                window_title: Some("Docs".into()),
                idle_sec: 0,
                is_locked: false,
            },
            ActivitySnapshot {
                timestamp: 100,
                raw_app_id: "zen".into(),
                window_title: Some("Docs".into()),
                idle_sec: 0,
                is_locked: false,
            },
        ]);

        for _ in 0..4 {
            tracker.poll(&mut mock).unwrap();
            store.sync_tracker(&mut tracker).unwrap();
        }
        assert!(tracker.finalized_sessions().is_empty());

        store
            .upsert_session(&Session {
                id: "00000000-0000-4000-8000-000000000099".into(),
                raw_app_id: "idle".into(),
                platform: Platform::Linux,
                window_title: None,
                started_at: 100,
                ended_at: 400,
                duration_sec: 300,
                is_idle: true,
                is_finalized: true,
            })
            .unwrap();

        assert_eq!(store.session_count().unwrap(), 3);
        assert_eq!(
            store.app_totals(None).unwrap(),
            vec![
                AppTotal {
                    raw_app_id: "code-oss".into(),
                    total_sec: 60,
                    session_count: 1,
                },
                AppTotal {
                    raw_app_id: "zen".into(),
                    total_sec: 40,
                    session_count: 1,
                },
            ]
        );
        assert_eq!(
            store.app_totals(Some(60)).unwrap(),
            vec![AppTotal {
                raw_app_id: "zen".into(),
                total_sec: 40,
                session_count: 1,
            }]
        );
        // Cross-window boundary: code-oss (0..60) contributes 20s after t=40.
        assert_eq!(
            store.app_totals(Some(40)).unwrap(),
            vec![
                AppTotal {
                    raw_app_id: "zen".into(),
                    total_sec: 40,
                    session_count: 1,
                },
                AppTotal {
                    raw_app_id: "code-oss".into(),
                    total_sec: 20,
                    session_count: 1,
                },
            ]
        );
    }

    #[test]
    fn test_open_on_disk_handles_bare_filename_and_wal() {
        struct Cleanup([String; 3]);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                for f in &self.0 {
                    let _ = std::fs::remove_file(f);
                }
            }
        }

        let bare = format!("krono-test-{}.db", std::process::id());
        let _cleanup = Cleanup([bare.clone(), format!("{bare}-wal"), format!("{bare}-shm")]);

        let store = SessionStore::open(&bare).unwrap();
        let mode: String = store
            .conn
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mode.to_lowercase(), "wal");
        let timeout: i64 = store
            .conn
            .query_row("PRAGMA busy_timeout", [], |r| r.get(0))
            .unwrap();
        assert_eq!(timeout, 3000);
        assert_eq!(store.session_count().unwrap(), 0);

        store
            .upsert_session(&Session {
                id: "00000000-0000-4000-8000-000000000010".into(),
                raw_app_id: "older".into(),
                platform: Platform::Linux,
                window_title: None,
                started_at: 10,
                ended_at: 20,
                duration_sec: 10,
                is_idle: false,
                is_finalized: true,
            })
            .unwrap();
        store
            .upsert_session(&Session {
                id: "00000000-0000-4000-8000-000000000011".into(),
                raw_app_id: "newer".into(),
                platform: Platform::Linux,
                window_title: Some("Title".into()),
                started_at: 30,
                ended_at: 60,
                duration_sec: 30,
                is_idle: false,
                is_finalized: false,
            })
            .unwrap();

        let ro = SessionStore::open_read_only(&bare).unwrap();
        let recent = ro.recent_sessions(1).unwrap();
        assert_eq!(recent.len(), 1);
        assert_eq!(recent[0].raw_app_id, "newer");
        assert_eq!(recent[0].window_title.as_deref(), Some("Title"));
        assert!(!recent[0].is_finalized);

        assert_eq!(store.finalize_stale().unwrap(), 1);
        let recent_after = ro.recent_sessions(1).unwrap();
        assert!(recent_after[0].is_finalized);
    }

    #[test]
    fn test_format_duration() {
        assert_eq!(format_duration(-1), "0s");
        assert_eq!(format_duration(0), "0s");
        assert_eq!(format_duration(59), "59s");
        assert_eq!(format_duration(60), "1m 00s");
        assert_eq!(format_duration(3661), "1h 01m 01s");
    }
}
