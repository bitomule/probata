// implements: projections
//! `probata context`: what an agent, an editor or any integrator needs before working on some code.
//! For the components in scope (the ones that own the given files, the rules of others whose scope
//! holds them or whose tests cite them, a named component, or what a branch changed): their rules with how each is proven
//! and its state, the decisions they rest on, the contracts of the components they depend on, and
//! what a change to the given files reopens. One model load; states come from the same code as
//! `probata status`; what reopens is computed from the files each fingerprint hashes, with nothing
//! changed on disk. The JSON (`probata.context/0`) is the protocol: docs/context.md.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

use crate::graph;
use crate::model::{Component, Model, Rule};
use crate::verify::{self, Context, State};

pub const SCHEMA: &str = "probata.context/0";

/// What the context is asked about.
#[derive(Debug, Clone, PartialEq)]
pub enum Scope {
    /// Files or folders, relative to the root.
    Paths(Vec<String>),
    Component(String),
    /// One rule, `component/rule`: the rule, the decisions it rests on and the conventions that
    /// apply to it.
    Rule(String),
    /// What changed in the working tree and since the merge-base with `base` (see `changed_files`).
    Changed { base: String, files: Vec<String> },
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
    if git(root, &["rev-parse", "--git-dir"]).is_err() {
        return Err(format!("--changed needs a git repository: {} is not in one", root.display()));
    }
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
    implemented_by: Vec<String>,
    cites: Vec<String>,
    spec_of: Vec<String>,
}

impl FileLinks {
    fn covered(&self) -> bool {
        self.owner.is_some() || !self.implemented_by.is_empty() || !self.cites.is_empty() || !self.spec_of.is_empty()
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

/// What a change to `given` reopens: every method run whose fingerprint hashes one of them, so
/// every test of a component one of them is part of. Only the components in `scope` are asked about
/// (`None`: every one, the reference computation), and those whose runner or its inputs changed.
fn reopens(cx: &Context, given: &BTreeSet<String>, scope: Option<&BTreeSet<String>>) -> Result<Vec<Reopen>, String> {
    let hit = |seen: &BTreeSet<String>| -> Vec<String> { seen.iter().filter(|s| given.contains(crate::sections::split(s).0)).cloned().collect() };
    let asked = |c: &Component| scope.is_none_or(|s| s.contains(&c.id));
    let mut out = vec![];
    let affected = crate::methods::affected_runners(cx.model, given)?;
    let run_by_affected = |c: &Component| verify::units_of(c).iter().filter_map(|r| cx.method_links.get(r)).any(|links| links.keys().any(|method| affected.contains(method)));
    let rests: BTreeSet<&str> = cx.model.components.values().filter(|c| asked(c) || run_by_affected(c)).map(|c| c.id.as_str()).collect();
    for (c, reference) in verify::units(cx.model) {
        if !rests.contains(c.id.as_str()) || !cx.method_links.contains_key(&reference) {
            continue;
        }
        let evaluation = match (verify::find_rule(cx.model, &reference), verify::find_event(cx.model, &reference)) {
            (Some(rule), _) if rule.methods().is_some() => crate::methods::evaluate(cx, c, rule)?,
            (None, Some((c, m, e))) => crate::methods::evaluate_event(cx, c, m, e)?,
            _ => continue,
        };
        for (method, id, _, inputs) in evaluation.runs() {
            let because = hit(inputs);
            if !because.is_empty() {
                let state = match evaluation.method_state(method) {
                    "valid" => "passed",
                    "unmet" => "failed",
                    "stale" => "stale",
                    _ => "not-verified",
                };
                out.push(Reopen { component: c.id.clone(), kind: "run", subject: id.into(), rules: vec![reference.clone()], state, because });
            }
        }
    }
    // A convention's checks run on the tests and code of the rules that follow it: a change to
    // them reopens the check of the convention on that rule, in the convention's component.
    for (c, r) in crate::conventions::all(cx.model) {
        let subjects = crate::conventions::subjects(cx.model, c, r);
        let methods: Vec<&str> = r.methods().into_iter().flatten().collect();
        if !asked(c) && !subjects.iter().any(|(sc, _)| asked(sc)) && !methods.iter().any(|m| affected.contains(*m)) {
            continue;
        }
        let evaluation = crate::methods::evaluate(cx, c, r)?;
        let states = evaluation.convention_states();
        for (method, id, _, inputs) in evaluation.runs() {
            let because = hit(inputs);
            let Some(on) = id.split_once("]@").map(|(_, on)| on.to_string()) else { continue };
            if because.is_empty() {
                continue;
            }
            let state = states.iter().find(|s| s.method == method && s.on.as_deref() == Some(on.as_str())).map_or("not-verified", |s| state_word(s.state));
            out.push(Reopen { component: c.id.clone(), kind: "run", subject: id.into(), rules: vec![format!("{}/{}", c.id, r.id), on], state, because });
        }
    }
    out.sort_by(|a, b| (&a.component, &a.subject).cmp(&(&b.component, &b.subject)));
    Ok(out)
}

/// A convention as context shows it: its title, its contract, the decision it applies to and its
/// methods.
fn convention_json(c: &Component, r: &Rule) -> Value {
    json!({
        "ref": format!("{}/{}", c.id, r.id),
        "title": graph::title(r),
        "applies_to": r.applies_to.as_ref().map(|l| &l.path),
        "properties": properties(r),
        "methods": r.methods().into_iter().flatten().collect::<Vec<_>>(),
        "source": graph::source(&r.loc),
    })
}

/// The worst state of the checks of a convention on `on`; the convention's own state when none of
/// its checks runs on it (it has no automated method).
fn state_on(status: &verify::RuleStatus, on: &str) -> State {
    status.checks.iter().filter(|k| k.on.as_deref() == Some(on)).map(|k| k.state).min().unwrap_or(status.state)
}

/// A rule's key properties: `when`, `then` and the decisions it rests on. Examples are listed apart.
fn properties(r: &Rule) -> Value {
    let mut p = crate::rules::props_json(&r.props);
    if let Some(m) = p.as_object_mut() {
        m.remove("examples");
        m.remove("verify");
    }
    p
}

fn examples(r: &Rule) -> Vec<String> {
    match r.props.iter().find(|p| p.name == "examples").map(|p| p.value.to_json()) {
        Some(Value::Array(a)) => a.iter().map(|v| v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string())).collect(),
        Some(v) => vec![v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string())],
        None => vec![],
    }
}

/// How a rule is proven: its methods, or its children for a parent that lists none.
fn proof_type(r: &Rule) -> String {
    match r.methods() {
        Some(methods) => methods.collect::<Vec<_>>().join(" + "),
        None => "children".into(),
    }
}

/// The context of `scope`, as `probata.context/0` JSON. Only the fingerprints of the
/// components in scope are computed, so only the files they hash are read.
pub fn context(model: &Model, root: &Path, spec_files: &[PathBuf], cx: &Context, scope: &Scope) -> Result<Value, String> {
    build(model, root, spec_files, cx, scope, true)
}

/// `scoped`: what reopens is asked only of the components in scope; otherwise of every one.
fn build(model: &Model, root: &Path, spec_files: &[PathBuf], cx: &Context, scope: &Scope, scoped: bool) -> Result<Value, String> {
    let known: &[String] = &cx.files;
    // The files asked about, and how each relates to the specs.
    let given: Vec<String> = match scope {
        Scope::Changed { files, .. } => files.clone(),
        Scope::Paths(ps) => {
            let mut v: Vec<String> = ps.iter().flat_map(|p| expand(p, known)).collect();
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
    if let Scope::Rule(reference) = scope {
        if verify::find_rule(model, reference).is_none() {
            return Err(format!("no rule `{reference}` in these specs: name it `component/rule`"));
        }
    }
    let canon = |p: &Path| p.canonicalize().ok();
    let spec_canon: Vec<(Option<PathBuf>, &PathBuf)> = spec_files.iter().map(|p| (canon(p), p)).collect();
    let mut links: BTreeMap<String, FileLinks> = BTreeMap::new();
    for f in &given {
        let mut l = FileLinks { owner: model.components.values().find(|c| cx.direct.iter().any(|(reference, set)| crate::impact::binds(set, f) && reference.split('/').next() == Some(c.id.as_str()))).map(|c| c.id.clone()), ..Default::default() };
        for c in model.components.values() {
            for r in c.rules.iter().filter(|r| cx.implementations.get(&format!("{}/{}", c.id, r.id)).is_some_and(|set| crate::impact::binds(set, f))) {
                l.implemented_by.push(format!("{}/{}", c.id, r.id));
            }
        }
        l.cites = cx.marks.get(f).map(|m| m.iter().cloned().collect()).unwrap_or_default();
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
    if let Scope::Rule(reference) = scope {
        why.entry(comp_of(reference)).or_default().insert("rule");
        touched.entry(comp_of(reference)).or_default().insert(reference.clone());
    }
    for (file, l) in &links {
        if let Some(o) = l.owner.as_ref().filter(|o| cx.direct.get(*o).is_some_and(|set| crate::impact::binds(set, file))) {
            why.entry(o.clone()).or_default().insert("implements");
        }
        for c in &l.spec_of {
            why.entry(c.clone()).or_default().insert("spec");
        }
        for (list, tag) in [(&l.implemented_by, "implements-rule"), (&l.cites, "cites")] {
            for r in list {
                why.entry(comp_of(r)).or_default().insert(tag);
                // A mark may name an event (`Machine/event`): only rules are listed.
                let unit: Vec<&str> = r.splitn(3, '/').collect();
                let machine = unit.get(1).is_some_and(|u| u.starts_with(|ch: char| ch.is_ascii_uppercase()));
                touched.entry(comp_of(r)).or_default().insert(if machine { unit[..2].join("/") } else { r.clone() });
            }
        }
    }
    why.retain(|c, _| model.components.contains_key(c));
    let given_set: BTreeSet<String> = given.iter().cloned().collect();
    // Every answer below is about these components.
    let in_scope: BTreeSet<String> = why.keys().cloned().collect();
    let reopened = match scope {
        Scope::Paths(_) | Scope::Changed { .. } => Some(reopens(cx, &given_set, scoped.then_some(&in_scope))?),
        Scope::Component(_) | Scope::Rule(_) => None,
    };
    crate::timing::mark("reopens");
    if let Some(rs) = &reopened {
        for r in rs {
            if model.components.contains_key(&r.component) {
                why.entry(r.component.clone()).or_default().insert("reopens");
                touched.entry(r.component.clone()).or_default().extend(r.rules.iter().filter(|u| !u.split('/').nth(1).is_some_and(|x| x.starts_with(|ch: char| ch.is_ascii_uppercase()))).cloned());
            }
        }
    }
    let whole = |c: &str| why.get(c).is_some_and(|w| w.iter().any(|t| matches!(*t, "implements" | "spec" | "component")));
    let listed = |c: &Component, r: &Rule| whole(&c.id) || touched.get(&c.id).is_some_and(|t| t.contains(&format!("{}/{}", c.id, r.id)));
    // States only for the rules listed.
    let states: BTreeMap<String, verify::RuleStatus> = verify::status_where(cx, |reference| {
        let c = comp_of(reference);
        match (model.components.get(&c), verify::find_rule(model, reference)) {
            (Some(comp), Some(r)) => why.contains_key(&c) && listed(comp, r),
            _ => false,
        }
    })?
    .into_iter()
    .map(|s| (s.reference.clone(), s))
    .collect();
    crate::timing::mark("states");
    // The state of every convention that applies to a listed rule or belongs to a component in
    // scope, each evaluated once.
    let mut conventions: BTreeMap<String, verify::RuleStatus> = BTreeMap::new();
    for (c, r) in crate::conventions::all(model) {
        let owned = why.contains_key(&c.id);
        let follows = || crate::conventions::subjects(model, c, r).iter().any(|(sc, s)| why.contains_key(&sc.id) && listed(sc, s));
        if owned || follows() {
            if let Some(e) = verify::evaluation(cx, c, &format!("{}/{}", c.id, r.id))? {
                conventions.insert(e.status.reference.clone(), e.status);
            }
        }
    }
    crate::timing::mark("conventions");
    let mut components = vec![];
    for (id, tags) in &why {
        let c = &model.components[id];
        let mut rules = vec![];
        let mut rests: Vec<String> = vec![];
        for r in c.rules.iter().filter(|r| listed(c, r)) {
            let reference = format!("{}/{}", c.id, r.id);
            let evidence: Vec<String> = cx.cites.iter().filter(|(_, us)| us.contains(&reference)).map(|(f, _)| f.clone()).collect();
            let st = states.get(&reference);
            for l in &r.rests_on {
                if !rests.contains(&l.path) {
                    rests.push(l.path.clone());
                }
            }
            let documents = cx.documents.get(&reference);
            rules.push(json!({
                "ref": reference,
                "id": r.id,
                "title": graph::title(r),
                "type": proof_type(r),
                "properties": properties(r),
                "examples": examples(r),
                "rests_on": r.rests_on.iter().map(|l| &l.path).collect::<Vec<_>>(),
                "proof": { "evidence": evidence, "by": st.map(|s| json!(s.by)).unwrap_or(Value::Null) },
                "state": st.map(|s| json!(state_word(s.state))).unwrap_or(Value::Null),
                "why": st.map(|s| json!(s.why)).unwrap_or(Value::Null),
                "source": graph::source(&r.loc),
                "documents": documents.into_iter().flatten().collect::<Vec<_>>(),
                "conventions": crate::conventions::applying_to(model, c, r).into_iter().map(|(cc, cr)| {
                    let mut v = convention_json(cc, cr);
                    let state = conventions.get(&format!("{}/{}", cc.id, cr.id)).map(|st| state_on(st, &reference));
                    v["state"] = state.map(|s| json!(state_word(s))).unwrap_or(Value::Null);
                    v
                }).collect::<Vec<_>>(),
            }));
        }
        let owned: Vec<Value> = c.rules.iter().filter(|r| crate::conventions::is_convention(r) && listed(c, r)).map(|r| {
            let mut v = convention_json(c, r);
            let st = conventions.get(&format!("{}/{}", c.id, r.id));
            v["state"] = st.map(|s| json!(state_word(s.state))).unwrap_or(Value::Null);
            v["subjects"] = json!(crate::conventions::subjects(model, c, r).into_iter().map(|(sc, s)| {
                let on = format!("{}/{}", sc.id, s.id);
                json!({ "ref": on, "title": graph::title(s), "state": st.map(|st| json!(state_word(state_on(st, &on)))).unwrap_or(Value::Null) })
            }).collect::<Vec<_>>());
            v
        }).collect();
        let decisions: Vec<Value> = rests
            .iter()
            .map(|d| match crate::links::find_decision(model, d) {
                Some(x) => json!({ "ref": d, "status": x.status, "title": x.title }),
                None => json!({ "ref": d, "status": null, "title": null }),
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
                .map(|r| json!({ "kind": r.kind, "subject": r.subject, "rules": r.rules, "state": r.state, "because": r.because }))
                .collect::<Vec<_>>()
        });
        let order = ["component", "rule", "implements", "spec", "implements-rule", "cites", "reopens"];
        let mut in_scope_by: Vec<&str> = tags.iter().copied().collect();
        in_scope_by.sort_by_key(|t| order.iter().position(|o| o == t));
        components.push(json!({
            "id": c.id,
            "in_scope_by": in_scope_by,
            "complete": whole(id),
            "source": c.loc.as_ref().map(graph::source),
            "rules": rules,
            "decisions": decisions,
            "depends_on": depends_on,
            "reopens": reopens_here,
            "conventions": owned,
        }));
    }
    let files: Vec<Value> = links
        .iter()
        .map(|(f, l)| {
            json!({
                "file": f, "owner": l.owner, "implemented_by": l.implemented_by, "cites": l.cites,
                "spec_of": l.spec_of, "covered": l.covered(),
            })
        })
        .collect();
    let uncovered: Vec<&String> = links.iter().filter(|(_, l)| !l.covered()).map(|(f, _)| f).collect();
    let (by, component, base) = match scope {
        Scope::Paths(_) => ("paths", None, None),
        Scope::Component(id) => ("component", Some(id.clone()), None),
        Scope::Rule(reference) => ("rule", Some(comp_of(reference)), None),
        Scope::Changed { base, .. } => ("changed", None, Some(base.clone())),
    };
    let rule = match scope {
        Scope::Rule(reference) => Some(reference.clone()),
        _ => None,
    };
    Ok(json!({
        "schema": SCHEMA,
        "root": root.display().to_string(),
        "scope": { "by": by, "component": component, "rule": rule, "base": base, "files": given },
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
        let mut head = s(&c["id"]);
        if c["complete"] == json!(false) {
            head.push_str(&format!("  [only the rules the files touch: {}]", list(&c["in_scope_by"]).join(", ")));
        }
        out.push_str(&head);
        out.push('\n');
        for r in c["rules"].as_array().into_iter().flatten() {
            let ev = match r["proof"]["evidence"].as_array() {
                Some(a) if !a.is_empty() => a.iter().map(|f| short(&s(f))).collect::<Vec<_>>().join(", "),
                _ => "no evidence".to_string(),
            };
            let st = match (&r["state"], &r["why"]) {
                (Value::Null, _) => "state unknown".to_string(),
                (st, Value::String(w)) => format!("{} — {w}", word(st)),
                (st, _) => word(st),
            };
            out.push_str(&format!("  {}\n    {} · {} · {}\n", s(&r["title"]), s(&r["type"]), ev, st));
            let mut properties: Vec<_> = r["properties"].as_object().into_iter().flatten().collect();
            properties.sort_by_key(|(k, _)| (["given", "when", "then"].iter().position(|x| *x == k.as_str()).unwrap_or(3), k.to_string()));
            for (k, x) in properties {
                out.push_str(&format!("    {k}: {}\n", value(x)));
            }
            for e in list(&r["examples"]) {
                out.push_str(&format!("    e.g. {e}\n"));
            }
            let documents = list(&r["documents"]);
            if !documents.is_empty() {
                out.push_str(&format!("    cited in {}\n", documents.join(", ")));
            }
            for k in r["conventions"].as_array().into_iter().flatten() {
                let then = value(&k["properties"]["then"]);
                out.push_str(&format!("    follows \"{}\" ({}, {}): {then} · {}\n", s(&k["title"]), s(&k["ref"]), list(&k["methods"]).join(" + "), word(&k["state"])));
            }
        }
        for k in c["conventions"].as_array().into_iter().flatten() {
            let subjects: Vec<String> = k["subjects"].as_array().into_iter().flatten().map(|x| format!("{} ({})", s(&x["ref"]), word(&x["state"]))).collect();
            let on = if subjects.is_empty() { "no rule rests on it yet".to_string() } else { subjects.join(", ") };
            out.push_str(&format!("  convention \"{}\" applies to {}: {on}\n", s(&k["title"]), s(&k["applies_to"])));
        }
        for d in c["depends_on"].as_array().into_iter().flatten() {
            let titles: Vec<String> = d["rules"].as_array().into_iter().flatten().map(|r| s(&r["title"])).collect();
            // A component with no rules (one that only declares methods) is no contract.
            if !titles.is_empty() {
                out.push_str(&format!("  depends on {}: {}\n", s(&d["component"]), titles.join("; ")));
            }
        }
        for d in c["decisions"].as_array().into_iter().flatten() {
            out.push_str(&format!("  rests on {} ({}): {}\n", s(&d["ref"]), value(&d["status"]), value(&d["title"])));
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
                    let rule = list(&r["rules"]).first().map(|u| name(u)).unwrap_or_else(|| s(&r["subject"]));
                    let subject = s(&r["subject"]);
                    let (subject, on) = match subject.split_once("]@") {
                        Some((check, on)) => (format!("{check}]"), format!(" on {on}")),
                        None => (subject, String::new()),
                    };
                    let method = subject.rsplit_once('[').map(|(_, m)| format!(" [{}]", m.trim_end_matches(']'))).unwrap_or_default();
                    let what = format!("{rule}{method}{on} would run again");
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

    const TESTING: &str = "[runner.unit]\npath = \"tools/unit\"\n";

    const PAY: &str = "Feature: Pay\n\n  @unit\n  Scenario: Charge the card once\n    When an order is paid\n    Then the card is charged once\n";

    const SHOP: &str = "Feature: Shop\n\n  @unit\n  Scenario: Hold\n    Rests on: hold-payments\n    When a buyer pays\n    Then the payment is held until the buyer confirms\n\n  @unit\n  Scenario: Refund\n    When a buyer asks for a refund\n    Then it is paid within 48 hours\n";

    const SHOP_TOML: &str = "depends = [\"pay\"]\n";

    const HOLD_PAYMENTS: &str = "---\ntitle: Hold the payment until the buyer confirms\n---\n\nBuyers trust a shop that can give the money back.\n";

    fn vcs(root: &Path, args: &[&str]) {
        let ok = Command::new("git").arg("-C").arg(root).args(["-c", "user.email=t@t", "-c", "user.name=t"]).args(args).output().unwrap().status.success();
        assert!(ok, "git {args:?}");
    }

    fn repo(name: &str) -> PathBuf {
        let base = std::env::var("TEST_TMPDIR").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
        let root = base.join(format!("probata-context-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let files = [
            ("specs/probata.toml", TESTING),
            ("specs/pay/pay.feature", PAY),
            ("specs/shop/shop.feature", SHOP),
            ("specs/shop/shop.toml", SHOP_TOML),
            ("specs/shop/adr/hold-payments.md", HOLD_PAYMENTS),
            ("tools/unit", "#!/bin/sh\n"),
            ("pay/card.rs", concat!("// ", "implements: pay\nfn charge() {}\n")),
            ("src/hold.rs", concat!("// ", "implements: shop\nfn hold() {}\n")),
            ("src/gen/api.rs", "// generated\n"),
            ("app/routes.rs", concat!("// ", "implements: shop/refund\nroutes\n")),
            ("docs/notes.txt", "notes\n"),
            ("tests/hold_test.rs", concat!("// ", "spec: shop/hold\n")),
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
        let ws = crate::load(&[root.join("specs")], root);
        assert!(ws.diags.iter().all(|d| d.severity != crate::diag::Severity::Error), "{:?}", ws.diags);
        (ws.model, ws.files)
    }

    fn run(root: &Path, scope: Scope) -> Value {
        let (model, names) = specs(root);
        let cx = verify::context(&model, root).unwrap();
        context(&model, root, &names, &cx, &scope).unwrap()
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

    /// Records a pass of every check of `reference`.
    fn pass(model: &Model, root: &Path, reference: &str) {
        let cx = verify::context(model, root).unwrap();
        let (c, _) = reference.split_once('/').unwrap();
        verify::evaluation(&cx, &model.components[c], reference).unwrap().unwrap().pass(&cx);
    }

    #[test]
    fn a_file_implementing_a_component_brings_it_whole_with_what_it_reopens() {
        let root = repo("implements");
        let v = run(&root, paths(&["src/hold.rs"]));
        assert_eq!(ids(&v), ["shop"]);
        let shop = comp(&v, "shop");
        assert_eq!(shop["in_scope_by"], json!(["implements", "implements-rule", "reopens"]));
        assert_eq!(shop["complete"], json!(true));
        assert_eq!(rule_refs(shop), ["shop/hold", "shop/refund"]);
        let hold = &shop["rules"][0];
        assert_eq!(hold["type"], json!("unit"));
        assert_eq!(hold["proof"]["evidence"], json!(["tests/hold_test.rs"]));
        assert_eq!(hold["state"], json!("not-verified"));
        assert_eq!(hold["properties"], json!({ "when": "a buyer pays", "then": "the payment is held until the buyer confirms", "rests on": ["hold-payments"] }));
        assert_eq!(shop["decisions"], json!([{ "ref": "shop/hold-payments", "status": "accepted", "title": "Hold the payment until the buyer confirms" }]));
        // The components it depends on, by their rule titles only.
        assert_eq!(shop["depends_on"], json!([{ "component": "pay", "rules": [{ "ref": "pay/charge-the-card-once", "title": "Charge the card once" }] }]));
        // The run of `hold` hashes the component's code: it reopens.
        assert_eq!(
            shop["reopens"],
            json!([{ "kind": "run", "subject": "shop/hold[unit]", "rules": ["shop/hold"], "state": "not-verified", "because": ["src/hold.rs"] }])
        );
        assert_eq!(v["uncovered"], json!([]));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_file_implementing_a_rule_cites_and_unassociated_files() {
        let root = repo("rules");
        let v = run(&root, paths(&["src/gen/api.rs", "app/routes.rs", "docs/notes.txt", "tests/hold_test.rs"]));
        // The generated code and the notes implement nothing and cite nothing.
        assert_eq!(v["uncovered"], json!(["docs/notes.txt", "src/gen/api.rs"]));
        let files = v["files"].as_array().unwrap();
        let routes = files.iter().find(|f| f["file"] == json!("app/routes.rs")).unwrap();
        assert_eq!((routes["owner"].clone(), routes["implemented_by"].clone()), (json!("shop"), json!(["shop/refund"])));
        let test = files.iter().find(|f| f["file"] == json!("tests/hold_test.rs")).unwrap();
        assert_eq!(test["cites"], json!(["shop/hold"]));
        // Only the rules the files touch: `refund` is implemented by routes, the test cites `hold`.
        let shop = comp(&v, "shop");
        assert_eq!(shop["in_scope_by"], json!(["implements-rule", "cites", "reopens"]));
        assert_eq!(shop["complete"], json!(false));
        assert_eq!(rule_refs(shop), ["shop/hold", "shop/refund"]);
        let kinds: Vec<(String, Value)> = shop["reopens"].as_array().unwrap().iter().map(|r| (r["kind"].as_str().unwrap().to_string(), r["because"].clone())).collect();
        assert_eq!(kinds, [("run".to_string(), json!(["app/routes.rs", "tests/hold_test.rs"]))]);
        // A file implementing one rule is part of its component: the test of another rule runs again.
        let v = run(&root, paths(&["app/routes.rs"]));
        assert_eq!(rule_refs(comp(&v, "shop")), ["shop/hold", "shop/refund"]);
        assert_eq!(comp(&v, "shop")["reopens"][0]["subject"], json!("shop/hold[unit]"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_folder_a_spec_file_and_a_passed_run_going_stale() {
        let root = repo("folder");
        let (model, _) = specs(&root);
        pass(&model, &root, "shop/hold");
        let v = run(&root, paths(&[&relative_to_root(&root, "src")]));
        assert_eq!(v["scope"]["files"], json!(["src/gen/api.rs", "src/hold.rs"]));
        assert_eq!(comp(&v, "shop")["reopens"][0]["state"], json!("passed"));
        assert_eq!(comp(&v, "shop")["reopens"][0]["because"], json!(["src/hold.rs"]));
        assert_eq!(comp(&v, "shop")["rules"][0]["state"], json!("passed"), "a passed run is all it takes: adequacy is judged on demand");
        // A spec file brings the components it declares.
        let v = run(&root, paths(&["specs/pay/pay.feature"]));
        assert_eq!(ids(&v), ["pay"]);
        assert_eq!(comp(&v, "pay")["in_scope_by"], json!(["spec"]));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_component_by_name() {
        let root = repo("component");
        let v = run(&root, Scope::Component("pay".into()));
        assert_eq!(v["scope"], json!({ "by": "component", "component": "pay", "rule": null, "base": null, "files": [] }));
        assert_eq!(ids(&v), ["pay"]);
        assert_eq!(comp(&v, "pay")["reopens"], Value::Null);
        assert_eq!(comp(&v, "pay")["rules"][0]["proof"]["evidence"], json!([]));
        let (model, names) = specs(&root);
        let cx = verify::context(&model, &root).unwrap();
        assert!(context(&model, &root, &names, &cx, &Scope::Component("nope".into())).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn changed_files_since_the_merge_base() {
        let root = repo("changed");
        std::fs::write(root.join("pay/card.rs"), concat!("// ", "implements: pay\nfn charge() { once() }\n")).unwrap();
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
        assert_eq!(keys(&v), ["components", "files", "root", "schema", "scope", "uncovered"]);
        assert_eq!(keys(&v["scope"]), ["base", "by", "component", "files", "rule"]);
        assert_eq!(keys(&v["files"][0]), ["cites", "covered", "file", "implemented_by", "owner", "spec_of"]);
        let shop = comp(&v, "shop");
        assert_eq!(keys(shop), ["complete", "conventions", "decisions", "depends_on", "id", "in_scope_by", "reopens", "rules", "source"]);
        assert_eq!(keys(&shop["rules"][0]), ["conventions", "documents", "examples", "id", "proof", "properties", "ref", "rests_on", "source", "state", "title", "type", "why"]);
        assert_eq!(keys(&shop["rules"][0]["proof"]), ["by", "evidence"]);
        assert_eq!(keys(&shop["reopens"][0]), ["because", "kind", "rules", "state", "subject"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A shop whose convention, in its own component, applies to the decision `shop/hold` rests on.
    fn conventions_repo(name: &str) -> PathBuf {
        let root = repo(name);
        let files = [
            ("specs/probata.toml", "[runner.unit]\npath = \"tools/unit\"\n\n[runner.lint]\npath = \"tools/unit\"\n"),
            ("specs/style/style.feature", "Feature: Style\n\n  @lint\n  Scenario: Tests of a held payment give the time\n    Applies to: shop/hold-payments\n    When a test proves a rule that rests on holding payments\n    Then it never reads the system clock\n"),
            ("specs/style/style.toml", "depends = [\"shop\"]\n"),
        ];
        for (path, text) in files {
            let p = root.join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        vcs(&root, &["add", "-A"]);
        vcs(&root, &["commit", "-q", "-m", "style"]);
        root
    }

    // spec: projections/developers-can-trace-a-file-to-its-rules-and-tests/see-the-conventions-that-apply
    #[test]
    fn a_rule_its_component_and_its_files_list_the_conventions_that_apply_to_it() {
        let root = conventions_repo("conventions");
        let convention = json!({
            "ref": "style/tests-of-a-held-payment-give-the-time", "title": "Tests of a held payment give the time",
            "applies_to": "shop/hold-payments", "properties": { "when": "a test proves a rule that rests on holding payments", "then": "it never reads the system clock", "applies to": ["shop/hold-payments"] },
            "methods": ["lint"], "line": 4, "state": "not-verified",
        });
        // The source's file is where the specs were read: keep its line.
        let lines = |mut v: Value| {
            for k in v.as_array_mut().unwrap() {
                k["line"] = k["source"]["line"].clone();
                k.as_object_mut().unwrap().remove("source");
            }
            v
        };
        let follows = |v: &Value| lines(comp(v, "shop")["rules"].as_array().unwrap().iter().find(|r| r["ref"] == "shop/hold").unwrap()["conventions"].clone());
        // The rule itself.
        let v = run(&root, Scope::Rule("shop/hold".into()));
        assert_eq!(v["scope"], json!({ "by": "rule", "component": "shop", "rule": "shop/hold", "base": null, "files": [] }));
        assert_eq!(ids(&v), ["shop"]);
        assert_eq!(comp(&v, "shop")["rules"].as_array().unwrap().len(), 1);
        assert_eq!(follows(&v), json!([convention]));
        let refund = |v: &Value| comp(v, "shop")["rules"].as_array().unwrap().iter().find(|r| r["ref"] == "shop/refund").map(|r| lines(r["conventions"].clone()));
        // Its component, and a file that implements it: the rule that does not rest on the decision follows nothing.
        for v in [run(&root, Scope::Component("shop".into())), run(&root, paths(&["src/hold.rs"]))] {
            assert_eq!(follows(&v), json!([convention]));
            assert_eq!(refund(&v), Some(json!([])));
        }
        // The component that owns the convention lists it with the rules it is checked on.
        let v = run(&root, Scope::Component("style".into()));
        let mut owned = convention.clone();
        owned["subjects"] = json!([{ "ref": "shop/hold", "title": "Hold", "state": "not-verified" }]);
        assert_eq!(lines(comp(&v, "style")["conventions"].clone()), json!([owned]));
        // A change to a test of the rule reopens the convention's check on it.
        let v = run(&root, paths(&["tests/hold_test.rs"]));
        let reopens: Vec<Value> = comp(&v, "style")["reopens"].as_array().unwrap().iter().map(|r| json!([r["subject"], r["rules"]])).collect();
        assert_eq!(reopens, [json!(["style/tests-of-a-held-payment-give-the-time[lint]@shop/hold", ["style/tests-of-a-held-payment-give-the-time", "shop/hold"]])]);
        assert!(text(&v).contains("\"Tests of a held payment give the time\" [lint] on shop/hold would run again (not verified today)"), "{}", text(&v));
        // An unknown rule is an error.
        let (model, names) = specs(&root);
        let cx = verify::context(&model, &root).unwrap();
        assert!(context(&model, &root, &names, &cx, &Scope::Rule("shop/nope".into())).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The context asks only the components in scope what
    /// reopens; the reference reads every file and asks every component. Same JSON, for every file,
    /// folder, component and a branch's changes, with runs passed, stale and never run.
    #[test]
    fn the_scoped_context_is_the_full_one() {
        let root = verify::tests::monorepo("context-full-mono");
        std::fs::write(root.join("specs/probata.toml"), "[runner.unit]\npath = \"tools/unit\"\n").unwrap();
        std::fs::create_dir_all(root.join("tools")).unwrap();
        std::fs::write(root.join("tools/unit"), "#!/bin/sh\n").unwrap();
        verify::tests::stage(&root, &["add", "-A"]);
        let ws = verify::tests::monorepo_model(&root);
        pass(&ws.model, &root, "pay/charge");
        std::fs::write(root.join("tests/tight_test.rs"), concat!("//", "spec:pay/charge\nfn changed() {}\n")).unwrap();
        pass(&ws.model, &root, "shop/hold");
        let (scoped, full) = (verify::context(&ws.model, &root).unwrap(), verify::context_from_report(&ws.model, &root).unwrap());
        scoped.memoize_hashes();
        full.memoize_hashes();
        let mut scopes: Vec<Scope> = full.files.iter().map(|f| paths(&[f])).collect();
        scopes.extend(["src/", "tests/", "tools/", "specs/"].map(|d| paths(&[d])));
        scopes.extend(ws.model.components.keys().map(|c| Scope::Component(c.clone())));
        let changed = ["src/shop/a000.rs", "tests/hold_test.rs", "tests/order_test.rs", "tools/unit", "gone.rs"];
        scopes.push(Scope::Changed { base: "main".into(), files: changed.map(String::from).to_vec() });
        for s in &scopes {
            let a = context(&ws.model, &root, &ws.files, &scoped, s).unwrap();
            let b = build(&ws.model, &root, &ws.files, &full, s, false).unwrap();
            assert_eq!(a, b, "{s:?}");
        }
        // The comparison covers something: runs of rules and events, passed and stale.
        let v = context(&ws.model, &root, &ws.files, &scoped, &Scope::Changed { base: "main".into(), files: changed.map(String::from).to_vec() }).unwrap();
        let runs: BTreeSet<(String, String)> = v["components"].as_array().unwrap().iter()
            .flat_map(|c| c["reopens"].as_array().unwrap().iter().map(|r| (r["subject"].as_str().unwrap().to_string(), r["state"].as_str().unwrap().to_string())))
            .collect();
        assert!(runs.contains(&("shop/hold[unit]".into(), "passed".into())), "{runs:?}");
        assert!(runs.contains(&("pay/charge[unit]".into(), "stale".into())), "{runs:?}");
        assert!(runs.contains(&("shop/Order/pay[unit]".into(), "not-verified".into())), "{runs:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_text_puts_titles_first() {
        let root = repo("text");
        let t = text(&run(&root, paths(&["src/hold.rs", "docs/notes.txt"])));
        let expected = "\
shop
  Hold
    unit · hold_test.rs · not verified — unit test missing
    when: a buyer pays
    then: the payment is held until the buyer confirms
    rests on: \"hold-payments\"
  Refund
    unit · no evidence · not verified — unit untested missing
    when: a buyer asks for a refund
    then: it is paid within 48 hours
  depends on pay: Charge the card once
  rests on shop/hold-payments (accepted): Hold the payment until the buyer confirms
  if you change src/hold.rs:
    \"Hold\" [unit] would run again (not verified today)

docs/notes.txt: no spec covers this file
";
        assert_eq!(t, expected);
        let _ = std::fs::remove_dir_all(&root);
    }
}
