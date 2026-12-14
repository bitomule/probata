mod changes;
mod context;
mod coverage;
mod diag;
mod process;
mod fmt;
mod graph;
mod lexer;
mod lsp;
mod model;
mod places;
mod methods;
mod render;
mod boundaries;
mod functions;
mod rename;
mod ledger;
mod syntax;
mod timing;
mod rules;
mod links;
mod verify;
mod reviews;
mod impact;
mod view;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use diag::{Diagnostic, Severity};
use model::{Builder, Model};

const USAGE: &str = "\
probata — an open spec language

usage:
  probata check [paths…] [--root dir] [--against git-rev]
                                parse and lint every .probata file (default: specs/ or .); paths start at
                                --root: the one folder given, or .
  probata fmt [--check] [paths…] rewrite files in the canonical layout; --check only lists them
  probata view [paths…] [--ref component[/id]] [--against git-rev] [--root dir]
                                print the views of the model as JSON (probata.views/0); clients draw them.
                                --against marks every item new, changed, removed or unchanged since git-rev
  probata graph [specs…] [--root dir] [--against git-rev]
                                the spec graph as JSON (probata.graph/0): rules with parent references, the
                                decisions they rest on, their tests and states; --against marks every item
                                against git-rev, by meaning, and says what the change re-opens
  probata coverage [specs…] [--root dir] [--json]
                                which artifacts cite which rules, and the deletion test over the files
                                git tracks under --root (default: .)
  probata validate [specs…] [--root dir] [--json]
                                list every item not valid: checks to run and rules to judge
                                (0 clean, 1 pending, 2 unreadable); runs nothing
  probata verify [specs…] [--root dir] [--all] [--report new.json | --import trusted.json]
                                run the pending checks of each method through its runner and write a pass to
                                the ledger for each that passes; --report and --import exchange method results
                                with CI, never judgements or media
  probata rename <c/rule> (--title TEXT | --to <c/rule>) [specs…] [--root dir]
                                give a rule a new title, or, after moving it in its spec, its new reference;
                                rewrites the marks and [[references]] to it and its children and moves their
                                ledger files, so what passed stays passed
  probata judge <c/rule> <met|unmet> --kind adequate|composition --reasoning TEXT --nearest-wrong TEXT
  probata judge <c/rule> <met|unmet> --method NAME --by agent|person --reasoning TEXT
                                record a validator's judgement: fingerprint to the ledger, reasoning to .probata/runs
  probata status [specs…] [--root dir] [--json] [--strict]
                                every rule as passed, failed, stale or not verified, from the ledger
  probata context [specs…] [--root dir] (<path>… | --component <id> | --changed [<base-rev>]) [--json]
                                what applies to some code before working on it: the components that own the
                                paths (and rules of others that cite them), their rules with how each
                                is proven and its state, the decisions they rest on, the contracts they depend
                                on, and what a change to those files reopens. --changed: the files changed in
                                the working tree and since the merge-base with <base-rev> (default: upstream,
                                else main). Specs are the .probata files given, or --specs dir (default: specs/ or --root).
                                JSON: probata.context/0 (docs/context.md)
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
            // The entry's type comes with the folder listing: a plain file costs no `stat`.
            match e.file_type() {
                // A linked folder inside a project is another view of files found elsewhere (Bazel's
                // `bazel-*` links into its output tree): following it would read each spec twice.
                Ok(t) if t.is_symlink() && path.is_dir() => continue,
                Ok(t) if t.is_dir() => {
                    let name = e.file_name();
                    let name = name.to_string_lossy();
                    if name.starts_with('.') || name == "target" || name == "node_modules" {
                        continue;
                    }
                }
                Ok(t) if t.is_file() => {
                    if path.extension().is_some_and(|x| x == "probata") {
                        out.push(path);
                    }
                    continue;
                }
                _ => {}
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
    spec_roots: Vec<PathBuf>,
    source_hashes: Vec<blake3::Hash>,
}

/// Reads the specs under `paths`; runner paths start at `root`.
pub fn load(paths: &[PathBuf], root: &Path) -> Workspace {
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
    let (model, more) = analyze_at(&sources, root);
    diags.extend(more);
    diags.sort_by(|a, b| (&a.file, a.pos).cmp(&(&b.file, b.pos)));
    let source_hashes = sources.iter().map(|(_, text)| blake3::hash(text.as_bytes())).collect();
    Workspace { model, diags, files, spec_roots: paths.to_vec(), source_hashes }
}

impl Workspace {
    fn ensure_current(&self) -> Result<(), String> {
        if spec_files(&self.spec_roots) != self.files || self.files.iter().zip(&self.source_hashes).any(|(file, expected)| {
            std::fs::read(file).map_or(true, |s| blake3::hash(&s) != *expected)
        }) {
            return Err("specs changed during verification, run probata verify again".into());
        }
        Ok(())
    }
}

/// Parses and checks a set of (name, source) pairs as one workspace.
pub fn analyze(sources: &[(String, String)]) -> (Model, Vec<Diagnostic>) {
    analyze_at(sources, Path::new("."))
}

/// Parses and checks a set of (name, source) pairs as one workspace; the runner packages it
/// names are read from `root`.
pub fn analyze_at(sources: &[(String, String)], root: &Path) -> (Model, Vec<Diagnostic>) {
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
    diags.extend(links::resolve_adrs(&mut model));
    diags.extend(model::check_components(&model));
    diags.extend(links::check(&model));
    diags.extend(methods::package::load(&mut model, root));
    diags.extend(rules::check(&model));
    diags.extend(places::check(&model));
    diags.extend(boundaries::check(&model));
    timing::mark("parse and check specs");
    (model, diags)
}

/// Select the project's own specs without loading nested sample projects.
/// Explicit paths always win. Test discovery still uses the entire project root.
fn default_specs(root: &Path) -> PathBuf {
    let dir = root.join("specs");
    if dir.is_dir() { dir } else { root.to_path_buf() }
}

fn cmd_check(args: &[String]) -> ExitCode {
    if args.last().is_some_and(|s|s=="--against") {
        eprintln!("--against requires a revision");
        return ExitCode::from(2);
    }
    let (opts, _, pos) = options(args, &["--root", "--against"], &[]);
    let mut paths: Vec<PathBuf> = pos.iter().map(PathBuf::from).collect();
    // Paths start at the root: --root, else the one folder given, else here.
    let root = match (opts.iter().find(|(f, _)| f == "--root"), paths.as_slice()) {
        (Some((_, r)), _) => PathBuf::from(r),
        (None, [p]) if p.is_dir() => p.clone(),
        _ => PathBuf::from("."),
    };
    if paths.is_empty() {
        paths.push(default_specs(&root));
    }
    let mut ws = load(&paths, &root);
    if let Some((_,rev)) = opts.iter().find(|(k,_)| k=="--against") {
        let sources = match changes::sources_at(rev,&paths) {
            Ok(s) => s,
            Err(e) => { eprintln!("{e}"); return ExitCode::from(2); }
        };
        // A historical declaration must never start a historical executable.
        let mut old = Model::default();
        for (file, text) in sources {
            let parsed = syntax::parse(&text);
            let mut builder = Builder::new(&mut old, &file);
            builder.file(&parsed);
            if !parsed.errors.is_empty() || builder.diags.iter().any(|d| d.severity == Severity::Error) {
                eprintln!("cannot compare ADRs with malformed baseline {file}");
                return ExitCode::from(2);
            }
        }
        links::resolve_adrs(&mut old);
        for c in old.components.values() {
            for d in &c.decisions {
                let id = format!("{}/{}",c.id,d.id);
                let current = links::find_decision(&ws.model,&id);
                if current.is_some_and(|n| n.title == d.title && n.body == d.body
                    && n.supersedes.as_ref().map(|l|&l.path) == d.supersedes.as_ref().map(|l|&l.path)) { continue; }
                let loc = current.map_or(&d.loc,|n| &n.loc);
                let mut diag = Diagnostic::error(diag::Pos{line:loc.line,col:1}, "P125",
                    format!("ADR {id} changed or disappeared since {rev}. Keep the record and add a new ADR with supersedes."));
                diag.file = loc.file.clone();
                ws.diags.push(diag);
            }
        }
    }
    if ws.files.is_empty() && !ws.diags.iter().any(|d| d.code=="P125") {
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
        "{} files, {} components: {} rules, {} machines, {} terms — {} errors, {} warnings",
        ws.files.len(),
        m.components.len(),
        count(|c| c.rules.len()),
        count(|c| c.machines.len()),
        count(|c| c.terms.len()),
        errors,
        warnings
    );
    if errors > 0 { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}

fn cmd_fmt(args: &[String]) -> ExitCode {
    let check = args.iter().any(|a| a == "--check");
    let rest: Vec<PathBuf> = args.iter().filter(|a| *a != "--check").map(PathBuf::from).collect();
    let rest = if rest.is_empty() { vec![default_specs(Path::new("."))] } else { rest };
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
    let (opts, _, pos) = options(args, &["--ref", "--against", "--root"], &[]);
    let get = |k: &str| opts.iter().find(|(f, _)| f == k).map(|(_, v)| v.clone());
    let only = get("--ref");
    let root = PathBuf::from(get("--root").unwrap_or_else(|| ".".into()));
    let rest: Vec<PathBuf> = if pos.is_empty() { vec![default_specs(&root)] } else { pos.iter().map(PathBuf::from).collect() };
    let ws = load(&rest, &root);
    let errors: Vec<_> = ws.diags.iter().filter(|d| d.severity == Severity::Error).collect();
    if !errors.is_empty() {
        for d in errors {
            eprintln!("{d}");
        }
        eprintln!("no views: fix the errors first (probata check)");
        return ExitCode::FAILURE;
    }
    let base = match get("--against").map(|rev| baseline(&rev, &rest)).transpose() {
        Ok(b) => b,
        Err(code) => return code,
    };
    let cx = base.as_ref().and_then(|_| verify::context(&ws.model, &root).ok());
    let v = view::views_against(&ws.model, only.as_deref(), base.as_ref(), cx.as_ref());
    if v["views"].as_array().is_some_and(|a| a.is_empty()) {
        eprintln!("no views match {}", only.unwrap_or_default());
        return ExitCode::FAILURE;
    }
    println!("{}", serde_json::to_string_pretty(&v).unwrap());
    ExitCode::SUCCESS
}

/// The specs at a git revision, for `--against`; exit 2 when git cannot read them.
fn baseline(rev: &str, specs: &[PathBuf]) -> Result<changes::Baseline, ExitCode> {
    match changes::baseline(rev, specs) {
        Ok(b) => {
            if b.errors > 0 {
                eprintln!("note: the specs at {rev} have {} error(s); compared as far as they could be read", b.errors);
            }
            Ok(b)
        }
        Err(e) => {
            eprintln!("{e}");
            Err(ExitCode::from(2))
        }
    }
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
        specs.push(default_specs(&root));
    }
    let ws = load(&specs, &root);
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

fn load_checked(specs: &[PathBuf], root: &Path) -> Option<Workspace> {
    let ws = load(specs, root);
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
    let specs = if pos.is_empty() { vec![default_specs(&root)] } else { pos.iter().map(PathBuf::from).collect() };
    (root, specs)
}

fn cmd_verify(args: &[String]) -> ExitCode {
    let (opts, on, pos) = options(args, &["--root", "--report", "--import"], &["--all"]);
    let io: Vec<_> = opts.iter().filter(|(k,_)| k != "--root").collect();
    if io.len() > 1 || args.last().is_some_and(|s|matches!(s.as_str(), "--report" | "--import"))
        || io.iter().any(|(k,p)|p.starts_with("--") || (k=="--import" && !on.is_empty())) {
        eprintln!("choose --report NEW_FILE or --import TRUSTED_FILE without --all");
        return ExitCode::from(2);
    }
    let import = io.first().filter(|(k,_)|k=="--import").map(|(_,p)| Path::new(p));
    let export = io.first().filter(|(k,_)|k=="--report").map(|(_,p)| Path::new(p));
    let (root, specs) = root_and_specs(&opts, &pos);
    let Some(ws) = load_checked(&specs, &root) else { return ExitCode::FAILURE };
    let cx = match verification(&ws, &root) {
        Ok(c) => c,
        Err(code) => return code,
    };
    let all = on.iter().any(|x| x == "--all");
    if args.iter().any(|a| a=="--bundle") {
        eprintln!("verify writes .probata/runs/results.json automatically");
        return ExitCode::from(2);
    }
    let execute = || -> Result<Vec<verify::FileRun>, String> {
        let mut runs = vec![];
        if !ws.model.runners.is_empty() {
            ws.ensure_current()?;
            runs.extend(methods::execute(&cx, all, &ws)?);
        }
        if !ws.model.runners.is_empty() || export.is_some() {
            ws.ensure_current()?;
            methods::report::publish(&verify::context(&ws.model, &root)?, export)?;
        }
        Ok(runs)
    };
    let runs = match import.map_or_else(execute, |path| methods::report::import(&cx,path,&ws)) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let has_methods = ws.model.components.values().any(|c| c.rules.iter().any(|r| r.methods().is_some() || r.has_children) || c.machines.iter().any(|m| !m.verify.is_empty()));
    if runs.is_empty() && !has_methods {
        println!("nothing to run: no rule or machine names a method");
        return ExitCode::SUCCESS;
    }
    for r in &runs {
        println!("{} {}  {}", if r.passed { "✓" } else { "✗" }, r.file, r.detail);
    }
    let mut pending = false;
    if has_methods {
        match ws.ensure_current().and_then(|_| verify::context(&ws.model, &root)).and_then(|current| {
            current.memoize_hashes();
            methods::remaining(&current)
        }) {
            Err(e) => { eprintln!("{e}"); return ExitCode::FAILURE; }
            Ok(items) => {
                for i in items {
                    pending |= i.kind != "manual";
                    print_item(&i);
                }
                if !pending { println!("all automated method checks and reviews passed"); }
            }
        }
    }
    if pending || runs.iter().any(|r| !r.passed) { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}

fn cmd_judge(args: &[String]) -> ExitCode {
    let (opts, _, pos) = options(args, &["--root", "--kind", "--reasoning", "--nearest-wrong", "--method", "--by"], &[]);
    let get = |k: &str| opts.iter().find(|(f, _)| f == k).map(|(_, v)| v.clone());
    let [reference, verdict, specs @ ..] = pos.as_slice() else {
        eprintln!("usage: probata judge <component/rule> <met|unmet> (--kind adequate|composition --nearest-wrong \"…\" | --method <name> --by agent|person) --reasoning \"…\" [--root dir] [specs…]");
        return ExitCode::from(2);
    };
    let (root, specs) = root_and_specs(&opts, specs);
    let Some(ws) = load_checked(&specs, &root) else { return ExitCode::FAILURE };
    let cx = match verification(&ws, &root) {
        Ok(c) => c,
        Err(code) => return code,
    };
    let a = verify::JudgeArgs {
        reference: reference.clone(),
        kind: get("--kind").unwrap_or_else(|| if get("--method").is_some() { "judgment".into() } else { String::new() }),
        verdict: verdict.clone(),
        reasoning: get("--reasoning").unwrap_or_default(),
        nearest_wrong: get("--nearest-wrong"),
        method: get("--method"),
        by: get("--by"),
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
    let (opts, on, pos) = options(args, &["--root"], &["--json", "--why"]);
    let why = on.iter().any(|o| o == "--why");
    let (root, specs) = root_and_specs(&opts, &pos);
    let Some(ws) = load_checked(&specs, &root) else { return ExitCode::from(2) };
    let cx = match verification(&ws, &root) {
        Ok(c) => c,
        Err(code) => return code,
    };
    cx.memoize_hashes();
    let items = match verify::validate(&cx) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let pending = items.iter().any(|i| i.kind != "manual");
    if on.iter().any(|o| o == "--json") {
        println!("{}", serde_json::json!({ "status": if pending { "pending" } else { "clean" }, "items": items, "places": places::json(&ws.model) }));
    } else {
        for i in &items { print_item_why(i, why); }
        if !pending {
            println!("clean: no automated checks or judgements pending");
        } else {
            let n = |k: &str| items.iter().filter(|i| i.kind == k).count();
            if n("composition") > 0 { println!("{} parent rules to review against their children", n("composition")); }
            let linked = match n("unrun") {
                0 => String::new(),
                k => format!("{k} linked without a runner, "),
            };
            println!("\npending: {} untested (its author writes the test), {linked}{} checks to run (probata verify), {} judgments to make (probata judge --method), {} adequate to judge (probata judge)",
                n("untested"), n("test"), n("judgment"), n("adequate"));
        }
    }
    if pending { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}

fn print_item(i: &verify::Item) {
    print_item_why(i, false);
}

fn print_item_why(i: &verify::Item, why: bool) {
    print!("{:8} {:7} {}", i.kind, i.state, i.subject);
    if let Some(method) = &i.method { print!(" [{method}]"); }
    println!();
    for r in &i.read { println!("                 {r}"); }
    if why {
        for c in &i.changed { println!("                 why: {c}"); }
    }
}

fn cmd_status(args: &[String]) -> ExitCode {
    let (opts, on, pos) = options(args, &["--root"], &["--json", "--strict"]);
    let (root, specs) = root_and_specs(&opts, &pos);
    let Some(ws) = load_checked(&specs, &root) else { return ExitCode::FAILURE };
    let cx = match verification(&ws, &root) {
        Ok(c) => c,
        Err(code) => return code,
    };
    cx.memoize_hashes();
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
    let incomplete = rows.iter().any(|r| !matches!(r.state, verify::State::Passed | verify::State::Manual));
    if failed || (on.iter().any(|o| o == "--strict") && incomplete) { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}

fn cmd_graph(args: &[String]) -> ExitCode {
    let (opts, _, pos) = options(args, &["--root", "--against"], &[]);
    let (root, specs) = root_and_specs(&opts, &pos);
    let Some(ws) = load_checked(&specs, &root) else { return ExitCode::FAILURE };
    let base = match opts.iter().find(|(f, _)| f == "--against").map(|(_, rev)| baseline(rev, &specs)).transpose() {
        Ok(b) => b,
        Err(code) => return code,
    };
    // States need the files git tracks; outside a repository the graph has none.
    let cx = verify::context(&ws.model, &root).ok();
    match graph::graph(&ws.model, cx.as_ref(), base.as_ref()) {
        Ok(g) => {
            println!("{}", serde_json::to_string_pretty(&g).unwrap());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn cmd_context(args: &[String]) -> ExitCode {
    let mut root = PathBuf::from(".");
    let (mut json, mut specs, mut paths) = (false, vec![], vec![]);
    let (mut component, mut changed): (Option<String>, Option<Option<String>>) = (None, None);
    let mut it = args.iter().peekable();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--root" => root = it.next().map(PathBuf::from).unwrap_or(root),
            "--specs" => specs.extend(it.next().map(PathBuf::from)),
            "--json" => json = true,
            "--component" => component = it.next().cloned(),
            "--changed" => changed = Some(it.next_if(|n| !n.starts_with("--")).cloned()),
            p if p.ends_with(".probata") && Path::new(p).is_file() => specs.push(PathBuf::from(p)),
            p => paths.push(p.to_string()),
        }
    }
    let scopes = [!paths.is_empty(), component.is_some(), changed.is_some()].iter().filter(|x| **x).count();
    if scopes != 1 {
        eprintln!("usage: probata context [specs…] [--root dir] (<path>… | --component <id> | --changed [<base-rev>]) [--json]");
        return ExitCode::from(2);
    }
    if specs.is_empty() {
        specs.push(default_specs(&root));
    }
    timing::mark("start");
    let Some(ws) = load_checked(&specs, &root) else { return ExitCode::FAILURE };
    // States and what reopens need the files git tracks; outside a repository they are null.
    let cx = verify::context(&ws.model, &root).ok();
    if let Some(cx) = &cx {
        cx.memoize_hashes();
    }
    let scope = if let Some(id) = component {
        context::Scope::Component(id)
    } else if let Some(base) = changed {
        if cx.is_none() {
            eprintln!("--changed needs a git repository: {} is not in one", root.display());
            return ExitCode::from(2);
        }
        match context::changed_files(&root, base.as_deref()) {
            Ok((base, files)) => context::Scope::Changed { base, files },
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::from(2);
            }
        }
    } else {
        context::Scope::Paths(paths.iter().map(|p| context::relative_to_root(&root, p)).collect())
    };
    match context::context(&ws.model, &root, &ws.files, cx.as_ref(), &scope) {
        Ok(v) => {
            timing::mark("context");
            if json {
                println!("{}", serde_json::to_string_pretty(&v).unwrap());
            } else {
                print!("{}", context::text(&v));
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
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

fn cmd_rename(args: &[String]) -> ExitCode {
    let (opts, _, pos) = options(args, &["--root", "--title", "--to"], &[]);
    let value = |flag: &str| opts.iter().find(|(f, _)| f == flag).map(|(_, v)| v.clone());
    let target = match (value("--title"), value("--to")) {
        (Some(title), None) => rename::Target::Title(title),
        (None, Some(to)) => rename::Target::Reference(to),
        _ => {
            eprintln!("probata rename <c/rule> needs --title TEXT or --to <c/rule>");
            return ExitCode::from(2);
        }
    };
    let Some((from, specs)) = pos.split_first() else {
        eprintln!("probata rename needs the reference of the rule to rename");
        return ExitCode::from(2);
    };
    let (root, specs) = root_and_specs(&opts, specs);
    let Some(ws) = load_checked(&specs, &root) else { return ExitCode::FAILURE };
    let result = coverage::git_files(&root).and_then(|files| rename::rename(&ws.model, &ws.files, &root, &files, from, target));
    match result {
        Ok(report) => {
            println!("{} -> {}", report.from, report.to);
            for f in &report.rewritten {
                println!("  rewrote {f}");
            }
            for m in &report.moved {
                println!("  moved {m}");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("probata rename: {e}");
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
    match args.first().map(String::as_str) {
        Some("--version" | "version") => {
            println!("probata {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some("check") => cmd_check(&args[1..]),
        Some("fmt") => cmd_fmt(&args[1..]),
        Some("view") => cmd_view(&args[1..]),
        Some("coverage") => cmd_coverage(&args[1..]),
        Some("graph") => cmd_graph(&args[1..]),
        Some("context") => cmd_context(&args[1..]),
        Some("verify") => cmd_verify(&args[1..]),
        Some("judge") => cmd_judge(&args[1..]),
        Some("rename") => cmd_rename(&args[1..]),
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
