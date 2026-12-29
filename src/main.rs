// implements: runtime

use std::path::{Path, PathBuf};
use std::process::ExitCode;

mod lsp;

use probata::diag::{self, Diagnostic, Severity};
use probata::model;
use probata::merge::Merge;
use probata::{changes, context, coverage, ledger, links, rename, timing, verify};
use probata::{Validation, Workspace, default_specs, load};

const USAGE: &str = "\
probata — specs as Gherkin, linked to the tests that prove them

usage:
  probata init [dir]            start a project: write specs/probata.toml and specs/example.feature under dir (default: .);
                                refuses when specs/probata.toml already exists and changes nothing else
  probata check [paths…] [--root dir] [--against git-rev]
                                parse and lint every .feature, probata.toml, <name>.toml and adr/*.md file (default: specs/ or .); paths start at
                                --root: the one folder given, or .
  probata view [paths…] [--ref component[/id]] [--against git-rev] [--root dir]
                                print the views of the model as JSON (probata.views/0); clients draw them.
                                --against marks every item new, changed, removed or unchanged since git-rev
  probata graph [specs…] [--root dir] [--against git-rev]
                                the spec graph as JSON (probata.graph/0): rules with parent references, the
                                decisions they rest on, their tests and states; --against marks every item
                                against git-rev, by meaning, and says what the change re-opens
  probata coverage [specs…] [--root dir] [--json]
                                which artifacts cite which rules, and the deletion test over the files
                                that count under --root (default: .)
  probata validate [specs…] [--root dir] [--json] [--why] [--list [--targets expression [--runner name]] | --all] [--merge-with git-rev] [--report new.json | --import trusted.json] [--offline | --no-share]
                                run the pending checks a runner can do and write a pass to the ledger for each
                                that passes, then list every item still not valid: checks that failed or have
                                no test, rules to judge (0 clean, 1 pending or failed, 2 unreadable); --list
                                runs nothing, --all runs every check; --targets lists instead, one per line, the
                                targets a runner finds for the expression (a Bazel query, such as //...) that have
                                no pass at their present fingerprint, cited by a rule or not; --merge-with validates what merging git-rev
                                into HEAD would give, in a temporary checkout, and changes no branch and no
                                file of the work tree (2 when they conflict); --report and --import exchange method
                                results with CI, never judgements or media. In git the ledger is the ref
                                refs/probata/ledger: a write fetches the remote's, joins it and pushes;
                                --offline (or PROBATA_OFFLINE=1) keeps it in this clone, and --no-share
                                (or PROBATA_NO_SHARE=1, for a CI that can only read) reads the remote's
                                but never pushes
  probata rename <c/rule> (--title TEXT | --to <c/rule>) [specs…] [--root dir] [--offline | --no-share]
                                give a rule a new title, or, after moving it in its spec, its new reference;
                                rewrites the marks and [[references]] to it and its children and moves their
                                ledger files, so what passed stays passed
  probata migrate [specs…] [--root dir] [--dry-run] [--offline | --no-share]
                                write a project of the form before 0.11 in the form of this version: its specs,
                                probata.toml and the marks of its files, all of them or none, and record again
                                what had passed; --dry-run prints each change and writes nothing
  probata judge <c/rule> <met|unmet> --kind composition --reasoning TEXT --nearest-wrong TEXT [--json] [--offline | --no-share]
  probata judge <c/rule> <met|unmet> --method agent|person|capture|video --by agent|person [--on c/rule] --reasoning TEXT [--json] [--offline | --no-share]
                                record a validator's judgement: fingerprint to the ledger, reasoning to .probata/runs
  probata judge <c/rule> <met|unmet> --kind adequate --reasoning TEXT --nearest-wrong TEXT [--json]
                                check on demand that a rule's passing tests really check it: prints the verdict,
                                its fingerprint and what was read, records nothing (exit 1 when unmet)
  probata status [specs…] [--root dir] [--json] [--strict]
                                every rule as passed, failed, stale or not verified, from the ledger; never
                                uses the network, and says on stderr what is not shared yet
  probata context [specs…] [--root dir] (<path>… | --component <id> | --rule <c/rule> | --changed [<base-rev>]) [--json]
                                what applies to some code before working on it: the components the
                                paths implement (and rules of others that cite them), their rules with how each
                                is proven and its state, the decisions they rest on, the conventions that apply
                                to them, the contracts they depend on, and what a change to those files reopens. --changed: the files changed in
                                the working tree and since the merge-base with <base-rev> (default: upstream,
                                else main). Specs are the .feature files given, or --specs dir (default: specs/ or --root).
                                JSON: probata.context/0 (docs/context.md)
  probata extensions [--root dir] [--json]
                                the installed extensions under extensions/: each capability, what it says it
                                does and how many rules have their tests run by it; reads descriptors, runs nothing
  probata install <folder> [--root dir] [--replace]
                                check an extension's descriptor and copy it to extensions/<name>; runs nothing
  probata lsp                   language server over stdio for .feature files (diagnostics, completion, hover,
                                go to definition), for VS Code or any LSP editor
  probata version               print the version (also --version)

every command takes --help or -h: print its usage and do nothing else
";

fn asks_for_help(arg: &String) -> bool {
    arg == "--help" || arg == "-h"
}

fn usage_of(command: &str) -> Option<String> {
    let mut wanted = false;
    let mut text = String::new();
    for line in USAGE.lines() {
        if let Some(entry) = line.strip_prefix("  probata ") {
            wanted = entry.split_whitespace().next() == Some(command);
        } else if !line.starts_with("   ") {
            wanted = false;
        }
        if wanted {
            text.push_str(line);
            text.push('\n');
        }
    }
    (!text.is_empty()).then(|| format!("usage:\n{text}"))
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
            Ok((s, unread)) if unread.is_empty() => s,
            Ok((_, unread)) => { eprintln!("cannot compare ADRs with malformed baseline {}", unread[0].file); return ExitCode::from(2); }
            Err(e) => { eprintln!("{e}"); return ExitCode::from(2); }
        };
        // A historical declaration must never start a historical executable.
        let (mut old, declared) = probata::declarations(&sources);
        if let Some(bad) = declared.iter().find(|d| d.severity == Severity::Error) {
            eprintln!("cannot compare ADRs with malformed baseline {}", bad.file);
            return ExitCode::from(2);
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
        eprintln!("no spec files found");
        return ExitCode::from(2);
    }
    let diags = ws.check_in(&root);
    for d in &diags {
        println!("{d}");
    }
    let errors = diags.iter().filter(|d| d.severity == Severity::Error).count();
    let warnings = diags.len() - errors;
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
    let v = ws.views(&root, only.as_deref(), base.as_ref());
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
    load_tolerating(specs, root, &[])
}

/// `load_checked`, but the errors of the codes in `tolerated` do not stop it.
fn load_tolerating(specs: &[PathBuf], root: &Path, tolerated: &[&str]) -> Option<Workspace> {
    let ws = load(specs, root);
    if ws.files.is_empty() {
        // Nothing to verify is not "everything verified": give each spec folder as its own argument.
        let given: Vec<String> = specs.iter().map(|p| format!("`{}`", p.display())).collect();
        eprintln!("no spec files found in {}", given.join(", "));
        return None;
    }
    let errors: Vec<_> = ws.diags.iter().filter(|d| d.severity == Severity::Error && !tolerated.contains(&d.code)).collect();
    if errors.is_empty() {
        return Some(ws);
    }
    for d in errors {
        eprintln!("{d}");
    }
    eprintln!("fix the errors first (probata check)");
    None
}

/// Validate, judge and status read the files of the root: exit 2 when they cannot.
fn verification(ws: &Workspace, root: &Path) -> Result<(), ExitCode> {
    verify::context(&ws.model, root).map(|_| ()).map_err(|e| {
        eprintln!("{e}");
        ExitCode::from(2)
    })
}

/// `--offline`: what this command writes stays in this clone. `--no-share`: it reads the remote's
/// ledger but never pushes to it.
fn offline(on: &[String]) {
    if on.iter().any(|o| o == "--offline") {
        ledger::store::set_offline(true);
    }
    if on.iter().any(|o| o == "--no-share") {
        ledger::store::set_no_share(true);
    }
}

fn root_and_specs(opts: &[(String, String)], pos: &[String]) -> (PathBuf, Vec<PathBuf>) {
    let root = PathBuf::from(opts.iter().find(|(f, _)| f == "--root").map(|(_, v)| v.clone()).unwrap_or_else(|| ".".into()));
    let specs = if pos.is_empty() { vec![default_specs(&root)] } else { pos.iter().map(PathBuf::from).collect() };
    (root, specs)
}

fn cmd_judge(args: &[String]) -> ExitCode {
    let (opts, on, pos) = options(args, &["--root", "--kind", "--reasoning", "--nearest-wrong", "--method", "--by", "--on", "--model"], &["--json", "--offline", "--no-share"]);
    offline(&on);
    let get = |k: &str| opts.iter().find(|(f, _)| f == k).map(|(_, v)| v.clone());
    let [reference, verdict, specs @ ..] = pos.as_slice() else {
        eprintln!("usage: probata judge <component/rule> <met|unmet> (--kind adequate|composition --nearest-wrong \"…\" | --method agent|person|capture|video --by agent|person [--on <component/rule>]) --reasoning \"…\" [--json] [--root dir] [specs…]");
        return ExitCode::from(2);
    };
    let (root, specs) = root_and_specs(&opts, specs);
    let Some(ws) = load_checked(&specs, &root) else { return ExitCode::FAILURE };
    if let Err(code) = verification(&ws, &root) {
        return code;
    }
    let a = verify::JudgeArgs {
        reference: reference.clone(),
        kind: get("--kind").unwrap_or_else(|| if get("--method").is_some() { "judgment".into() } else { String::new() }),
        verdict: verdict.clone(),
        reasoning: get("--reasoning").unwrap_or_default(),
        nearest_wrong: get("--nearest-wrong"),
        method: get("--method"),
        by: get("--by"),
        on: get("--on"),
        model: get("--model"),
    };
    match ws.judge(&root, &a) {
        Ok(j) => {
            if on.iter().any(|o| o == "--json") {
                println!("{}", serde_json::json!(j));
            } else if let Some(p) = &j.recorded {
                let on = j.on.as_ref().map(|o| format!(" on {o}")).unwrap_or_default();
                println!("judged {reference} {} {verdict}{on}: {p}", a.kind);
            } else {
                println!("judged {reference} adequate {verdict} at {} (on demand: nothing recorded)", j.fingerprint);
                for r in &j.read { println!("  read {r}"); }
            }
            // An adequate review is a check: it fails when the evidence does not prove the rule.
            if j.recorded.is_none() && j.verdict == "unmet" { ExitCode::FAILURE } else { ExitCode::SUCCESS }
        }
        Err(e) => {
            eprintln!("not judged: {e}");
            ExitCode::FAILURE
        }
    }
}

fn cmd_validate(args: &[String]) -> ExitCode {
    let (opts, on, pos) = options(args, &["--root", "--report", "--import", "--merge-with", "--targets", "--runner"], &["--json", "--why", "--list", "--all", "--offline", "--no-share"]);
    offline(&on);
    let why = on.iter().any(|o| o == "--why");
    let json = on.iter().any(|o| o == "--json");
    let list = on.iter().any(|o| o == "--list");
    let all = on.iter().any(|o| o == "--all");
    let merges: Vec<&str> = opts.iter().filter(|(k, _)| k == "--merge-with").map(|(_, rev)| rev.as_str()).collect();
    let io: Vec<_> = opts.iter().filter(|(k, _)| k == "--report" || k == "--import").collect();
    if merges.len() > 1 || merges.iter().any(|rev| rev.starts_with("--")) || args.last().is_some_and(|s| s == "--merge-with") || !(merges.is_empty() || io.is_empty()) {
        eprintln!("choose one --merge-with GIT_REV, without --report or --import");
        return ExitCode::from(2);
    }
    if io.len() > 1 || args.last().is_some_and(|s| matches!(s.as_str(), "--report" | "--import"))
        || io.iter().any(|(k, p)| p.starts_with("--") || (k == "--import" && all)) {
        eprintln!("choose --report NEW_FILE or --import TRUSTED_FILE without --all");
        return ExitCode::from(2);
    }
    if list && (all || !io.is_empty()) {
        eprintln!("--list runs nothing: drop --all, --report and --import");
        return ExitCode::from(2);
    }
    let of = |flag: &str| opts.iter().find(|(k, _)| k == flag).map(|(_, v)| v.as_str());
    let (targets, runner) = (of("--targets"), of("--runner"));
    if args.last().is_some_and(|s| matches!(s.as_str(), "--targets" | "--runner")) || (targets.is_some() && (!list || !merges.is_empty())) || (runner.is_some() && targets.is_none()) {
        eprintln!("--targets EXPRESSION goes with --list and without --merge-with, and --runner NAME with --targets");
        return ExitCode::from(2);
    }
    let import = io.first().filter(|(k, _)| k == "--import").map(|(_, p)| Path::new(p));
    let report = io.first().filter(|(k, _)| k == "--report").map(|(_, p)| Path::new(p));
    let (root, specs) = root_and_specs(&opts, &pos);
    if let Some(with) = merges.first() {
        return validate_merge(with, &root, &specs, list, all, json, why);
    }
    if let Some(select) = targets {
        return unpassed_targets(&root, &specs, runner, select, json);
    }
    if list && let Some(items) = probata::pending(&root, &specs) {
        return left(&[], &items, json, why, false);
    }
    let Some(ws) = load_checked(&specs, &root) else { return ExitCode::from(2) };
    if !list {
        if let Err(code) = verification(&ws, &root) {
            return code;
        }
        // What a teammate already passed is not pending here.
        match ledger::fetch(&root) {
            Ok(notes) => notes.iter().for_each(|n| eprintln!("ledger: {n}")),
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::from(2);
            }
        }
    }
    // Unless told otherwise, the checks a runner can do run first: what is left is what needs a
    // person, an agent or a test that does not exist yet.
    let how = match (import, all || report.is_some()) {
        (Some(path), _) => Validation::Import(path),
        (None, true) => Validation::Run { all, component: None, report },
        (None, false) if list || ws.model.runners.is_empty() => Validation::List,
        (None, false) => match ws.validate(&root, Validation::List) {
            Ok(v) if v.items.iter().any(|i| i.kind == "test") => Validation::Run { all: false, component: None, report: None },
            _ => Validation::List,
        },
    };
    let mut failed = false;
    let validated = match ws.validate(&root, how) {
        Ok(v) => v,
        Err(e) if !matches!(how, Validation::List) => {
            eprintln!("not run: {e}");
            failed = true;
            match ws.validate(&root, Validation::List) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("{e}");
                    return ExitCode::from(2);
                }
            }
        }
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let probata::Validated { runs: ran, items, retired } = validated;
    for r in &retired {
        eprintln!("removed {r}: adequate reviews are made on demand and no longer recorded");
    }
    failed |= ran.iter().any(|r| !r.passed);
    left(&ran, &items, json, why, failed)
}

/// `validate --list --targets`: the targets of a runner with no pass at their present fingerprint.
fn unpassed_targets(root: &Path, specs: &[PathBuf], runner: Option<&str>, select: &str, json: bool) -> ExitCode {
    let Some(ws) = load_checked(specs, root) else { return ExitCode::from(2) };
    let targets = match ws.unpassed_targets(root, runner, select) {
        Ok(targets) => targets,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    if json {
        let rows: Vec<_> = targets.iter().map(|t| serde_json::json!({ "target": t.id, "fingerprint": t.fingerprint })).collect();
        println!("{}", serde_json::to_string_pretty(&rows).unwrap());
    } else {
        targets.iter().for_each(|t| println!("{}", t.id));
    }
    if targets.is_empty() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

/// `validate --merge-with`: lists what the merge leaves pending and, unless `list`, runs what a runner can.
fn validate_merge(with: &str, root: &Path, specs: &[PathBuf], list: bool, all: bool, json: bool, why: bool) -> ExitCode {
    let refused = |e: String| {
        eprintln!("{e}");
        ExitCode::from(2)
    };
    // SAFETY: no other thread has started.
    probata::merge::OF_A_HOOK.iter().for_each(|name| unsafe { std::env::remove_var(name) });
    let merge = match Merge::of(root, with) {
        Ok(merge) => merge,
        Err(e) => return refused(e),
    };
    match merge.leaves_out_changes() {
        Ok(true) => eprintln!("note: the merge is of HEAD, without the changes not committed here"),
        Ok(false) => {}
        Err(e) => return refused(e),
    }
    if !list {
        match ledger::fetch(root) {
            Ok(notes) => notes.iter().for_each(|n| eprintln!("ledger: {n}")),
            Err(e) => return refused(e),
        }
    }
    let mut items = match merge.pending(specs) {
        Ok(items) => items,
        Err(e) => return refused(e),
    };
    let (mut ran, mut failed) = (vec![], false);
    if !list && (all || items.iter().any(|i| i.kind == "test")) {
        match merge.run(specs, all) {
            Ok(runs) => ran = runs,
            Err(e) => {
                eprintln!("not run: {e}");
                failed = true;
            }
        }
        items = match merge.pending(specs) {
            Ok(items) => items,
            Err(e) => return refused(e),
        };
    }
    failed |= ran.iter().any(|r| !r.passed);
    left(&ran, &items, json, why, failed)
}

/// Prints what ran and what is left, and the exit code that says whether anything is.
fn left(ran: &[verify::FileRun], items: &[verify::Item], json: bool, why: bool, failed: bool) -> ExitCode {
    if !json {
        for r in ran {
            println!("{} {}  {}", if r.passed { "✓" } else { "✗" }, r.file, r.detail);
        }
    }
    let pending = items.iter().any(|i| i.kind != "manual");
    if json {
        let ran: Vec<_> = ran.iter().map(|r| serde_json::json!({ "check": r.file, "passed": r.passed, "detail": r.detail })).collect();
        println!("{}", serde_json::json!({ "status": if pending { "pending" } else { "clean" }, "ran": ran, "items": items }));
    } else {
        for i in items { print_item(i, why); }
        if !pending {
            println!("clean: no automated checks or judgements pending");
        } else {
            let n = |k: &str| items.iter().filter(|i| i.kind == k).count();
            if n("composition") > 0 { println!("{} parent rules to review against their children", n("composition")); }
            let linked = match n("unrun") {
                0 => String::new(),
                k => format!("{k} linked without a runner, "),
            };
            println!("\npending: {} untested (its author writes the test), {linked}{} checks to run (probata validate), {} judgments to make (probata judge --method)",
                n("untested"), n("test"), n("judgment"));
        }
    }
    if pending || failed { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}

fn print_item(i: &verify::Item, why: bool) {
    print!("{:8} {:7} {}", i.kind, i.state, i.subject);
    if let Some(method) = &i.method { print!(" [{method}]"); }
    if let Some(on) = &i.on { print!(" on {on}"); }
    println!();
    for r in &i.read { println!("                 {r}"); }
    if why {
        for c in &i.changed { println!("                 why: {c}"); }
    }
}

fn cmd_status(args: &[String]) -> ExitCode {
    let (opts, on, pos) = options(args, &["--root"], &["--json", "--strict"]);
    let (root, specs) = root_and_specs(&opts, &pos);
    let Some(ws) = load_checked(&specs, &root) else { return ExitCode::from(2) };
    if let Err(code) = verification(&ws, &root) {
        return code;
    }
    let rows = match ws.status(&root) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    if on.iter().any(|o| o == "--json") {
        println!("{}", serde_json::to_string_pretty(&rows).unwrap());
    } else {
        verify::print_status(&rows);
    }
    for note in ledger::sharing(&root).unwrap_or_default() {
        eprintln!("ledger: {note}");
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
    match ws.graph(&root, base.as_ref()) {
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
    let (mut component, mut rule, mut changed): (Option<String>, Option<String>, Option<Option<String>>) = (None, None, None);
    let mut it = args.iter().peekable();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--root" => root = it.next().map(PathBuf::from).unwrap_or(root),
            "--specs" => specs.extend(it.next().map(PathBuf::from)),
            "--json" => json = true,
            "--component" => component = it.next().cloned(),
            "--rule" => rule = it.next().cloned(),
            "--changed" => changed = Some(it.next_if(|n| !n.starts_with("--")).cloned()),
            p if p.ends_with(".feature") && Path::new(p).is_file() => specs.push(PathBuf::from(p)),
            p => paths.push(p.to_string()),
        }
    }
    let scopes = [!paths.is_empty(), component.is_some(), rule.is_some(), changed.is_some()].iter().filter(|x| **x).count();
    if scopes != 1 {
        eprintln!("usage: probata context [specs…] [--root dir] (<path>… | --component <id> | --rule <component/rule> | --changed [<base-rev>]) [--json]");
        return ExitCode::from(2);
    }
    if specs.is_empty() {
        specs.push(default_specs(&root));
    }
    timing::mark("start");
    let Some(ws) = load_checked(&specs, &root) else { return ExitCode::FAILURE };
    let cx = match verify::context(&ws.model, &root) {
        Ok(cx) => cx,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    cx.memoize_hashes();
    let scope = if let Some(id) = component {
        context::Scope::Component(id)
    } else if let Some(reference) = rule {
        context::Scope::Rule(reference)
    } else if let Some(base) = changed {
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
    match context::context(&ws.model, &root, &ws.files, &cx, &scope) {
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

fn cmd_rename(args: &[String]) -> ExitCode {
    let (opts, on, pos) = options(args, &["--root", "--title", "--to"], &["--offline", "--no-share"]);
    offline(&on);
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
    let moved = matches!(target, rename::Target::Reference(_));
    let Some(ws) = load_tolerating(&specs, &root, if moved { &["P093"] } else { &[] }) else { return ExitCode::FAILURE };
    let result = ws.rename(&root, from, target);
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

fn cmd_migrate(args: &[String]) -> ExitCode {
    let (opts, on, pos) = options(args, &["--root"], &["--dry-run", "--offline", "--no-share"]);
    offline(&on);
    let (root, specs) = root_and_specs(&opts, &pos);
    let dry_run = on.iter().any(|o| o == "--dry-run");
    let done = match probata::migrate::migrate(&root, &specs, dry_run) {
        Ok(done) => done,
        Err(reasons) => {
            for reason in &reasons {
                eprintln!("{reason}");
            }
            eprintln!("probata migrate: stopped by {} problem{}", reasons.len(), if reasons.len() == 1 { "" } else { "s" });
            return ExitCode::FAILURE;
        }
    };
    if done.files.is_empty() {
        println!("nothing to migrate: the project is in the form of this version");
        return ExitCode::SUCCESS;
    }
    for change in &done.files {
        println!("{}", change.file);
        if dry_run {
            change.lines().iter().for_each(|line| println!("  {line}"));
        }
    }
    let files = format!("{} file{}", done.files.len(), if done.files.len() == 1 { "" } else { "s" });
    match done.kept {
        Some(kept) => println!("rewrote {files}; {kept} of the {} results that held are recorded again", done.passed),
        None => println!("would rewrite {files}; {} results hold now", done.passed),
    }
    ExitCode::SUCCESS
}

fn cmd_extensions(args: &[String]) -> ExitCode {
    let (opts, on, pos) = options(args, &["--root"], &["--json"]);
    let (root, specs) = root_and_specs(&opts, &pos);
    let ws = load(&specs, &root);
    let list = probata::methods::package::installed(&ws.model, &root);
    if on.iter().any(|o| o == "--json") {
        println!("{}", serde_json::to_string_pretty(&serde_json::json!({ "extensions": list })).unwrap());
    } else if list.is_empty() {
        println!("no extensions installed under {}", root.join("extensions").display());
    }
    if !on.iter().any(|o| o == "--json") {
        for e in &list {
            println!("{} {}  {}", e.name, e.version, e.description);
            for c in &e.capabilities {
                let used = format!("runs the tests of {} rule{}", c.rules, if c.rules == 1 { "" } else { "s" });
                println!("  {}  {used}  {}", c.uses, c.description);
            }
            if let Some(p) = &e.problem {
                println!("  problem: {p}");
            }
        }
    }
    if list.iter().any(|e| e.problem.is_some()) { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}

const INIT_SETTINGS: &str = "# Settings of the project, all optional: global = [\"<file>\"], [runner.<extension>], [judge.<kind>].\n";
const INIT_FEATURE: &str = "\
Feature: Example

  Scenario: First rule
    When someone writes what must hold
    Then a reader can tell from the rule alone what happens, because every rule is a promise worth checking
";

fn cmd_init(args: &[String]) -> ExitCode {
    let dir = match args {
        [] => PathBuf::from("."),
        [dir] if !dir.starts_with("--") => PathBuf::from(dir),
        _ => {
            eprintln!("usage: probata init [dir]");
            return ExitCode::from(2);
        }
    };
    let specs = dir.join("specs");
    let settings = specs.join("probata.toml");
    if settings.exists() {
        eprintln!("not initialised: {} already exists", settings.display());
        return ExitCode::FAILURE;
    }
    let example = specs.join("example.feature");
    let written = std::fs::create_dir_all(&specs)
        .and_then(|()| std::fs::write(&settings, INIT_SETTINGS))
        .and_then(|()| if example.exists() { Ok(()) } else { std::fs::write(&example, INIT_FEATURE) });
    if let Err(e) = written {
        eprintln!("not initialised: {e}");
        return ExitCode::FAILURE;
    }
    println!("wrote {} and {}", settings.display(), example.display());
    println!("next: probata check {}", dir.display());
    println!("      cite the rule from a test with `// {}: example/first-rule`, then probata validate --list", "spec");
    ExitCode::SUCCESS
}

fn cmd_install(args: &[String]) -> ExitCode {
    let (opts, on, pos) = options(args, &["--root"], &["--replace"]);
    let [from] = pos.as_slice() else {
        eprintln!("usage: probata install <extension folder> [--root dir] [--replace]");
        return ExitCode::from(2);
    };
    let root = PathBuf::from(opts.iter().find(|(f, _)| f == "--root").map(|(_, v)| v.clone()).unwrap_or_else(|| ".".into()));
    match probata::methods::package::install(&root, Path::new(from), on.iter().any(|o| o == "--replace")) {
        Ok(msg) => {
            println!("{msg}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("not installed: {e}");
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
    if let Some((command, rest)) = args.split_first() {
        if asks_for_help(command) || command == "help" {
            let named = rest.first().filter(|name| command == "help" && !asks_for_help(name));
            let Some(usage) = named.map_or_else(|| Some(USAGE.to_string()), |name| usage_of(name)) else {
                eprint!("{USAGE}");
                return ExitCode::from(2);
            };
            print!("{usage}");
            return ExitCode::SUCCESS;
        }
        let command = if command == "--version" { "version" } else { command };
        if rest.iter().any(asks_for_help) && let Some(usage) = usage_of(command) {
            print!("{usage}");
            return ExitCode::SUCCESS;
        }
    }
    match args.first().map(String::as_str) {
        Some("--version" | "version") => {
            println!("probata {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some("check") => cmd_check(&args[1..]),
        Some("view") => cmd_view(&args[1..]),
        Some("coverage") => cmd_coverage(&args[1..]),
        Some("graph") => cmd_graph(&args[1..]),
        Some("context") => cmd_context(&args[1..]),
        Some("judge") => cmd_judge(&args[1..]),
        Some("rename") => cmd_rename(&args[1..]),
        Some("validate") => cmd_validate(&args[1..]),
        Some("status") => cmd_status(&args[1..]),
        Some("verify") => {
            eprintln!("probata verify is now probata validate: it runs the pending checks and lists what is left");
            ExitCode::from(2)
        }
        Some("migrate") => cmd_migrate(&args[1..]),
        Some("extensions") => cmd_extensions(&args[1..]),
        Some("install") => cmd_install(&args[1..]),
        Some("init") => cmd_init(&args[1..]),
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
