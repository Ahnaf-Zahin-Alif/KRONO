use krono_core::{Platform, SessionTracker};
use krono_linux::HyprlandCollector;
use krono_store::{default_db_path, SessionStore};
use std::path::PathBuf;
use std::process::Command;
use std::thread;
use std::time::Duration;

const DEFAULT_INTERVAL_SEC: u64 = 5;
const DEFAULT_IDLE_THRESHOLD_SEC: u64 = 300;
const DEFAULT_MAX_POLL_GAP_SEC: i64 = 60;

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
            other => return Err(format!("unknown argument: {other}")),
        }
        i += 1;
    }

    match cmd {
        "daemon" => run_daemon(&db_path, interval_sec, once),
        "summary" => run_summary(&db_path, today),
        "help" | "-h" | "--help" => {
            println!("Usage:");
            println!("  krono-linux daemon [--db PATH] [--interval-sec N] [--once]");
            println!("  krono-linux summary [--db PATH] [--today]");
            Ok(())
        }
        other => Err(format!("unknown command: {other}")),
    }
}

fn run_daemon(db_path: &PathBuf, interval_sec: u64, once: bool) -> Result<(), String> {
    let mut store = SessionStore::open(db_path)?;
    let mut collector = HyprlandCollector::new();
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

    loop {
        if let Err(err) = tracker.poll(&mut collector) {
            eprintln!("poll warning: {err}");
        } else if let Err(err) = store.sync_tracker(&mut tracker) {
            eprintln!("store warning: {err}");
        }

        if once {
            return Ok(());
        }
        thread::sleep(Duration::from_secs(interval_sec));
    }
}

fn run_summary(db_path: &PathBuf, today: bool) -> Result<(), String> {
    if !db_path.exists() {
        println!("No sessions recorded yet in {}.", db_path.display());
        return Ok(());
    }

    let store = SessionStore::open(db_path)?;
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

fn local_midnight_unix_sec() -> Result<i64, String> {
    let output = Command::new("date")
        .args(["-d", "today 00:00:00", "+%s"])
        .output()
        .map_err(|e| format!("failed to run date: {e}"))?;
    if !output.status.success() {
        return Err(format!("date exited with status {}", output.status));
    }
    let text = std::str::from_utf8(&output.stdout)
        .map_err(|e| format!("date output not utf-8: {e}"))?;
    text.trim()
        .parse::<i64>()
        .map_err(|e| format!("invalid timestamp from date: {e}"))
}

fn format_duration(sec: i64) -> String {
    let h = sec / 3600;
    let m = (sec % 3600) / 60;
    let s = sec % 60;
    if h > 0 {
        format!("{h}h {m:02}m {s:02}s")
    } else if m > 0 {
        format!("{m}m {s:02}s")
    } else {
        format!("{s}s")
    }
}
