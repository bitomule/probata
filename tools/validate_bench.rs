//! How long `probata validate --list` takes on a made-up project of many checks, and what its ledger
//! weighs (docs/validate-benchmark.md).
//!
//!   validate_bench --checks <n> --dir <folder> [--runs 5] [--phases] [--allow-million] [--probata <binary>]
//!
//! Everything it writes is in a new folder of its own in `--dir`, removed when it ends.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

use probata::ledger::lines;
use probata::{Source, verify};

const CHECKS_PER_COMPONENT: usize = 20;
/// The checks each of a component's test files cites.
const TESTS: [std::ops::Range<usize>; 3] = [0..7, 7..14, 14..20];
const FOLDER_OF: usize = 100;
/// One component in this many depends on the one before it.
const DEPENDS: usize = 4;
/// The most checks made without `--allow-million`.
const USUAL: usize = 100_000;
const BLOCK: u64 = 4096;

struct Target {
    checks: usize,
    first: f64,
    worktree: f64,
    hot: f64,
    ledger: f64,
}

const TARGETS: [Target; 3] = [
    Target { checks: 1_000, first: 1.0, worktree: 0.3, hot: 0.1, ledger: 21e3 },
    Target { checks: 100_000, first: 30.0, worktree: 2.0, hot: 0.3, ledger: 2.1e6 },
    Target { checks: 1_000_000, first: 300.0, worktree: 10.0, hot: 1.0, ledger: 21e6 },
];

struct Options {
    checks: usize,
    dir: PathBuf,
    runs: usize,
    phases: bool,
    probata: PathBuf,
}

fn options() -> Result<Options, String> {
    let (mut checks, mut dir, mut runs, mut phases, mut million, mut probata) = (None, None, 5, false, false, None);
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{arg} needs a value"));
        let number = |text: String| text.parse::<usize>().map_err(|_| format!("`{text}` is not a number"));
        match arg.as_str() {
            "--checks" => checks = Some(number(value()?)?),
            "--dir" => dir = Some(PathBuf::from(value()?)),
            "--runs" => runs = number(value()?)?.max(1),
            "--probata" => probata = Some(PathBuf::from(value()?)),
            "--phases" => phases = true,
            "--allow-million" => million = true,
            _ => return Err(format!("unknown argument {arg}")),
        }
    }
    let checks = checks.ok_or("--checks <n> is missing: 1000, 100000 or 1000000")?;
    if checks < CHECKS_PER_COMPONENT {
        return Err(format!("--checks is at least {CHECKS_PER_COMPONENT}"));
    }
    if checks > USUAL && !million {
        return Err(format!("{checks} checks write hundreds of thousands of files and use gigabytes of memory: add --allow-million"));
    }
    let dir = dir.filter(|d| d.is_absolute() && d.is_dir()).ok_or("--dir <folder> is missing: the full path of a folder that exists")?;
    let probata = probata.ok_or("--probata <binary> is missing")?;
    let probata = probata.canonicalize().map_err(|e| format!("{}: {e}", probata.display()))?;
    Ok(Options { checks, dir, runs, phases, probata })
}

/// The folder of a run, removed with all it holds when the run ends, also by an error.
struct Work(PathBuf);

impl Drop for Work {
    fn drop(&mut self) {
        println!("removing {}", self.0.display());
        if let Err(e) = std::fs::remove_dir_all(&self.0) {
            eprintln!("{} is still there: {e}", self.0.display());
        }
    }
}

fn component(i: usize) -> String {
    format!("c{i:06}")
}

fn folder(i: usize) -> String {
    format!("p{:04}", i / FOLDER_OF)
}

fn code_file(i: usize) -> String {
    format!("src/{}/{}/part_0.rs", folder(i), component(i))
}

/// Code that names nothing, to give a file the size of a small real one.
fn filler(seed: usize) -> String {
    (0..30).fold(String::new(), |mut out, line| {
        let _ = writeln!(out, "pub fn step_{line}(value: u64) -> u64 {{ value.wrapping_mul({}) }}", seed * 31 + line);
        out
    })
}

fn files_of(i: usize) -> Vec<(String, String)> {
    let (id, folder) = (component(i), folder(i));
    let mut feature = format!("Feature: {id}\n");
    for check in 0..CHECKS_PER_COMPONENT {
        let _ = write!(feature, "\n  @unit\n  Scenario: Case {check}\n    When order {check} reaches {id}\n    Then {id} answers {check}\n");
    }
    let mut files = vec![(format!("specs/{folder}/{id}.feature"), feature)];
    if i % DEPENDS == 1 {
        files.push((format!("specs/{folder}/{id}.toml"), format!("depends = [\"{}\"]\n", component(i - 1))));
    }
    files.push((code_file(i), format!(concat!("// ", "implements: {}\n{}"), id, filler(i))));
    files.push((format!("src/{folder}/{id}/part_1.rs"), format!(concat!("// ", "implements: {}/case-1\n{}"), id, filler(i + 1))));
    for (n, cited) in TESTS.into_iter().enumerate() {
        let mut test = String::new();
        for check in cited {
            let _ = writeln!(test, concat!("// ", "spec: {}/case-{} [unit]\nfn case_{}() {{}}"), id, check, check);
        }
        files.push((format!("tests/{folder}/{id}/test_{n}.rs"), test + &filler(i + 2 + n)));
    }
    files
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    let folder = path.parent().ok_or("a file without a folder")?;
    std::fs::create_dir_all(folder).and_then(|()| std::fs::write(path, text)).map_err(|e| format!("{}: {e}", path.display()))
}

/// The answers of `f` for the numbers below `n`, in order, worked out by several threads.
fn spread<R: Send>(n: usize, f: impl Fn(usize) -> Result<R, String> + Sync) -> Result<Vec<R>, String> {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(8);
    let each = n.div_ceil(threads);
    std::thread::scope(|s| {
        let f = &f;
        let parts: Vec<_> = (0..threads).map(|t| s.spawn(move || (t * each..((t + 1) * each).min(n)).map(f).collect::<Result<Vec<R>, String>>())).collect();
        let mut all = vec![];
        for part in parts {
            all.extend(part.join().map_err(|_| "a thread failed".to_string())??);
        }
        Ok(all)
    })
}

fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    let out = isolated(Command::new("git").arg("-C").arg(root).args(args)).stdin(Stdio::null()).output().map_err(|e| format!("git: {e}"))?;
    if !out.status.success() {
        return Err(format!("git {args:?}: {}", String::from_utf8_lossy(&out.stderr)));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Without the variables that would point git or `probata` at the repository this runs from.
fn isolated(command: &mut Command) -> &mut Command {
    ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR", "BUILD_WORKING_DIRECTORY"].iter().fold(command, |c, name| c.env_remove(name))
}

/// The project, committed.
fn generate(root: &Path, components: usize) -> Result<usize, String> {
    write(&root.join("specs/probata.toml"), "[method.unit]\n\n[runner.unit]\npath = \"tools/runner\"\n")?;
    let runner = root.join("tools/runner");
    write(&runner, "#!/bin/sh\nexit 1\n")?;
    git(root, &["init", "-q"])?;
    let files: usize = spread(components, |i| {
        let files = files_of(i);
        files.iter().try_for_each(|(name, text)| write(&root.join(name), text)).map(|()| files.len())
    })?.into_iter().sum();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&runner, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    }
    for (key, value) in [("gc.auto", "0"), ("maintenance.auto", "false"), ("user.name", "Ana"), ("user.email", "ana@example.com"), ("commit.gpgsign", "false")] {
        git(root, &["config", key, value])?;
    }
    git(root, &["add", "-A"])?;
    git(root, &["commit", "-q", "-m", "project"])?;
    Ok(files + 2)
}

/// Records that every component passed at its present state, with a full line of earlier ones.
fn seed(root: &Path, components: usize) -> Result<(), String> {
    let ws = probata::read(&Source::Folder, &[root.join("specs")], root)?;
    if let Some(error) = ws.errors().next() {
        return Err(format!("the made-up project is wrong: {error:?}"));
    }
    if ws.model.components.len() != components {
        return Err(format!("{} components instead of {components}", ws.model.components.len()));
    }
    let cx = verify::context(&ws.model, root)?;
    cx.memoize_hashes();
    let states = spread(components, |i| {
        let id = component(i);
        let c = ws.model.components.get(&id).ok_or_else(|| format!("no component {id}"))?;
        let evaluated = verify::evaluation(&cx, c, &format!("{id}/case-0"))?.ok_or_else(|| format!("{id} has no check"))?;
        evaluated.listed(None).into_iter().find_map(|check| check.fingerprint).ok_or_else(|| format!("{id} has no state"))
    })?;
    let mut files: BTreeMap<String, lines::Lines> = BTreeMap::new();
    for (i, state) in states.into_iter().enumerate() {
        let earlier = (1..lines::KEEP_STATES).map(|n| format!("{:0width$x}", (i as u128 + 1) * 0x9E37_79B9_7F4A_7C15 + n as u128, width = lines::STATE));
        let id = component(i);
        files.entry(lines::key(&id)).or_default().insert(id, std::iter::once(state).chain(earlier).collect());
    }
    let store = cx.ledger()?;
    for (key, of_file) in &files {
        store.write(key, &lines::text(of_file))?;
    }
    store.save()?;
    Ok(())
}

/// How long the command takes, which must end with `code` and name `expected`.
fn list(o: &Options, root: &Path, what: &str, code: i32, expected: &str) -> Result<Duration, String> {
    let mut command = Command::new(&o.probata);
    isolated(&mut command).args(["validate", "--list"]).current_dir(root).stdin(Stdio::null());
    if o.phases {
        command.env("PROBATA_TIMING", "1");
    }
    let start = Instant::now();
    let out = command.output().map_err(|e| format!("{}: {e}", o.probata.display()))?;
    let took = start.elapsed();
    let (said, noted) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    if o.phases {
        println!("-- {what}\n{noted}");
    }
    if out.status.code() != Some(code) || !said.contains(expected) {
        let shown: String = said.chars().chain(noted.chars()).take(2000).collect();
        return Err(format!("{what}: ended with {:?} instead of {code}, or did not say `{expected}`:\n{shown}", out.status.code()));
    }
    Ok(took)
}

fn append(path: &Path, text: &str) -> Result<(), String> {
    let before = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    write(path, &(before + text))
}

fn median(mut times: Vec<Duration>) -> f64 {
    times.sort();
    times[times.len() / 2].as_secs_f64()
}

fn free_bytes(dir: &Path) -> Option<u64> {
    let out = Command::new("df").arg("-Pk").arg(dir).output().ok()?;
    let said = String::from_utf8(out.stdout).ok()?;
    said.lines().nth(1)?.split_whitespace().nth(3)?.parse::<u64>().ok().map(|kb| kb * 1024)
}

fn gigabytes(bytes: u64) -> f64 {
    bytes as f64 / 1e9
}

struct Measured {
    first: f64,
    worktree: f64,
    hot: f64,
    ledger: f64,
}

fn measure(o: &Options, work: &Path) -> Result<Measured, String> {
    let components = o.checks / CHECKS_PER_COMPONENT;
    let root = work.join("project");
    let start = Instant::now();
    let files = generate(&root, components)?;
    seed(&root, components)?;
    println!("made {components} components in {files} files, in {:.1} s", start.elapsed().as_secs_f64());

    let cache = root.join(".git/probata/cache");
    std::fs::remove_dir_all(&cache).map_err(|e| format!("{}: {e}", cache.display()))?;
    let first = list(o, &root, "first time", 0, "clean")?.as_secs_f64();

    let other = work.join("worktree");
    git(&root, &["worktree", "add", "-q", "--detach", other.to_str().ok_or("--dir is not UTF-8")?])?;
    let worktree = list(o, &other, "new worktree", 0, "clean")?.as_secs_f64();

    let mut unchanged = vec![];
    for _ in 0..o.runs {
        unchanged.push(list(o, &root, "nothing changed", 0, "clean")?);
    }
    let mut hot = vec![];
    for run in 0..o.runs {
        // One component changed at a time: the change before is taken back first.
        let i = (run * 7919 + 3) % components;
        let file = root.join(code_file(i));
        let before = std::fs::read_to_string(&file).map_err(|e| e.to_string())?;
        append(&file, "pub fn changed() {}\n")?;
        hot.push(list(o, &root, "one change", 1, &format!("{}/case-19", component(i)))?);
        write(&file, &before)?;
    }
    append(&root.join("specs").join(folder(0)).join(format!("{}.feature", component(0))), "    And it is written down\n")?;
    let of_spec = list(o, &root, "a change to a spec", 1, &format!("{}/case-19", component(0)))?;

    let ledger: f64 = git(&root, &["ls-tree", "-r", "-l", "refs/probata/ledger"])?.lines().filter_map(|l| l.split_whitespace().nth(3)?.parse::<f64>().ok()).sum();
    println!("nothing changed: {:.3} s; a change to a spec, which validates the whole project: {:.3} s", median(unchanged), of_spec.as_secs_f64());
    Ok(Measured { first, worktree, hot: median(hot), ledger })
}

fn run() -> Result<bool, String> {
    let o = options()?;
    let components = (o.checks / CHECKS_PER_COMPONENT) as u64;
    // Each file is there three times: in the project, in git's objects and in the worktree.
    let needed = components * 7 * BLOCK * 3 + o.checks as u64 * 400 + (64 << 20);
    println!("needs about {:.1} GB in {}", gigabytes(needed), o.dir.display());
    let free = free_bytes(&o.dir).ok_or("cannot tell how much disk is free")?;
    if free < needed + needed / 2 {
        return Err(format!("only {:.1} GB are free there, and half as much again as it needs must be", gigabytes(free)));
    }
    let work = o.dir.join(format!("probata-bench-{}-{}", o.checks, std::process::id()));
    std::fs::create_dir(&work).map_err(|e| format!("{}: {e}", work.display()))?;
    let work = Work(work);
    let found = measure(&o, &work.0)?;

    let target = TARGETS.iter().find(|t| t.checks == o.checks);
    let mut met = true;
    println!("\n| {} checks | measured | target | |\n| --- | --- | --- | --- |", o.checks);
    for (what, value, limit, unit) in [
        ("first time (s)", found.first, target.map(|t| t.first), 1.0),
        ("new worktree (s)", found.worktree, target.map(|t| t.worktree), 1.0),
        ("one change (s)", found.hot, target.map(|t| t.hot), 1.0),
        ("ledger (KB)", found.ledger, target.map(|t| t.ledger), 1e3),
    ] {
        let missed = limit.is_some_and(|limit| value > limit);
        met &= !missed;
        println!("| {what} | {:.3} | {} | {} |", value / unit, limit.map_or("-".into(), |l| format!("{}", l / unit)), if missed { "missed" } else { "" });
    }
    Ok(met)
}

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(e) => {
            eprintln!("validate_bench: {e}");
            ExitCode::from(2)
        }
    }
}
