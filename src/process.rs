// implements: runtime
//! Runs an executable that speaks a JSON protocol: one request on its stdin, one response on
//! its stdout, within a time limit. Runners use it to run a method's checks. Every process of
//! Probata starts here, one at a time.

use std::io::{self, Read, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::Mutex;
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

static STARTING: Mutex<()> = Mutex::new(());

/// Starts a process while no other one starts. macOS opens a pipe and closes it to children in two
/// steps: a process started between them keeps the pipe open, and whoever reads it waits for that
/// process to end too. A program that links Probata starts its own processes here for the same reason.
pub fn spawn(command: &mut Command) -> io::Result<Child> {
    let _alone = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    command.spawn()
}

/// Runs a process with no input and gives what it printed.
pub fn output(command: &mut Command) -> io::Result<Output> {
    spawn(command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()))?.wait_with_output()
}

/// The command that sends a signal to a process group. Without `--`, `kill` of procps-ng reads
/// `-1234` as `-1`, which is every process of the user.
fn signal(name: &str, group: u32) -> Command {
    let mut kill = Command::new("kill");
    kill.args([name, "--", &format!("-{group}")]);
    kill
}

/// Calls an executable: one request on stdin, one response on stdout, within `timeout`.
pub fn call(exe: &Path, root: &Path, request: &Value, timeout: Duration) -> Result<Value, String> {
    let mut child = spawn(Command::new(exe)
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0))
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
                let _ = output(&mut signal("-TERM", child.id()));
                let asked = Instant::now();
                while asked.elapsed() < STOP && matches!(child.try_wait(), Ok(None)) {
                    std::thread::sleep(Duration::from_millis(20));
                }
                let _ = output(&mut signal("-KILL", child.id()));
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Each `sleep` lives until the end of the test, so a pipe it kept holds its reader until then.
    #[test]
    fn a_process_that_stays_open_keeps_no_pipe_of_another() {
        const EACH: usize = 4;
        const RUNS: usize = 100;
        const STUCK: Duration = Duration::from_secs(20);
        let read = AtomicUsize::new(0);
        let held = Mutex::new(vec![]);
        let release = || held.lock().unwrap().drain(..).for_each(|mut sleep: Child| {
            let _ = sleep.kill();
            let _ = sleep.wait();
        });
        let on_their_own = std::thread::scope(|s| {
            for _ in 0..EACH {
                s.spawn(|| (0..RUNS).for_each(|_| {
                    let sleep = spawn(Command::new("sleep").arg("600").stdin(Stdio::null()).stdout(Stdio::null())).unwrap();
                    held.lock().unwrap().push(sleep);
                }));
                s.spawn(|| (0..RUNS).for_each(|_| {
                    let out = output(Command::new("echo").arg("read"));
                    read.fetch_add(1, Ordering::SeqCst);
                    assert_eq!(out.unwrap().stdout, b"read\n");
                }));
            }
            let (mut last, mut since) = (0, Instant::now());
            while last < EACH * RUNS && since.elapsed() < STUCK {
                std::thread::sleep(Duration::from_millis(10));
                let now = read.load(Ordering::SeqCst);
                if now != last {
                    (last, since) = (now, Instant::now());
                }
            }
            while read.load(Ordering::SeqCst) < EACH * RUNS {
                release();
                std::thread::sleep(Duration::from_millis(10));
            }
            last
        });
        release();
        assert_eq!(on_their_own, EACH * RUNS, "a reader waited for a process that is not its own");
    }

    #[test]
    fn a_process_starts_only_when_no_other_one_is_starting() {
        let starting = STARTING.lock().unwrap_or_else(|e| e.into_inner());
        let (started, starts) = std::sync::mpsc::channel();
        let run = std::thread::spawn(move || started.send(output(&mut Command::new("true")).unwrap().status.success()).unwrap());
        assert!(starts.recv_timeout(Duration::from_millis(200)).is_err(), "it started while another one was starting");
        drop(starting);
        assert!(starts.recv().unwrap());
        run.join().unwrap();
    }

    #[test]
    fn nothing_starts_a_process_anywhere_else() {
        let mut folders = vec![PathBuf::from("src")];
        let mut elsewhere = vec![];
        while let Some(folder) = folders.pop() {
            for path in std::fs::read_dir(folder).unwrap().map(|e| e.unwrap().path()) {
                if path.is_dir() {
                    folders.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") && path != Path::new("src/process.rs") {
                    let text = std::fs::read_to_string(&path).unwrap();
                    elsewhere.extend(text.lines().filter(|l| [".spawn()", ".output()", ".status()"].iter().any(|call| l.contains(call))).map(|l| format!("{}: {}", path.display(), l.trim())));
                }
            }
        }
        assert!(elsewhere.is_empty(), "start these with process::spawn or process::output:\n{}", elsewhere.join("\n"));
    }

    #[test]
    fn a_signal_names_its_group_after_the_options() {
        for name in ["-TERM", "-KILL"] {
            let kill = signal(name, 1234);
            assert_eq!(kill.get_program(), "kill");
            assert_eq!(kill.get_args().collect::<Vec<_>>(), [name, "--", "-1234"]);
        }
    }
}
