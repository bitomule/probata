// implements: runtime
//! Runs an executable that speaks a JSON protocol: one request on its stdin, one response on
//! its stdout, within a time limit. Runners use it to run a method's checks.

use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::model::RunnerDecl;

/// The largest response Probata reads.
pub const MAX_RESPONSE: usize = 4 << 20;
/// How long a run may take unless the runner's `timeout` setting says otherwise.
pub const RUN: Duration = Duration::from_secs(3600);
/// How long a run whose extension measures execution may take, queue included, unless `hang` says.
pub const HANG: Duration = Duration::from_secs(4 * 3600);
/// How long an executable has to stop after it is asked to, before it is killed.
pub const STOP: Duration = Duration::from_secs(15);

/// Calls an executable: one request on stdin, one response on stdout, within `timeout`.
pub fn call(exe: &Path, root: &Path, request: &Value, timeout: Duration) -> Result<Value, String> {
    let mut child = Command::new(exe)
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()
        .map_err(|e| format!("cannot start {}: {e}", exe.display()))?;
    let body = request.to_string();
    let mut stdin = child.stdin.take().unwrap();
    // The executable may answer without reading everything: a closed pipe is not an error.
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(body.as_bytes());
    });
    let mut stdout = child.stdout.take().unwrap();
    let reader = std::thread::spawn(move || {
        let mut buf = vec![];
        let _ = (&mut stdout).take(MAX_RESPONSE as u64 + 1).read_to_end(&mut buf);
        // Drain the rest so the executable never blocks on a full pipe.
        let _ = std::io::copy(&mut stdout, &mut std::io::sink());
        buf
    });
    let mut stderr = child.stderr.take().unwrap();
    let errors = std::thread::spawn(move || {
        let mut buf = vec![];
        let _ = stderr.read_to_end(&mut buf);
        buf
    });
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) if started.elapsed() > timeout => {
                // Asked first, so an extension can stop the tools it started in their own sessions.
                let group = format!("-{}", child.id());
                let _ = Command::new("kill").args(["-TERM", &group]).status();
                let asked = Instant::now();
                while asked.elapsed() < STOP && matches!(child.try_wait(), Ok(None)) {
                    std::thread::sleep(Duration::from_millis(20));
                }
                let _ = Command::new("kill").args(["-KILL", &group]).status();
                let _ = child.wait();
                return Err(format!("no answer within {}s: stopped", timeout.as_secs()));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => return Err(e.to_string()),
        }
    };
    let _ = writer.join();
    let out = reader.join().unwrap_or_default();
    let err = errors.join().unwrap_or_default();
    if out.len() > MAX_RESPONSE {
        return Err(format!("its response is larger than {} MiB", MAX_RESPONSE >> 20));
    }
    let tail = || {
        let e = String::from_utf8_lossy(&err);
        let lines: Vec<&str> = e.lines().collect();
        lines[lines.len().saturating_sub(5)..].join("\n")
    };
    let parsed: Result<Value, _> = serde_json::from_slice(&out);
    if !status.success() {
        let why = parsed.ok().and_then(|v| v.get("error").and_then(Value::as_str).map(str::to_string)).unwrap_or_else(tail);
        return Err(format!("failed ({status}): {why}"));
    }
    let v = parsed.map_err(|e| format!("its response is not JSON ({e})"))?;
    if let Some(e) = v.get("error") {
        return Err(format!("failed: {}", e.as_str().unwrap_or(&e.to_string())));
    }
    let expected = request.get("protocol").and_then(Value::as_str).unwrap_or_default();
    match v.get("protocol").and_then(Value::as_str) {
        Some(p) if p == expected => Ok(v),
        Some(p) => Err(format!("it speaks `{p}`, not `{expected}`")),
        None => Err(format!("its response has no `protocol` (`{expected}`)")),
    }
}

pub fn exe(d: &RunnerDecl, root: &Path) -> PathBuf {
    let p = root.join(&d.path);
    std::fs::canonicalize(&p).unwrap_or(p)
}
