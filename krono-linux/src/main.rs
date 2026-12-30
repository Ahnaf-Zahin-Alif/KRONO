use krono_core::{Platform, Session, SessionTracker};
use krono_linux::{now_unix_sec, HyprlandCollector, DEFAULT_IDLE_THRESHOLD_SEC};
use krono_store::{
    default_db_path, format_duration, local_midnight_unix_sec, AppTotal, SessionStore,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

const DEFAULT_INTERVAL_SEC: u64 = 5;
const DEFAULT_MAX_POLL_GAP_SEC: i64 = 60;
const RECENT_SESSIONS_LIMIT: usize = 30;
const SLEEP_SLICE: Duration = Duration::from_millis(200);
const SIGINT: i32 = 2;
const SIGTERM: i32 = 15;

static SHUTDOWN: AtomicBool = AtomicBool::new(false);

extern "C" {
    fn signal(signum: i32, handler: extern "C" fn(i32)) -> usize;
}

extern "C" fn handle_shutdown_signal(_signum: i32) {
    SHUTDOWN.store(true, Ordering::Relaxed);
}

fn install_signal_handlers() {
    SHUTDOWN.store(false, Ordering::Relaxed);
    unsafe {
        signal(SIGINT, handle_shutdown_signal);
        signal(SIGTERM, handle_shutdown_signal);
    }
}

fn main() {
    if let Err(err) = run(std::env::args().skip(1).collect()) {
        eprintln!("krono-linux: {err}");
        std::process::exit(1);
    }
}

fn run(args: Vec<String>) -> Result<(), String> {
    let cmd = args.first().map(String::as_str).unwrap_or("daemon");
    let mut db_path = default_db_path();
    let mut interval_sec = DEFAULT_INTERVAL_SEC;
    let mut once = false;
    let mut today = false;
    let mut as_json = false;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--db" => {
                i += 1;
                let val = args.get(i).ok_or("--db requires a path")?;
                db_path = PathBuf::from(val);
            }
            "--interval-sec" => {
                i += 1;
                let val = args.get(i).ok_or("--interval-sec requires a number")?;
                interval_sec = val
                    .parse::<u64>()
                    .ok()
                    .filter(|&n| n > 0)
                    .ok_or("--interval-sec must be a positive integer")?;
            }
            "--once" => once = true,
            "--today" => today = true,
            "--json" => as_json = true,
            other => return Err(format!("unknown argument: {other}")),
        }
        i += 1;
    }

    match cmd {
        "daemon" => run_daemon(&db_path, interval_sec, once),
        "summary" => run_summary(&db_path, today, as_json),
        "help" | "-h" | "--help" => {
            println!("Usage:");
            println!("  krono-linux daemon [--db PATH] [--interval-sec N] [--once]");
            println!("  krono-linux summary [--db PATH] [--today] [--json]");
            Ok(())
        }
        other => Err(format!("unknown command: {other}")),
    }
}

fn run_daemon(db_path: &PathBuf, interval_sec: u64, once: bool) -> Result<(), String> {
    install_signal_handlers();
    let mut store = SessionStore::open(db_path)?;
    if let Ok(stale) = store.finalize_stale() {
        if stale > 0 {
            eprintln!("krono-linux: finalized {stale} stale session(s) from previous run");
        }
    }
    let mut collector = HyprlandCollector::new(DEFAULT_IDLE_THRESHOLD_SEC);
    let mut tracker = SessionTracker::new(
        Platform::Linux,
        DEFAULT_IDLE_THRESHOLD_SEC,
        DEFAULT_MAX_POLL_GAP_SEC,
    );

    eprintln!(
        "krono-linux daemon writing to {} (interval {}s)",
        db_path.display(),
        interval_sec
    );

    let interval = Duration::from_secs(interval_sec);
    loop {
        if let Err(err) = tracker.poll(&mut collector) {
            eprintln!("poll warning: {err}");
        } else if let Err(err) = store.sync_tracker(&mut tracker) {
            eprintln!("store warning: {err}");
        }

        if once {
            return Ok(());
        }

        let mut slept = Duration::ZERO;
        while slept < interval && !SHUTDOWN.load(Ordering::Relaxed) {
            let step = (interval - slept).min(SLEEP_SLICE);
            thread::sleep(step);
            slept += step;
        }

        if SHUTDOWN.load(Ordering::Relaxed) {
            if let Ok(now) = now_unix_sec() {
                tracker.finalize_at(now);
            } else if let Some(ended_at) = tracker.active_session().map(|s| s.ended_at) {
                tracker.finalize_at(ended_at);
            }
            if let Err(err) = store.sync_tracker(&mut tracker) {
                eprintln!("shutdown flush warning: {err}");
            }
            eprintln!("krono-linux daemon shutting down cleanly");
            return Ok(());
        }
    }
}

fn check_daemon_active() -> bool {
    Command::new("systemctl")
        .args(["--user", "is-active", "--quiet", "krono.service"])
        .status()
        .is_ok_and(|s| s.success())
}

fn build_summary_json(
    today: bool,
    totals: &[AppTotal],
    recent: &[Session],
    daemon_active: bool,
    loaded_at: i64,
) -> Value {
    let total_sec: i64 = totals.iter().map(|r| r.total_sec).sum();
    let apps: Vec<Value> = totals
        .iter()
        .map(|row| {
            json!({
                "raw_app_id": row.raw_app_id,
                "total_sec": row.total_sec,
                "duration": format_duration(row.total_sec),
                "session_count": row.session_count,
            })
        })
        .collect();
    let recent_rows: Vec<Value> = recent
        .iter()
        .map(|s| {
            json!({
                "raw_app_id": s.raw_app_id,
                "window_title": s.window_title,
                "duration_sec": s.duration_sec,
                "duration": format_duration(s.duration_sec),
                "ended_at": s.ended_at,
                "is_idle": s.is_idle,
                "is_finalized": s.is_finalized,
            })
        })
        .collect();

    json!({
        "scope": if today { "today" } else { "all" },
        "total_sec": total_sec,
        "total_duration": format_duration(total_sec),
        "daemon_active": daemon_active,
        "loaded_at": loaded_at,
        "apps": apps,
        "recent": recent_rows,
    })
}

fn collect_summary_json(db_path: &Path, today: bool, daemon_active: bool) -> Result<Value, String> {
    let loaded_at = now_unix_sec().unwrap_or(0);
    if !db_path.exists() {
        return Ok(build_summary_json(
            today,
            &[],
            &[],
            daemon_active,
            loaded_at,
        ));
    }

    let store = SessionStore::open_read_only(db_path)?;
    let since_ts = if today {
        Some(local_midnight_unix_sec()?)
    } else {
        None
    };
    let totals = store.app_totals(since_ts)?;
    let recent = store.recent_sessions(RECENT_SESSIONS_LIMIT)?;
    Ok(build_summary_json(
        today,
        &totals,
        &recent,
        daemon_active,
        loaded_at,
    ))
}

fn run_summary(db_path: &PathBuf, today: bool, as_json: bool) -> Result<(), String> {
    if as_json {
        let payload = collect_summary_json(db_path, today, check_daemon_active())?;
        println!("{payload}");
        return Ok(());
    }

    if !db_path.exists() {
        println!("No sessions recorded yet in {}.", db_path.display());
        return Ok(());
    }

    let store = SessionStore::open_read_only(db_path)?;
    let since_ts = if today {
        Some(local_midnight_unix_sec()?)
    } else {
        None
    };

    let totals = store.app_totals(since_ts)?;
    if totals.is_empty() {
        println!("No sessions recorded yet in {}.", db_path.display());
        return Ok(());
    }

    println!("{:<28} {:>10} {:>10}", "APP", "DURATION", "SESSIONS");
    for row in totals {
        println!(
            "{:<28} {:>10} {:>10}",
            row.raw_app_id,
            format_duration(row.total_sec),
            row.session_count
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_build_summary_json_empty() {
        let val = build_summary_json(true, &[], &[], false, 1000);
        assert_eq!(val["scope"], "today");
        assert_eq!(val["total_sec"], 0);
        assert_eq!(val["total_duration"], "0s");
        assert_eq!(val["daemon_active"], false);
        assert_eq!(val["loaded_at"], 1000);
        assert_eq!(val["apps"], json!([]));
        assert_eq!(val["recent"], json!([]));
    }

    #[test]
    fn test_build_summary_json_populated() {
        let totals = vec![
            AppTotal {
                raw_app_id: "code".into(),
                total_sec: 125,
                session_count: 2,
            },
            AppTotal {
                raw_app_id: "zen".into(),
                total_sec: 35,
                session_count: 1,
            },
        ];
        let recent = vec![Session {
            id: "00000000-0000-4000-8000-000000000001".into(),
            raw_app_id: "code".into(),
            platform: Platform::Linux,
            window_title: Some("lib.rs".into()),
            started_at: 900,
            ended_at: 960,
            duration_sec: 60,
            is_idle: false,
            is_finalized: false,
        }];
        let val = build_summary_json(false, &totals, &recent, true, 965);
        assert_eq!(val["scope"], "all");
        assert_eq!(val["total_sec"], 160);
        assert_eq!(val["total_duration"], "2m 40s");
        assert_eq!(val["daemon_active"], true);
        assert_eq!(val["apps"][0]["raw_app_id"], "code");
        assert_eq!(val["apps"][0]["duration"], "2m 05s");
        assert_eq!(val["recent"][0]["window_title"], "lib.rs");
        assert_eq!(val["recent"][0]["is_finalized"], false);
    }

    #[test]
    fn test_collect_summary_json_missing_and_empty_db() {
        let missing = PathBuf::from(format!("/tmp/krono-missing-json-{}.db", std::process::id()));
        let missing_val = collect_summary_json(&missing, true, false).unwrap();
        assert_eq!(missing_val["total_sec"], 0);
        assert_eq!(missing_val["apps"], json!([]));
        assert_eq!(missing_val["recent"], json!([]));
        assert!(!missing.exists());

        struct Cleanup([PathBuf; 3]);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                for p in &self.0 {
                    let _ = std::fs::remove_file(p);
                }
            }
        }
        let empty = PathBuf::from(format!("/tmp/krono-empty-json-{}.db", std::process::id()));
        let _cleanup = Cleanup([
            empty.clone(),
            PathBuf::from(format!("{}-wal", empty.display())),
            PathBuf::from(format!("{}-shm", empty.display())),
        ]);
        let _store = SessionStore::open(&empty).unwrap();
        let empty_val = collect_summary_json(&empty, true, true).unwrap();
        assert_eq!(empty_val["scope"], "today");
        assert_eq!(empty_val["total_sec"], 0);
        assert_eq!(empty_val["daemon_active"], true);
        assert_eq!(empty_val["apps"], json!([]));
        assert_eq!(empty_val["recent"], json!([]));
    }
}
