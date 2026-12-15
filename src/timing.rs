// implements: runtime
//! `PROBATA_TIMING=1`: each phase a command marks, with the milliseconds since the previous mark,
//! on stderr. Off by default; a mark costs one environment lookup, made once.

use std::sync::Mutex;
use std::sync::OnceLock;
use std::time::Instant;

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("PROBATA_TIMING").is_ok_and(|v| !v.is_empty() && v != "0"))
}

/// Ends a phase: prints its name and how long it took since the previous mark (or the first one).
pub fn mark(phase: &str) {
    if !on() {
        return;
    }
    static LAST: Mutex<Option<(Instant, Instant)>> = Mutex::new(None);
    let now = Instant::now();
    let mut last = LAST.lock().unwrap();
    let (start, prev) = last.unwrap_or((now, now));
    eprintln!("timing: {phase:32} {:8.1} ms  (total {:.1} ms)", (now - prev).as_secs_f64() * 1e3, (now - start).as_secs_f64() * 1e3);
    *last = Some((start, now));
}
