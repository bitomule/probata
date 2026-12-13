//! `probata context`: what an agent, an editor or any integrator needs before working on some code.
//! For the components in scope (the ones that own the given files, the rules of others that watch
//! or cite them, a named component, or what a branch changed): their rules with how each is proven
//! and its state, the decisions they rest on, the contracts of the components they depend on, and
//! what a change to the given files reopens. One model load; states come from the same code as
//! `probata status`; what reopens is computed from the files each fingerprint hashes, with nothing
//! changed on disk. The JSON (`probata.context/0`) is the protocol: docs/context.md.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

use crate::coverage::path_matches;
use crate::graph;
use crate::ledger::{self, JudgedEntry, SuiteEntry};
use crate::model::{Component, Model, Rule};
use crate::verify::{self, Context, State};

pub const SCHEMA: &str = "probata.context/0";

/// What the context is asked about.
#[derive(Debug, Clone, PartialEq)]
pub enum Scope {
    /// Files or folders, relative to the root.
    Paths(Vec<String>),
    Component(String),
    /// What changed in the working tree and since the merge-base with `base` (see `changed_files`).
    Changed { base: String, files: Vec<String> },
}

fn owns(c: &Component, f: &str) -> bool {
    c.owns.iter().any(|p| path_matches(&p.path, f)) && !c.owns_not.iter().any(|p| path_matches(&p.path, f))
}

fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git").arg("-C").arg(root).args(args).output().map_err(|e| format!("cannot run git: {e}"))?;
    if !out.status.success() {
        return Err(format!("`git {}` failed: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The files changed in the working tree and since the merge-base of HEAD with `base` (default:
/// the upstream, else `main`), relative to `root`: one `git diff`, two when there is no upstream.
pub fn changed_files(root: &Path, base: Option<&str>) -> Result<(String, Vec<String>), String> {
    let diff = |rev: &str| git(root, &["diff", "--name-only", "-z", "--relative", "--merge-base", rev, "--"]);
    let (rev, out) = match base {
        Some(b) => (b.to_string(), diff(b)?),
        None => match diff("@{upstream}") {
            Ok(o) => ("@{upstream}".to_string(), o),
            Err(_) => ("main".to_string(), diff("main").map_err(|e| format!("no upstream and no `main` to compare with: {e}"))?),
        },
    };
    let mut files: Vec<String> = out.split('\0').filter(|s| !s.is_empty()).map(str::to_string).collect();
    files.sort();
    files.dedup();
    Ok((rev, files))
}

/// Every file under `root`, for a root outside git: skips hidden folders, `target` and links.
fn walk_files(root: &Path) -> Vec<String> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<String>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let path = e.path();
            if e.file_type().is_ok_and(|t| t.is_symlink()) {
                continue;
            }
            if path.is_dir() {
                if !(name.starts_with('.') || name == "target" || name == "node_modules") {
                    walk(base, &path, out);
                }
            } else if let Ok(rel) = path.strip_prefix(base) {
                out.push(rel.to_string_lossy().to_string());
            }
        }
    }
    let mut out = vec![];
    walk(root, root, &mut out);
    out.sort();
    out
}

/// A path as typed → relative to the root: as is when it exists under the root, else from the
/// working directory, else as given (a deleted file is still a path).
pub fn relative_to_root(root: &Path, p: &str) -> String {
    let clean = |s: &str| s.trim_start_matches("./").trim_end_matches('/').to_string();
    if root.join(p).exists() {
        let s = clean(p);
        return if root.join(p).is_dir() && !s.is_empty() { format!("{s}/") } else { s };
    }
    if let (Ok(abs), Ok(r)) = (Path::new(p).canonicalize(), root.canonicalize()) {
        if let Ok(rel) = abs.strip_prefix(&r) {
            let s = rel.to_string_lossy().to_string();
            return if abs.is_dir() && !s.is_empty() { format!("{s}/") } else { s };
        }
    }
    clean(p)
}

/// The files a path names: itself, or the known files under a folder (`dir/`).
fn expand(path: &str, known: &[String]) -> Vec<String> {
    match path.strip_suffix('/') {
        Some(dir) if !dir.is_empty() => {
            let under: Vec<String> = known.iter().filter(|f| f.starts_with(path)).cloned().collect();
            if under.is_empty() { vec![path.to_string()] } else { under }
        }
        Some(_) => known.to_vec(),
        None => vec![path.to_string()],
    }
}

/// How a given file relates to the specs.
#[derive(Default)]
struct FileLinks {
    owner: Option<String>,
    watched_by: Vec<String>,
    cites: Vec<String>,
    spec_of: Vec<String>,
    evidence_for: Vec<String>,
}

impl FileLinks {
    fn covered(&self) -> bool {
        self.owner.is_some() || !self.watched_by.is_empty() || !self.cites.is_empty() || !self.spec_of.is_empty() || !self.evidence_for.is_empty()
    }
}

/// One thing a change to the given files reopens.
struct Reopen {
    component: String,
    kind: &'static str,
    subject: String,
    rules: Vec<String>,
    state: &'static str,
    because: Vec<String>,
    findings: Option<Value>,
}

fn state_word(s: State) -> &'static str {
    match s {
        State::Manual => "manual",
        State::Passed => "passed",
        State::Failed => "failed",
        State::Stale => "stale",
        State::NotVerified => "not-verified",
    }
}

fn pass_state(entry: &SuiteEntry, fp: &str) -> &'static str {
    if entry.passes.iter().any(|p| p == fp) {
        "passed"
    } else if entry.passes.is_empty() {
        "not-verified"
    } else {
        "stale"
    }
}

fn judgement_word(entry: &JudgedEntry, fp: &str) -> &'static str {
    match entry.entries.iter().find(|e| e.fingerprint == fp) {
        Some(e) if e.verdict == "met" => "passed",
        Some(_) => "failed",
        None if entry.entries.is_empty() => "not-verified",
        None => "stale",
    }
}

/// What a change to `given` reopens: every test pass, typed run, check, adequate and judged
/// judgement whose fingerprint hashes one of them. Only the components in `scope` are asked
/// about (`None`: every one, the reference computation): the ones that own, watch, cite or
/// judge a given file. No other component's fingerprint hashes one (a test pass hashes the test,
/// its component's code and the files its rules watch; an adequate judgement, the tests that
/// cite the rule; a judged one, its evidence). Typed rules are asked about only in `typed_in`:
/// their `check` answer may call an extension.
fn reopens(cx: &Context, given: &BTreeSet<String>, typed_in: &BTreeSet<String>, scope: Option<&BTreeSet<String>>) -> Result<Vec<Reopen>, String> {
    let hit = |seen: &BTreeSet<String>| -> Vec<String> { seen.intersection(given).cloned().collect() };
    let asked = |c: &Component| scope.is_none_or(|s| s.contains(&c.id));
    let mut out = vec![];
    for f in &cx.run_files {
        for c in cx.components_of(f).into_iter().filter(|c| asked(c)) {
            let (fp, seen) = cx.files_hashed_by(|| cx.test_fingerprint(c, f));
            let because = hit(&seen);
            if because.is_empty() {
                continue;
            }
            let entry: SuiteEntry = ledger::read(&ledger::test_path(&cx.root, &c.id, f))?;
            let prefix = format!("{}/", c.id);
            let rules = cx.cites.get(f).into_iter().flatten().filter(|u| u.starts_with(&prefix)).cloned().collect();
            out.push(Reopen { component: c.id.clone(), kind: "test", subject: f.clone(), rules, state: pass_state(&entry, &fp), because, findings: None });
        }
    }
    let affected = crate::methods::affected_runners(cx.model, given)?;
    for (c, reference) in verify::units(cx.model) {
        if let Some(rule) = verify::find_rule(cx.model, &reference).filter(|r| r.methods().is_some()) {
            let Some(links) = cx.method_links.get(&reference) else { continue };
            if !asked(c) && !links.keys().any(|method| affected.contains(method)) {
                continue;
            }
            let evaluation = crate::methods::evaluate(cx, c, rule)?;
            let mut review_files = BTreeSet::new();
            for (method, id, files, inputs) in evaluation.runs() {
                review_files.extend(files.iter().cloned());
                review_files.insert(cx.model.runners[method].path.clone());
                let because = hit(inputs);
                if !because.is_empty() {
                    let state = match evaluation.method_state(method) {
                        "valid" => "passed",
                        "unmet" => "failed",
                        "stale" => "stale",
                        _ => "not-verified",
                    };
                    out.push(Reopen { component: c.id.clone(), kind: "run", subject: id.into(), rules: vec![reference.clone()], state, because, findings: None });
                }
            }
            let because = hit(&review_files);
            if !because.is_empty() && evaluation.review.is_some() {
                // An outstanding manual reminder can coexist with a passing joint review.
                let state = match evaluation.status.state {
                    State::Manual => "passed",
                    other => state_word(other),
                };
                out.push(Reopen { component: c.id.clone(), kind: "adequate", subject: reference.clone(), rules: vec![reference], state, because, findings: None });
            }
            continue;
        }
        if !asked(c) {
            continue;
        }
        let unit_id = &reference[c.id.len() + 1..];
        if let Some((r, schema, _)) = cx.typed_ext(&reference) {
            if !typed_in.contains(&c.id) {
                continue;
            }
            let evidence = cx.typed_evidence(&reference, schema);
            if evidence.is_empty() {
                continue;
            }
            let Ok(chk) = cx.typed_check(&reference) else { continue };
            let (fp, seen) = cx.files_hashed_by(|| cx.typed_fingerprint(c, &reference, &chk.inputs));
            let because = hit(&seen);
            if !because.is_empty() {
                let entry: SuiteEntry = ledger::read(&ledger::typed_path(&cx.root, &c.id, &r.id))?;
                out.push(Reopen { component: c.id.clone(), kind: "run", subject: reference.clone(), rules: vec![reference.clone()], state: pass_state(&entry, &fp), because, findings: None });
            }
            let read: BTreeSet<String> = chk.inputs.iter().chain(&evidence).cloned().collect();
            let because = hit(&read);
            if !because.is_empty() {
                let uncovered = chk.findings.iter().any(|f| !f.covered);
                let findings = chk.findings.iter().map(|f| json!({ "property": f.property, "covered": f.covered, "detail": f.detail })).collect::<Vec<_>>();
                out.push(Reopen {
                    component: c.id.clone(),
                    kind: "check",
                    subject: reference.clone(),
                    rules: vec![reference.clone()],
                    state: if uncovered { "not-verified" } else { "passed" },
                    because,
                    findings: Some(json!(findings)),
                });
            }
            let entry: JudgedEntry = ledger::read(&ledger::adequate_path(&cx.root, &c.id, unit_id))?;
            if !entry.entries.is_empty() {
                let (fp, seen) = cx.files_hashed_by(|| cx.typed_adequate_fingerprint(&reference, &chk.inputs));
                let because = hit(&seen);
                if !because.is_empty() {
                    out.push(Reopen { component: c.id.clone(), kind: "adequate", subject: reference.clone(), rules: vec![reference.clone()], state: judgement_word(&entry, &fp), because, findings: None });
                }
            }
            continue;
        }
        if !cx.tests_citing(&reference).is_empty() {
            let (fp, seen) = cx.files_hashed_by(|| cx.adequate_fingerprint(&reference));
            let because = hit(&seen);
            if !because.is_empty() {
                let entry: JudgedEntry = ledger::read(&ledger::adequate_path(&cx.root, &c.id, unit_id))?;
                out.push(Reopen { component: c.id.clone(), kind: "adequate", subject: reference.clone(), rules: vec![reference.clone()], state: judgement_word(&entry, &fp), because, findings: None });
            }
        }
        if let Some(r) = verify::find_rule(cx.model, &reference).filter(|r| r.judged.is_some()) {
            let ((fp, _), seen) = cx.files_hashed_by(|| cx.judged_fingerprint(&reference, r));
            let because = hit(&seen);
            if !because.is_empty() {
                let entry: JudgedEntry = ledger::read(&ledger::judged_path(&cx.root, &c.id, &r.id))?;
                out.push(Reopen { component: c.id.clone(), kind: "judged", subject: reference.clone(), rules: vec![reference.clone()], state: judgement_word(&entry, &fp), because, findings: None });
            }
        }
    }
    let order = |k: &str| ["test", "run", "check", "adequate", "judged"].iter().position(|x| *x == k).unwrap_or(9);
    out.sort_by(|a, b| (&a.component, order(a.kind), &a.subject).cmp(&(&b.component, order(b.kind), &b.subject)));
    Ok(out)
}

/// A rule's key properties: a typed rule's own; for the older forms, its trigger, `does`, `says`,
/// `decides`, case titles, `otherwise` and judgement. Examples are listed apart.
fn properties(comp: &Component, r: &Rule) -> Value {
    if r.title.is_some() {
        let mut p = crate::typed::props_json(&r.props);
        if let Some(m) = p.as_object_mut() {
            m.remove("examples");
        }
        return p;
    }
    let g = graph::rule_json(comp, r);
    let mut out = serde_json::Map::new();
    if let Some(t) = &r.trigger {
        out.insert(t.kind.clone(), json!(t.text));
    }
    for k in ["does", "says", "decides", "otherwise", "judged"] {
        let v = &g[k];
        if !(v.is_null() || v.as_array().is_some_and(|a| a.is_empty())) {
            out.insert(k.into(), v.clone());
        }
    }
    let cases: Vec<Value> = g["parts"].as_array().into_iter().flatten().filter(|p| p["kind"] == "case").map(|p| json!({ "ref": p["ref"], "title": p["title"] })).collect();
    if !cases.is_empty() {
        out.insert("cases".into(), json!(cases));
    }
    Value::Object(out)
}

fn examples(r: &Rule) -> Vec<String> {
    if let Some(p) = r.props.iter().find(|p| p.name == "examples") {
        return match p.value.to_json() {
            Value::Array(a) => a.iter().map(|v| v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string())).collect(),
            v => vec![v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string())],
        };
    }
    r.examples.iter().map(|e| e.on.clone().unwrap_or_else(|| e.id.clone())).collect()
}

/// How a rule is proven: its type (`unit`, `e2e`, an extension's), `judged by …` or `test`.
fn proof_type(r: &Rule) -> String {
    if let Some(methods) = r.methods() {
        return methods.collect::<Vec<_>>().join(" + ");
    }
    match (&r.ty, &r.judged) {
        (Some(t), _) => t.clone(),
        (None, Some(j)) => format!("judged by {}", j.by),
        (None, None) => "test".into(),
    }
}

/// The context of `scope`, as `probata.context/0` JSON. `cx` is `None` outside a git repository:
/// then states, evidence and what reopens are `null`. Only the fingerprints of the
/// components in scope are computed, so only the files they hash are read.
pub fn context(model: &Model, root: &Path, spec_files: &[PathBuf], cx: Option<&Context>, scope: &Scope) -> Result<Value, String> {
    build(model, root, spec_files, cx, scope, true)
}

/// `scoped`: what reopens is asked only of the components in scope; otherwise of every one.
fn build(model: &Model, root: &Path, spec_files: &[PathBuf], cx: Option<&Context>, scope: &Scope, scoped: bool) -> Result<Value, String> {
    let known: Vec<String> = match cx {
        Some(cx) => cx.files.clone(),
        None => walk_files(root),
    };
    // The files asked about, and how each relates to the specs.
    let given: Vec<String> = match scope {
        Scope::Changed { files, .. } => files.clone(),
        Scope::Paths(ps) => {
            let mut v: Vec<String> = ps.iter().flat_map(|p| expand(p, &known)).collect();
            v.sort();
            v.dedup();
            v
        }
        _ => vec![],
    };
    if let Scope::Component(id) = scope {
        if !model.components.contains_key(id) {
            return Err(format!("no component `{id}` in these specs"));
        }
    }
    // The evidence of each judged rule, found once.
    let judged_evidence: Vec<(String, BTreeSet<String>)> = match cx {
        Some(cx) => verify::units(model)
            .into_iter()
            .filter_map(|(_, reference)| {
                let r = verify::find_rule(model, &reference).filter(|r| r.judged.is_some())?;
                let ev = cx.evidence_of(&reference, r).into_iter().cloned().collect();
                Some((reference, ev))
            })
            .collect(),
        None => vec![],
    };
    let canon = |p: &Path| p.canonicalize().ok();
    let spec_canon: Vec<(Option<PathBuf>, &PathBuf)> = spec_files.iter().map(|p| (canon(p), p)).collect();
    let mut links: BTreeMap<String, FileLinks> = BTreeMap::new();
    for f in &given {
        let mut l = FileLinks { owner: model.components.values().find(|c| owns(c, f)).map(|c| c.id.clone()), ..Default::default() };
        for c in model.components.values() {
            for r in c.rules.iter().filter(|r| r.watches.iter().any(|w| path_matches(&w.path, f))
                    || crate::methods::scope(c,r).iter().any(|p|path_matches(p,f))
                    || cx.is_some_and(|cx|cx.implementations.get(&format!("{}/{}",c.id,r.id)).is_some_and(|set|set.contains(f)))) {
                l.watched_by.push(format!("{}/{}", c.id, r.id));
            }
        }
        if let Some(cx) = cx {
            l.cites = cx.marks.get(f).map(|m| m.iter().cloned().collect()).unwrap_or_default();
            l.evidence_for = judged_evidence.iter().filter(|(_, ev)| ev.contains(f)).map(|(r, _)| r.clone()).collect();
        }
        if let Some(fc) = canon(&root.join(f)) {
            let spec = spec_canon.iter().find(|(c, _)| c.as_ref() == Some(&fc)).map(|(_, p)| p.display().to_string());
            if let Some(spec) = spec {
                l.spec_of = model.components.values().filter(|c| c.files.contains(&spec)).map(|c| c.id.clone()).collect();
            }
        }
        links.insert(f.clone(), l);
    }
    crate::timing::mark("links of the given files");
    // The components in scope, each with why; `whole` ones list every rule, the others only the
    // rules the files touch.
    let mut why: BTreeMap<String, BTreeSet<&'static str>> = BTreeMap::new();
    let mut touched: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let comp_of = |r: &str| r.split('/').next().unwrap_or("").to_string();
    if let Scope::Component(id) = scope {
        why.entry(id.clone()).or_default().insert("component");
    }
    for l in links.values() {
        if let Some(o) = &l.owner {
            why.entry(o.clone()).or_default().insert("owns");
        }
        for c in &l.spec_of {
            why.entry(c.clone()).or_default().insert("spec");
        }
        for (list, tag) in [(&l.watched_by, "watches"), (&l.cites, "cites"), (&l.evidence_for, "evidence")] {
            for r in list {
                why.entry(comp_of(r)).or_default().insert(tag);
                // A mark may name a part (`rule/case`): the rule is what is listed.
                let unit: Vec<&str> = r.splitn(3, '/').collect();
                touched.entry(comp_of(r)).or_default().insert(unit[..unit.len().min(2)].join("/"));
            }
        }
    }
    why.retain(|c, _| model.components.contains_key(c));
    let given_set: BTreeSet<String> = given.iter().cloned().collect();
    // Every answer below is about these components.
    let in_scope: BTreeSet<String> = why.keys().cloned().collect();
    let reopened = match (cx, scope) {
        (Some(cx), Scope::Paths(_) | Scope::Changed { .. }) => Some(reopens(cx, &given_set, &in_scope, scoped.then_some(&in_scope))?),
        _ => None,
    };
    crate::timing::mark("reopens");
    if let Some(rs) = &reopened {
        for r in rs {
            if model.components.contains_key(&r.component) {
                why.entry(r.component.clone()).or_default().insert("reopens");
                touched.entry(r.component.clone()).or_default().extend(r.rules.iter().filter(|u| u.matches('/').count() == 1).cloned());
            }
        }
    }
    let whole = |c: &str| why.get(c).is_some_and(|w| w.iter().any(|t| matches!(*t, "owns" | "spec" | "component")));
    let listed = |c: &Component, r: &Rule| whole(&c.id) || touched.get(&c.id).is_some_and(|t| t.contains(&format!("{}/{}", c.id, r.id)));
    // States only for the rules listed: a typed rule out of scope asks its extension nothing.
    let states: BTreeMap<String, verify::RuleStatus> = match cx {
        Some(cx) => verify::status_where(cx, |reference| {
            let c = comp_of(reference);
            match (model.components.get(&c), verify::find_rule(model, reference)) {
                (Some(comp), Some(r)) => why.contains_key(&c) && listed(comp, r),
                _ => false,
            }
        })?
        .into_iter()
        .map(|s| (s.reference.clone(), s))
        .collect(),
        None => BTreeMap::new(),
    };
    crate::timing::mark("states");
    let mut components = vec![];
    for (id, tags) in &why {
        let c = &model.components[id];
        let mut rules = vec![];
        let mut rests: Vec<String> = vec![];
        for r in c.rules.iter().filter(|r| listed(c, r)) {
            let reference = format!("{}/{}", c.id, r.id);
            let evidence: Option<Vec<String>> = cx.map(|cx| {
                let mut ev: BTreeSet<String> = cx.cites.iter().filter(|(_, us)| us.contains(&reference)).map(|(f, _)| f.clone()).collect();
                if let Some((_, schema, _)) = cx.typed_ext(&reference) {
                    ev.extend(cx.typed_evidence(&reference, schema));
                }
                if r.judged.is_some() {
                    ev.extend(cx.evidence_of(&reference, r).into_iter().cloned());
                }
                ev.into_iter().collect()
            });
            let st = states.get(&reference);
            for l in &r.rests_on {
                if !rests.contains(&l.path) {
                    rests.push(l.path.clone());
                }
            }
            rules.push(json!({
                "ref": reference,
                "id": r.id,
                "title": graph::title(r),
                "type": proof_type(r),
                "properties": properties(c, r),
                "examples": examples(r),
                "watches": r.watches.iter().map(|l| &l.path).collect::<Vec<_>>(),
                "rests_on": r.rests_on.iter().map(|l| &l.path).collect::<Vec<_>>(),
                "proof": { "evidence": evidence, "by": st.map(|s| json!(s.by)).unwrap_or(Value::Null) },
                "state": st.map(|s| json!(state_word(s.state))).unwrap_or(Value::Null),
                "why": st.map(|s| json!(s.why)).unwrap_or(Value::Null),
                "source": graph::source(&r.loc),
            }));
        }
        let decisions: Vec<Value> = rests
            .iter()
            .map(|d| match crate::types::find_decision(model, d) {
                Some(x) => json!({ "ref": d, "status": x.status, "says": x.says }),
                None => json!({ "ref": d, "status": null, "says": null }),
            })
            .collect();
        let depends_on: Vec<Value> = c
            .depends
            .iter()
            .map(|d| {
                let rules: Vec<Value> = model
                    .components
                    .get(&d.component)
                    .map(|dc| dc.rules.iter().map(|r| json!({ "ref": format!("{}/{}", dc.id, r.id), "title": graph::title(r) })).collect())
                    .unwrap_or_default();
                json!({ "component": d.component, "rules": rules })
            })
            .collect();
        let reopens_here = reopened.as_ref().map(|rs| {
            rs.iter()
                .filter(|r| &r.component == id)
                .map(|r| {
                    let mut v = json!({ "kind": r.kind, "subject": r.subject, "rules": r.rules, "state": r.state, "because": r.because });
                    if let Some(f) = &r.findings {
                        v["findings"] = f.clone();
                    }
                    v
                })
                .collect::<Vec<_>>()
        });
        let order = ["component", "owns", "spec", "watches", "cites", "evidence", "reopens"];
        let mut in_scope_by: Vec<&str> = tags.iter().copied().collect();
        in_scope_by.sort_by_key(|t| order.iter().position(|o| o == t));
        components.push(json!({
            "id": c.id,
            "in_scope_by": in_scope_by,
            "complete": whole(id),
            "owns": c.owns.iter().map(|o| &o.path).collect::<Vec<_>>(),
            "owns_not": c.owns_not.iter().map(|o| &o.path).collect::<Vec<_>>(),
            "source": c.loc.as_ref().map(graph::source),
            "rules": rules,
            "decisions": decisions,
            "depends_on": depends_on,
            "reopens": reopens_here,
        }));
    }
    let files: Vec<Value> = links
        .iter()
        .map(|(f, l)| {
            json!({
                "file": f, "owner": l.owner, "watched_by": l.watched_by, "cites": l.cites,
                "spec_of": l.spec_of, "evidence_for": l.evidence_for, "covered": l.covered(),
            })
        })
        .collect();
    let uncovered: Vec<&String> = links.iter().filter(|(_, l)| !l.covered()).map(|(f, _)| f).collect();
    let (by, component, base) = match scope {
        Scope::Paths(_) => ("paths", None, None),
        Scope::Component(id) => ("component", Some(id.clone()), None),
        Scope::Changed { base, .. } => ("changed", None, Some(base.clone())),
    };
    Ok(json!({
        "schema": SCHEMA,
        "root": root.display().to_string(),
        "git": cx.is_some(),
        "scope": { "by": by, "component": component, "base": base, "files": given },
        "files": files,
        "uncovered": uncovered,
        "components": components,
    }))
}

/// The context as text: titles first, one line per rule with type · evidence · state, then its
/// key properties, the contracts it depends on, the decisions, and what a change reopens.
pub fn text(v: &Value) -> String {
    let mut out = String::new();
    let s = |x: &Value| x.as_str().unwrap_or("").to_string();
    let list = |x: &Value| x.as_array().map(|a| a.iter().map(|y| y.as_str().map(str::to_string).unwrap_or_else(|| y.to_string())).collect::<Vec<_>>()).unwrap_or_default();
    let short = |f: &str| f.rsplit('/').next().unwrap_or(f).to_string();
    let value = |x: &Value| match x {
        Value::String(t) => t.clone(),
        Value::Array(a) => a
            .iter()
            .map(|y| match (y.as_str(), y.get("title").and_then(Value::as_str)) {
                (Some(t), _) => format!("\"{t}\""),
                (None, Some(t)) => t.to_string(),
                _ => y.to_string(),
            })
            .collect::<Vec<_>>()
            .join("; "),
        other => other.to_string(),
    };
    let word = |x: &Value| s(x).replace('-', " ");
    // Where an item stands before the change.
    let today = |x: &Value| match s(x).as_str() {
        "passed" => "passes today".to_string(),
        "failed" => "fails today".to_string(),
        "stale" => "stale already".to_string(),
        other => format!("{} today", other.replace('-', " ")),
    };
    for c in v["components"].as_array().into_iter().flatten() {
        let titles: BTreeMap<String, String> = c["rules"].as_array().into_iter().flatten().map(|r| (s(&r["ref"]), s(&r["title"]))).collect();
        let name = |r: &str| titles.get(r).map(|t| format!("\"{t}\"")).unwrap_or_else(|| r.to_string());
        let owns = list(&c["owns"]);
        let not = list(&c["owns_not"]);
        let mut head = s(&c["id"]);
        if !owns.is_empty() {
            head.push_str(&format!(" — owns {}", owns.join(", ")));
        }
        if !not.is_empty() {
            head.push_str(&format!(" (not {})", not.join(", ")));
        }
        if c["complete"] == json!(false) {
            head.push_str(&format!("  [only the rules the files touch: {}]", list(&c["in_scope_by"]).join(", ")));
        }
        out.push_str(&head);
        out.push('\n');
        for r in c["rules"].as_array().into_iter().flatten() {
            let ev = match r["proof"]["evidence"].as_array() {
                None => "evidence unknown (no git)".to_string(),
                Some(a) if a.is_empty() => "no evidence".to_string(),
                Some(a) => a.iter().map(|f| short(&s(f))).collect::<Vec<_>>().join(", "),
            };
            let st = match (&r["state"], &r["why"]) {
                (Value::Null, _) => "state unknown".to_string(),
                (st, Value::String(w)) => format!("{} — {w}", word(st)),
                (st, _) => word(st),
            };
            out.push_str(&format!("  {}\n    {} · {} · {}\n", s(&r["title"]), s(&r["type"]), ev, st));
            for (k, x) in r["properties"].as_object().into_iter().flatten() {
                out.push_str(&format!("    {k}: {}\n", value(x)));
            }
            for e in list(&r["examples"]) {
                out.push_str(&format!("    e.g. {e}\n"));
            }
        }
        for d in c["depends_on"].as_array().into_iter().flatten() {
            let titles: Vec<String> = d["rules"].as_array().into_iter().flatten().map(|r| s(&r["title"])).collect();
            // A component with no rules (one that only declares extensions) is no contract.
            if !titles.is_empty() {
                out.push_str(&format!("  depends on {}: {}\n", s(&d["component"]), titles.join("; ")));
            }
        }
        for d in c["decisions"].as_array().into_iter().flatten() {
            out.push_str(&format!("  rests on {} ({}): {}\n", s(&d["ref"]), value(&d["status"]), value(&d["says"])));
        }
        if let Some(rs) = c["reopens"].as_array() {
            let mut by_cause: BTreeMap<String, Vec<&Value>> = BTreeMap::new();
            for r in rs {
                by_cause.entry(list(&r["because"]).join(", ")).or_default().push(r);
            }
            if rs.is_empty() {
                out.push_str("  if you change these files: nothing it has proven reopens\n");
            }
            for (cause, items) in by_cause {
                out.push_str(&format!("  if you change {cause}:\n"));
                for r in items {
                    let what = match s(&r["kind"]).as_str() {
                        "test" => format!("test {} would run again for {}", s(&r["subject"]), list(&r["rules"]).iter().map(|u| name(u)).collect::<Vec<_>>().join(", ")),
                        "run" => format!("{} would run again", name(&s(&r["subject"]))),
                        "check" => format!("{} would be checked again", name(&s(&r["subject"]))),
                        "adequate" => format!("{} would be judged adequate again", name(&s(&r["subject"]))),
                        _ => format!("{} would be judged again", name(&s(&r["subject"]))),
                    };
                    out.push_str(&format!("    {what} ({})\n", today(&r["state"])));
                }
            }
        }
        out.push('\n');
    }
    for f in v["uncovered"].as_array().into_iter().flatten() {
        out.push_str(&format!("{}: no spec covers this file\n", s(f)));
    }
    if v["components"].as_array().is_some_and(|a| a.is_empty()) && v["uncovered"].as_array().is_some_and(|a| a.is_empty()) {
        out.push_str("no component in scope\n");
    }
    out.trim_end().to_string() + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    const TESTING: &str = "component testing;\n\nextension unit {\n  runner bazel;\n  runs \"tests/**\";\n}\n";

    const PAY: &str = "component pay;\n\nowns pay/;\n\nrule charge {\n  does \"charge the card once\";\n}\n";

    const SHOP: &str = "component shop;\n\ndepends on pay;\ndepends on testing;\nuses testing/unit;\n\nowns src/;\nowns not src/gen/;\n\ndecision hold-payments {\n  status accepted;\n  says \"Hold the payment until the buyer confirms.\";\n  because \"trust\";\n}\n\nrule hold {\n  rests on hold-payments;\n  does \"hold the payment until the buyer confirms\";\n  case late {\n    when \"the item is late\";\n  }\n}\n\nrule refund {\n  does \"refund within 48 hours\";\n  watches \"app/routes.rs\";\n}\n";

    fn vcs(root: &Path, args: &[&str]) {
        let ok = Command::new("git").arg("-C").arg(root).args(["-c", "user.email=t@t", "-c", "user.name=t"]).args(args).output().unwrap().status.success();
        assert!(ok, "git {args:?}");
    }

    fn repo(name: &str) -> PathBuf {
        let base = std::env::var("TEST_TMPDIR").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
        let root = base.join(format!("probata-context-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let files = [
            ("testing.probata", TESTING),
            ("pay.probata", PAY),
            ("shop.probata", SHOP),
            ("pay/card.rs", "fn charge() {}\n"),
            ("src/hold.rs", "fn hold() {}\n"),
            ("src/gen/api.rs", "// generated\n"),
            ("app/routes.rs", "routes\n"),
            ("docs/notes.txt", "notes\n"),
            ("tests/hold_test.rs", concat!("// ", "spec: shop/hold/late\n")),
        ];
        for (path, text) in files {
            let p = root.join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        vcs(&root, &["init", "-q", "-b", "main"]);
        vcs(&root, &["add", "-A"]);
        vcs(&root, &["commit", "-q", "-m", "base"]);
        root
    }

    fn specs(root: &Path) -> (Model, Vec<PathBuf>) {
        let names: Vec<PathBuf> = ["testing.probata", "pay.probata", "shop.probata"].iter().map(|n| root.join(n)).collect();
        let srcs: Vec<(String, String)> = names.iter().map(|p| (p.display().to_string(), std::fs::read_to_string(p).unwrap())).collect();
        let (m, diags) = crate::analyze(&srcs);
        assert!(diags.iter().all(|d| d.severity != crate::diag::Severity::Error), "{diags:?}");
        (m, names)
    }

    fn run(root: &Path, scope: Scope) -> Value {
        let (model, names) = specs(root);
        let cx = verify::context(&model, root).unwrap();
        context(&model, root, &names, Some(&cx), &scope).unwrap()
    }

    fn paths(ps: &[&str]) -> Scope {
        Scope::Paths(ps.iter().map(|p| p.to_string()).collect())
    }

    fn comp<'a>(v: &'a Value, id: &str) -> &'a Value {
        v["components"].as_array().unwrap().iter().find(|c| c["id"] == json!(id)).unwrap_or_else(|| panic!("no {id} in {v:#}"))
    }

    fn ids(v: &Value) -> Vec<String> {
        v["components"].as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap().to_string()).collect()
    }

    fn rule_refs(c: &Value) -> Vec<String> {
        c["rules"].as_array().unwrap().iter().map(|r| r["ref"].as_str().unwrap().to_string()).collect()
    }

    #[test]
    fn an_owned_file_brings_its_whole_component_and_what_it_reopens() {
        let root = repo("owns");
        let v = run(&root, paths(&["src/hold.rs"]));
        assert_eq!(ids(&v), ["shop"]);
        let shop = comp(&v, "shop");
        assert_eq!(shop["in_scope_by"], json!(["owns", "reopens"]));
        assert_eq!(shop["complete"], json!(true));
        assert_eq!(rule_refs(shop), ["shop/hold", "shop/refund"]);
        let hold = &shop["rules"][0];
        assert_eq!(hold["type"], json!("test"));
        assert_eq!(hold["proof"]["evidence"], json!(["tests/hold_test.rs"]));
        assert_eq!(hold["state"], json!("not-verified"));
        assert_eq!(hold["properties"]["cases"], json!([{ "ref": "shop/hold/late", "title": "the item is late" }]));
        assert_eq!(shop["decisions"], json!([{ "ref": "shop/hold-payments", "status": "accepted", "says": "Hold the payment until the buyer confirms." }]));
        // The components it depends on, by their rule titles only.
        assert_eq!(
            shop["depends_on"],
            json!([{ "component": "pay", "rules": [{ "ref": "pay/charge", "title": "charge the card once" }] }, { "component": "testing", "rules": [] }])
        );
        // The test citing `hold` hashes the component's code: it goes stale. Its adequate
        // judgement rests on the tests and the meaning, not the code: it stays.
        assert_eq!(
            shop["reopens"],
            json!([{ "kind": "test", "subject": "tests/hold_test.rs", "rules": ["shop/hold"], "state": "not-verified", "because": ["src/hold.rs"] }])
        );
        assert_eq!(v["uncovered"], json!([]));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn owns_not_watches_cites_and_unowned_files() {
        let root = repo("scoping");
        let v = run(&root, paths(&["src/gen/api.rs", "app/routes.rs", "docs/notes.txt", "tests/hold_test.rs"]));
        // `owns not` takes generated code out of `shop`; nothing else covers it or the notes.
        assert_eq!(v["uncovered"], json!(["docs/notes.txt", "src/gen/api.rs"]));
        let files = v["files"].as_array().unwrap();
        let routes = files.iter().find(|f| f["file"] == json!("app/routes.rs")).unwrap();
        assert_eq!((routes["owner"].clone(), routes["watched_by"].clone()), (Value::Null, json!(["shop/refund"])));
        let test = files.iter().find(|f| f["file"] == json!("tests/hold_test.rs")).unwrap();
        assert_eq!(test["cites"], json!(["shop/hold/late"]));
        // Only the rules the files touch: `refund` watches routes, the test cites `hold`.
        let shop = comp(&v, "shop");
        assert_eq!(shop["in_scope_by"], json!(["watches", "cites", "reopens"]));
        assert_eq!(shop["complete"], json!(false));
        assert_eq!(rule_refs(shop), ["shop/hold", "shop/refund"]);
        let kinds: Vec<(String, Value)> = shop["reopens"].as_array().unwrap().iter().map(|r| (r["kind"].as_str().unwrap().to_string(), r["because"].clone())).collect();
        assert_eq!(kinds, [("test".to_string(), json!(["tests/hold_test.rs"])), ("adequate".to_string(), json!(["tests/hold_test.rs"]))]);
        // A watched file alone: just the rule that watches it; no test cites `refund`.
        let v = run(&root, paths(&["app/routes.rs"]));
        assert_eq!(rule_refs(comp(&v, "shop")), ["shop/refund"]);
        assert_eq!(comp(&v, "shop")["reopens"], json!([]));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_folder_a_spec_file_and_a_passed_test_going_stale() {
        let root = repo("folder");
        let (model, _) = specs(&root);
        let cx = verify::context(&model, &root).unwrap();
        let fp = cx.test_fingerprint(&model.components["shop"], "tests/hold_test.rs");
        let path = ledger::test_path(&root, "shop", "tests/hold_test.rs");
        let mut e: SuiteEntry = ledger::read(&path).unwrap();
        ledger::add_pass(&mut e, &fp);
        ledger::write(&path, &e).unwrap();
        let v = run(&root, paths(&[&relative_to_root(&root, "src")]));
        assert_eq!(v["scope"]["files"], json!(["src/gen/api.rs", "src/hold.rs"]));
        assert_eq!(comp(&v, "shop")["reopens"][0]["state"], json!("passed"));
        assert_eq!(comp(&v, "shop")["reopens"][0]["because"], json!(["src/hold.rs"]));
        assert_eq!(comp(&v, "shop")["rules"][0]["state"], json!("not-verified"), "passed, but no adequate judgement yet");
        // A spec file brings the components it declares.
        let v = run(&root, paths(&["pay.probata"]));
        assert_eq!(ids(&v), ["pay"]);
        assert_eq!(comp(&v, "pay")["in_scope_by"], json!(["spec"]));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_component_by_name() {
        let root = repo("component");
        let v = run(&root, Scope::Component("pay".into()));
        assert_eq!(v["scope"], json!({ "by": "component", "component": "pay", "base": null, "files": [] }));
        assert_eq!(ids(&v), ["pay"]);
        assert_eq!(comp(&v, "pay")["reopens"], Value::Null);
        assert_eq!(comp(&v, "pay")["rules"][0]["proof"]["evidence"], json!([]));
        let (model, names) = specs(&root);
        assert!(context(&model, &root, &names, None, &Scope::Component("nope".into())).is_err());
        // Outside a repository: no states, no evidence.
        let v = context(&model, &root, &names, None, &Scope::Component("pay".into())).unwrap();
        assert_eq!((v["git"].clone(), comp(&v, "pay")["rules"][0]["state"].clone()), (json!(false), Value::Null));
        assert_eq!(comp(&v, "pay")["rules"][0]["proof"]["evidence"], Value::Null);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn changed_files_since_the_merge_base() {
        let root = repo("changed");
        std::fs::write(root.join("pay/card.rs"), "fn charge() { once() }\n").unwrap();
        vcs(&root, &["checkout", "-q", "-b", "work"]);
        std::fs::write(root.join("docs/notes.txt"), "more notes\n").unwrap();
        vcs(&root, &["commit", "-q", "-m", "notes", "docs/notes.txt"]);
        // No upstream: against `main`, the commit on the branch and the edit in the working tree.
        let (base, files) = changed_files(&root, None).unwrap();
        assert_eq!((base.as_str(), files.clone()), ("main", vec!["docs/notes.txt".to_string(), "pay/card.rs".to_string()]));
        let v = run(&root, Scope::Changed { base, files });
        assert_eq!(v["scope"]["by"], json!("changed"));
        assert_eq!(v["scope"]["base"], json!("main"));
        assert_eq!(ids(&v), ["pay"]);
        assert_eq!(v["uncovered"], json!(["docs/notes.txt"]));
        assert_eq!(changed_files(&root, Some("HEAD")).unwrap().1, ["pay/card.rs"]);
        assert!(changed_files(&root, Some("no-such-rev")).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_json_shape_is_the_documented_one() {
        let root = repo("shape");
        let v = run(&root, paths(&["src/hold.rs"]));
        let keys = |x: &Value| {
            let mut k: Vec<String> = x.as_object().unwrap().keys().cloned().collect();
            k.sort();
            k
        };
        assert_eq!(v["schema"], json!("probata.context/0"));
        assert_eq!(keys(&v), ["components", "files", "git", "root", "schema", "scope", "uncovered"]);
        assert_eq!(keys(&v["scope"]), ["base", "by", "component", "files"]);
        assert_eq!(keys(&v["files"][0]), ["cites", "covered", "evidence_for", "file", "owner", "spec_of", "watched_by"]);
        let shop = comp(&v, "shop");
        assert_eq!(keys(shop), ["complete", "decisions", "depends_on", "id", "in_scope_by", "owns", "owns_not", "reopens", "rules", "source"]);
        assert_eq!(keys(&shop["rules"][0]), ["examples", "id", "proof", "properties", "ref", "rests_on", "source", "state", "title", "type", "watches", "why"]);
        assert_eq!(keys(&shop["rules"][0]["proof"]), ["by", "evidence"]);
        assert_eq!(keys(&shop["reopens"][0]), ["because", "kind", "rules", "state", "subject"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The context reads through the marks cache and asks only the components in scope what
    /// reopens; the reference reads every file and asks every component. Same JSON, for every file,
    /// folder, component and a branch's changes, with tests passed, stale and never run.
    #[test]
    fn the_scoped_context_is_the_full_one() {
        for root in [verify::tests::deeplink_repo("context-full-deeplink"), verify::tests::monorepo("context-full-mono")] {
            let ws = verify::tests::monorepo_model(&root);
            // One test passed at its fingerprint, one stale.
            if let Some(shop) = ws.model.components.get("shop") {
                let cx = verify::context(&ws.model, &root).unwrap();
                let path = ledger::test_path(&root, "shop", "tests/hold_test.rs");
                let mut e: SuiteEntry = ledger::read(&path).unwrap();
                ledger::add_pass(&mut e, &cx.test_fingerprint(shop, "tests/hold_test.rs"));
                ledger::write(&path, &e).unwrap();
                let path = ledger::test_path(&root, "shop", "tests/refund_test.rs");
                let mut e: SuiteEntry = ledger::read(&path).unwrap();
                ledger::add_pass(&mut e, "an-older-fingerprint");
                ledger::write(&path, &e).unwrap();
            }
            let (scoped, full) = (verify::context(&ws.model, &root).unwrap(), verify::context_from_report(&ws.model, &root).unwrap());
            scoped.memoize_hashes();
            full.memoize_hashes();
            let mut scopes: Vec<Scope> = full.files.iter().map(|f| paths(&[f])).collect();
            scopes.extend(["src/", "tests/", "App/", "specs/"].map(|d| paths(&[d])));
            scopes.extend(ws.model.components.keys().map(|c| Scope::Component(c.clone())));
            let changed = ["App/Deeplink/Sources/ChatbotDeeplink.swift", "src/shop/a000.rs", "tests/hold_test.rs", "shots/shop-light.png", "gone.rs"];
            scopes.push(Scope::Changed { base: "main".into(), files: changed.map(String::from).to_vec() });
            for s in &scopes {
                let a = context(&ws.model, &root, &ws.files, Some(&scoped), s).unwrap();
                let b = build(&ws.model, &root, &ws.files, Some(&full), s, false).unwrap();
                assert_eq!(a, b, "{s:?}");
            }
            // The comparison covers something: tests, states and reopens of several kinds.
            let v = context(&ws.model, &root, &ws.files, Some(&scoped), &Scope::Changed { base: "main".into(), files: changed.map(String::from).to_vec() }).unwrap();
            let kinds: BTreeSet<String> = v["components"].as_array().unwrap().iter().flat_map(|c| c["reopens"].as_array().unwrap().iter().map(|r| r["kind"].as_str().unwrap().to_string())).collect();
            assert!(kinds.contains("run") || kinds.contains("test"), "{kinds:?}");
            let _ = std::fs::remove_dir_all(&root);
        }
    }

    #[test]
    fn the_text_puts_titles_first() {
        let root = repo("text");
        let t = text(&run(&root, paths(&["src/hold.rs", "docs/notes.txt"])));
        let expected = "\
shop — owns src/ (not src/gen/)
  hold the payment until the buyer confirms
    test · hold_test.rs · not verified — tests/hold_test.rs has not passed yet: probata verify
    does: \"hold the payment until the buyer confirms\"
    cases: the item is late
  refund within 48 hours
    test · no evidence · not verified — no test cites it and it is not judged
    does: \"refund within 48 hours\"
  depends on pay: charge the card once
  rests on shop/hold-payments (accepted): Hold the payment until the buyer confirms.
  if you change src/hold.rs:
    test tests/hold_test.rs would run again for \"hold the payment until the buyer confirms\" (not verified today)

docs/notes.txt: no spec covers this file
";
        assert_eq!(t, expected);
        let _ = std::fs::remove_dir_all(&root);
    }
}
