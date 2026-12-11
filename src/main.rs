mod coverage;
mod diag;
mod fmt;
mod lexer;
mod lsp;
mod model;
mod render;
mod ledger;
mod syntax;
mod types;
mod verify;
mod view;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use diag::{Diagnostic, Severity};
use model::{Builder, Model};

const USAGE: &str = "\
probata — an open spec language

usage:
  probata check [paths…]        parse and lint every .probata file (default: .)
  probata fmt [--check] [paths…] rewrite files in the canonical layout; --check only lists them
  probata view [paths…] [--ref component[/id]]
                                print the views of the model as JSON (probata.views/0); clients draw them
  probata coverage [specs…] [--root dir] [--json]
                                which artifacts cite which rules, and the deletion test over the files
                                git tracks under --root (default: .)
  probata validate [specs…] [--root dir] [--json]
                                list every item not valid: tests to run, adequate and judged rules to judge
                                (0 clean, 1 pending, 2 unreadable); never runs anything
  probata verify [specs…] [--root dir] [--all]
                                run the pending tests through the runner of their extension (bazel, mav) and
                                write a pass to the ledger for each that passes
  probata judge <c/rule> <met|unmet> --kind adequate|judged --reasoning TEXT [--nearest-wrong TEXT]
                                record a validator's judgement: fingerprint to the ledger, reasoning to .probata/runs
  probata status [specs…] [--root dir] [--json] [--strict]
                                every rule as passed, failed, stale or not verified, from the ledger
  probata register-merge-driver [program] [--root dir]
                                route .probata/ledger through `probata merge-ledger` in this repo
  probata lsp                   language server over stdio (diagnostics, formatting, completion, hover,
                                go to definition), for VS Code or any LSP editor
";

/// Every `.probata` file under the given paths, sorted, skipping hidden dirs and `target`.
fn spec_files(paths: &[PathBuf]) -> Vec<PathBuf> {
    fn walk(p: &Path, out: &mut Vec<PathBuf>) {
        if p.is_file() {
            if p.extension().is_some_and(|e| e == "probata") {
                out.push(p.to_path_buf());
            }
            return;
        }
        let Ok(rd) = std::fs::read_dir(p) else { return };
        for e in rd.flatten() {
            let path = e.path();
            let name = e.file_name();
            let name = name.to_string_lossy();
            if path.is_dir() && (name.starts_with('.') || name == "target" || name == "node_modules") {
                continue;
            }
            // A linked folder inside a project is another view of files found elsewhere (Bazel's
            // `bazel-*` links into its output tree): following it would read each spec twice.
            if e.file_type().is_ok_and(|t| t.is_symlink()) && path.is_dir() {
                continue;
            }
            walk(&path, out);
        }
    }
    let mut out = vec![];
    for p in paths {
        walk(p, &mut out);
    }
    out.sort();
    out.dedup();
    out
}

pub struct Workspace {
    pub model: Model,
    pub diags: Vec<Diagnostic>,
    pub files: Vec<PathBuf>,
}

pub fn load(paths: &[PathBuf]) -> Workspace {
    let files = spec_files(paths);
    let mut sources = vec![];
    let mut diags = vec![];
    for f in &files {
        let name = f.display().to_string();
        match std::fs::read_to_string(f) {
            Ok(s) => sources.push((name, s)),
            Err(e) => {
                let mut d = Diagnostic::error(Default::default(), "P000", format!("cannot read: {e}"));
                d.file = name;
                diags.push(d);
            }
        }
    }
    let (model, more) = analyze(&sources);
    diags.extend(more);
    diags.sort_by(|a, b| (&a.file, a.pos).cmp(&(&b.file, b.pos)));
    Workspace { model, diags, files }
}

/// Parses and checks a set of (name, source) pairs as one workspace.
pub fn analyze(sources: &[(String, String)]) -> (Model, Vec<Diagnostic>) {
    let mut model = Model::default();
    let mut diags = vec![];
    for (name, src) in sources {
        let parsed = syntax::parse(src);
        for mut d in parsed.errors.clone() {
            d.file = name.clone();
            diags.push(d);
        }
        let mut b = Builder::new(&mut model, name);
        b.file(&parsed);
        diags.extend(b.diags);
    }
    diags.extend(model::check_components(&model));
    diags.extend(types::check(&model));
    (model, diags)
}

fn cmd_check(paths: &[PathBuf]) -> ExitCode {
    let ws = load(paths);
    if ws.files.is_empty() {
        eprintln!("no .probata files found");
        return ExitCode::from(2);
    }
    for d in &ws.diags {
        println!("{d}");
    }
    let errors = ws.diags.iter().filter(|d| d.severity == Severity::Error).count();
    let warnings = ws.diags.len() - errors;
    let m = &ws.model;
    let count = |f: fn(&model::Component) -> usize| m.components.values().map(f).sum::<usize>();
    println!(
        "{} files, {} components: {} rules ({} cases, {} examples), {} machines, {} terms, {} types — {} errors, {} warnings",
        ws.files.len(),
        m.components.len(),
        count(|c| c.rules.len()),
        count(|c| c.rules.iter().map(|r| r.cases.len()).sum()),
        count(|c| c.rules.iter().map(|r| r.examples.len()).sum()),
        count(|c| c.machines.len()),
        count(|c| c.terms.len()),
        count(|c| c.kinds.len()),
        errors,
        warnings
    );
    if errors > 0 { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}

fn cmd_fmt(args: &[String]) -> ExitCode {
    let check = args.iter().any(|a| a == "--check");
    let rest: Vec<PathBuf> = args.iter().filter(|a| *a != "--check").map(PathBuf::from).collect();
    let rest = if rest.is_empty() { vec![PathBuf::from(".")] } else { rest };
    let (mut changed, mut failed) = (0, 0);
    for f in spec_files(&rest) {
        let Ok(src) = std::fs::read_to_string(&f) else {
            eprintln!("{}: cannot read", f.display());
            failed += 1;
            continue;
        };
        let parsed = syntax::parse(&src);
        if !parsed.errors.is_empty() {
            for mut d in parsed.errors {
                d.file = f.display().to_string();
                eprintln!("{d}");
            }
            eprintln!("{}: not formatted, fix the syntax first", f.display());
            failed += 1;
            continue;
        }
        let out = fmt::format(&parsed);
        if out != src {
            changed += 1;
            if check {
                println!("{}", f.display());
            } else if let Err(e) = std::fs::write(&f, out) {
                eprintln!("{}: cannot write: {e}", f.display());
                failed += 1;
            } else {
                println!("formatted {}", f.display());
            }
        }
    }
    if failed > 0 || (check && changed > 0) { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}

fn cmd_view(args: &[String]) -> ExitCode {
    let mut only = None;
    let mut rest = vec![];
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--ref" {
            only = it.next().cloned();
        } else {
            rest.push(PathBuf::from(a));
        }
    }
    if rest.is_empty() {
        rest.push(PathBuf::from("."));
    }
    let ws = load(&rest);
    let errors: Vec<_> = ws.diags.iter().filter(|d| d.severity == Severity::Error).collect();
    if !errors.is_empty() {
        for d in errors {
            eprintln!("{d}");
        }
        eprintln!("no views: fix the errors first (probata check)");
        return ExitCode::FAILURE;
    }
    let v = view::views(&ws.model, only.as_deref());
    if v["views"].as_array().is_some_and(|a| a.is_empty()) {
        eprintln!("no views match {}", only.unwrap_or_default());
        return ExitCode::FAILURE;
    }
    println!("{}", serde_json::to_string_pretty(&v).unwrap());
    ExitCode::SUCCESS
}

fn cmd_coverage(args: &[String]) -> ExitCode {
    let mut root = PathBuf::from(".");
    let mut json = false;
    let mut specs = vec![];
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--root" => root = it.next().map(PathBuf::from).unwrap_or(root),
            "--json" => json = true,
            _ => specs.push(PathBuf::from(a)),
        }
    }
    if specs.is_empty() {
        specs.push(root.clone());
    }
    let ws = load(&specs);
    let errors: Vec<_> = ws.diags.iter().filter(|d| d.severity == Severity::Error).collect();
    if !errors.is_empty() {
        for d in errors {
            eprintln!("{d}");
        }
        eprintln!("no coverage: fix the errors first (probata check)");
        return ExitCode::FAILURE;
    }
    match coverage::report(&ws.model, &root) {
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
        Ok(rep) => {
            if json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                coverage::print(&rep);
            }
            if rep.problems.iter().any(|p| p.severity == "error") { ExitCode::FAILURE } else { ExitCode::SUCCESS }
        }
    }
}

/// Splits `--flag value` options (repeatable) from positional arguments.
fn options(args: &[String], flags: &[&str], switches: &[&str]) -> (Vec<(String, String)>, Vec<String>, Vec<String>) {
    let (mut opts, mut on, mut pos) = (vec![], vec![], vec![]);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if flags.contains(&a.as_str()) {
            if let Some(v) = it.next() {
                opts.push((a.clone(), v.clone()));
            }
        } else if switches.contains(&a.as_str()) {
            on.push(a.clone());
        } else {
            pos.push(a.clone());
        }
    }
    (opts, on, pos)
}

fn load_checked(specs: &[PathBuf]) -> Option<Workspace> {
    let ws = load(specs);
    if ws.files.is_empty() {
        // Nothing to verify is not "everything verified": give each spec folder as its own argument.
        let given: Vec<String> = specs.iter().map(|p| format!("`{}`", p.display())).collect();
        eprintln!("no .probata files found in {}", given.join(", "));
        return None;
    }
    let errors: Vec<_> = ws.diags.iter().filter(|d| d.severity == Severity::Error).collect();
    if errors.is_empty() {
        return Some(ws);
    }
    for d in errors {
        eprintln!("{d}");
    }
    eprintln!("fix the errors first (probata check)");
    None
}

/// The model, root and verification context shared by verify, judge and status.
fn verification<'a>(ws: &'a Workspace, root: &Path) -> Result<verify::Context<'a>, ExitCode> {
    verify::context(&ws.model, root).map_err(|e| {
        eprintln!("{e}");
        ExitCode::from(2)
    })
}

fn root_and_specs(opts: &[(String, String)], pos: &[String]) -> (PathBuf, Vec<PathBuf>) {
    let root = PathBuf::from(opts.iter().find(|(f, _)| f == "--root").map(|(_, v)| v.clone()).unwrap_or_else(|| ".".into()));
    let specs = if pos.is_empty() { vec![root.clone()] } else { pos.iter().map(PathBuf::from).collect() };
    (root, specs)
}

fn cmd_verify(args: &[String]) -> ExitCode {
    let (opts, on, pos) = options(args, &["--root"], &["--all"]);
    let (root, specs) = root_and_specs(&opts, &pos);
    let Some(ws) = load_checked(&specs) else { return ExitCode::FAILURE };
    let cx = match verification(&ws, &root) {
        Ok(c) => c,
        Err(code) => return code,
    };
    let runs = match verify::verify(&cx, &verify::VerifyOptions { all: on.iter().any(|x| x == "--all") }) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    if runs.is_empty() {
        println!("nothing to run: every test that cites a rule passed at its current fingerprint (or no extension runs them)");
        return ExitCode::SUCCESS;
    }
    for r in &runs {
        println!("{} {}  {}", if r.passed { "✓" } else { "✗" }, r.file, r.detail);
    }
    if runs.iter().any(|r| !r.passed) { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}

fn cmd_judge(args: &[String]) -> ExitCode {
    let (opts, _, pos) = options(args, &["--root", "--kind", "--reasoning", "--nearest-wrong"], &[]);
    let get = |k: &str| opts.iter().find(|(f, _)| f == k).map(|(_, v)| v.clone());
    let [reference, verdict, specs @ ..] = pos.as_slice() else {
        eprintln!("usage: probata judge <component/rule> <met|unmet> --kind adequate|judged --reasoning \"…\" [--nearest-wrong \"…\"] [--root dir] [specs…]");
        return ExitCode::from(2);
    };
    let (root, specs) = root_and_specs(&opts, specs);
    let Some(ws) = load_checked(&specs) else { return ExitCode::FAILURE };
    let cx = match verification(&ws, &root) {
        Ok(c) => c,
        Err(code) => return code,
    };
    let a = verify::JudgeArgs {
        reference: reference.clone(),
        kind: get("--kind").unwrap_or_default(),
        verdict: verdict.clone(),
        reasoning: get("--reasoning").unwrap_or_default(),
        nearest_wrong: get("--nearest-wrong"),
    };
    match verify::judge(&cx, &a) {
        Ok(p) => {
            println!("judged {reference} {} {verdict}: {}", a.kind, p.display());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("not judged: {e}");
            ExitCode::FAILURE
        }
    }
}

fn cmd_validate(args: &[String]) -> ExitCode {
    let (opts, on, pos) = options(args, &["--root"], &["--json"]);
    let (root, specs) = root_and_specs(&opts, &pos);
    let Some(ws) = load_checked(&specs) else { return ExitCode::from(2) };
    let cx = match verification(&ws, &root) {
        Ok(c) => c,
        Err(code) => return code,
    };
    let items = match verify::validate(&cx) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    if on.iter().any(|o| o == "--json") {
        println!("{}", serde_json::json!({ "status": if items.is_empty() { "clean" } else { "pending" }, "items": items }));
    } else if items.is_empty() {
        println!("clean: every test passed and every judgement holds at the current fingerprints");
    } else {
        for i in &items {
            println!("{:8} {:7} {}", i.kind, i.state, i.subject);
            for r in &i.read {
                println!("                 {r}");
            }
        }
        let n = |k: &str| items.iter().filter(|i| i.kind == k).count();
        println!("\npending: {} untested (its author writes the test), {} tests to run (probata verify), {} adequate and {} judged to judge (probata judge)", n("untested"), n("test"), n("adequate"), n("judged"));
    }
    if items.is_empty() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

fn cmd_status(args: &[String]) -> ExitCode {
    let (opts, on, pos) = options(args, &["--root"], &["--json", "--strict"]);
    let (root, specs) = root_and_specs(&opts, &pos);
    let Some(ws) = load_checked(&specs) else { return ExitCode::FAILURE };
    let cx = match verification(&ws, &root) {
        Ok(c) => c,
        Err(code) => return code,
    };
    let rows = match verify::status(&cx) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    if on.iter().any(|o| o == "--json") {
        println!("{}", serde_json::to_string_pretty(&rows).unwrap());
    } else {
        verify::print_status(&rows);
    }
    let failed = rows.iter().any(|r| r.state == verify::State::Failed);
    let incomplete = rows.iter().any(|r| r.state != verify::State::Passed);
    if failed || (on.iter().any(|o| o == "--strict") && incomplete) { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}

fn cmd_merge_ledger(args: &[String]) -> ExitCode {
    match ledger::merge_driver(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("probata merge-ledger: {e}");
            ExitCode::FAILURE
        }
    }
}

fn cmd_register(args: &[String]) -> ExitCode {
    let (opts, _, pos) = options(args, &["--root"], &[]);
    let root = PathBuf::from(opts.iter().find(|(f, _)| f == "--root").map(|(_, v)| v.clone()).unwrap_or_else(|| ".".into()));
    let program = pos.first().cloned().or_else(|| std::env::current_exe().ok().map(|p| p.display().to_string())).unwrap_or_default();
    match ledger::register(&root, &program) {
        Ok(msg) => {
            println!("{msg}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("not registered: {e}");
            ExitCode::FAILURE
        }
    }
}

fn main() -> ExitCode {
    // Under `bazel run`, paths are the user's: run from where they typed the command.
    if let Ok(dir) = std::env::var("BUILD_WORKING_DIRECTORY") {
        let _ = std::env::set_current_dir(dir);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let paths = |rest: &[String]| -> Vec<PathBuf> {
        if rest.is_empty() { vec![PathBuf::from(".")] } else { rest.iter().map(PathBuf::from).collect() }
    };
    match args.first().map(String::as_str) {
        Some("--version" | "version") => {
            println!("probata {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some("check") => cmd_check(&paths(&args[1..])),
        Some("fmt") => cmd_fmt(&args[1..]),
        Some("view") => cmd_view(&args[1..]),
        Some("coverage") => cmd_coverage(&args[1..]),
        Some("verify") => cmd_verify(&args[1..]),
        Some("judge") => cmd_judge(&args[1..]),
        Some("validate") => cmd_validate(&args[1..]),
        Some("status") => cmd_status(&args[1..]),
        Some("merge-ledger") => cmd_merge_ledger(&args[1..]),
        Some("register-merge-driver") => cmd_register(&args[1..]),
        Some("lsp") => match lsp::run() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("probata lsp: {e}");
                ExitCode::FAILURE
            }
        },
        _ => {
            eprint!("{USAGE}");
            ExitCode::from(2)
        }
    }
}
