//! Change marks: the specs read over a baseline. With `--against <git-rev>`, `view` and `graph`
//! read the specs at that revision (with `git ls-tree` and `git show`, never checking anything
//! out) and mark every component, rule, part, event and decision as `new`, `changed`, `removed`
//! or `unchanged` against it. A `changed` item carries `was`: the previous value of exactly the
//! fields that changed. Items are compared by meaning, never by layout: moving a rule, reformatting
//! it or editing a comment changes nothing. Removed items are kept, with their old content, so a
//! client draws a change to the specs as marked sheets.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::model::{Component, Decision, Machine, Model, Rule};
use crate::verify::Context;

pub type Fields = Map<String, Value>;

fn git(args: &[&str], input: Option<&[u8]>) -> Result<Vec<u8>, String> {
    use std::io::Write as _;
    let mut child = Command::new("git")
        .args(args)
        .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if let Some(bytes) = input {
        // Written from another thread, so a large answer never blocks on a full pipe.
        let mut stdin = child.stdin.take().unwrap();
        let bytes = bytes.to_vec();
        std::thread::spawn(move || {
            let _ = stdin.write_all(&bytes);
        });
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!("`git {}` failed: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(out.stdout)
}

/// The `.probata` files under `paths` at `rev`, with their text, named as the working tree's files
/// are (relative to the current directory), skipping the folders `check` skips. Three `git` calls
/// whatever the number of files: the revision, the file list, and every file's text in one batch.
pub fn sources_at(rev: &str, paths: &[PathBuf]) -> Result<Vec<(String, String)>, String> {
    let commit = git(&["rev-parse", "--verify", "--quiet", &format!("{rev}^{{commit}}")], None).map_err(|_| format!("`{rev}` is not a revision git knows"))?;
    let commit = String::from_utf8_lossy(&commit).trim().to_string();
    let prefix = String::from_utf8_lossy(&git(&["rev-parse", "--show-prefix"], None)?).trim().to_string();
    let mut args: Vec<String> = ["ls-tree", "-r", "-z", "--full-name", "--name-only", &commit, "--"].map(String::from).to_vec();
    args.extend(paths.iter().map(|p| p.display().to_string()));
    let listed = git(&args.iter().map(String::as_str).collect::<Vec<_>>(), None)?;
    let mut names: BTreeSet<String> = BTreeSet::new();
    for name in String::from_utf8_lossy(&listed).split('\0').filter(|n| n.ends_with(".probata")) {
        let skipped = Path::new(name).parent().into_iter().flat_map(|d| d.components()).any(|c| {
            let s = c.as_os_str().to_string_lossy();
            s.starts_with('.') || s == "target" || s == "node_modules"
        });
        if !skipped {
            names.insert(name.to_string());
        }
    }
    let request: String = names.iter().map(|n| format!("{commit}:{n}\n")).collect();
    let out = git(&["cat-file", "--batch"], Some(request.as_bytes()))?;
    let texts = split_batch(&out)?;
    Ok(names
        .into_iter()
        .zip(texts)
        .map(|(n, t)| (n.strip_prefix(&prefix).map(str::to_string).unwrap_or(n), t))
        .collect())
}

/// The objects of `git cat-file --batch`: `<sha> <type> <size>\n<bytes>\n` each.
fn split_batch(mut out: &[u8]) -> Result<Vec<String>, String> {
    let mut texts = vec![];
    while !out.is_empty() {
        let nl = out.iter().position(|b| *b == b'\n').ok_or("git cat-file: a header without its end")?;
        let header = String::from_utf8_lossy(&out[..nl]).to_string();
        let size: usize = header.rsplit(' ').next().and_then(|x| x.parse().ok()).ok_or_else(|| format!("git cat-file: `{header}`"))?;
        let body = out.get(nl + 1..nl + 1 + size).ok_or("git cat-file: a short object")?;
        texts.push(String::from_utf8_lossy(body).into_owned());
        out = out.get(nl + 2 + size..).unwrap_or(&[]);
    }
    Ok(texts)
}

/// The model at the baseline, with the revision it was read at.
pub struct Baseline {
    pub rev: String,
    pub model: Model,
    /// How many errors the baseline's specs have: they are compared as far as they can be read.
    pub errors: usize,
}

impl Baseline {
    /// A baseline from spec files a caller already holds (a library, an editor): no git, no disk.
    pub fn from_sources(rev: &str, sources: &[(String, String)]) -> Baseline {
        let (model, diags) = crate::analyze(sources);
        let errors = diags.iter().filter(|d| d.severity == crate::diag::Severity::Error).count();
        Baseline { rev: rev.to_string(), model, errors }
    }
}

/// The baseline at a git revision: the CLI's edge, where git is read.
pub fn baseline(rev: &str, paths: &[PathBuf]) -> Result<Baseline, String> {
    Ok(Baseline::from_sources(rev, &sources_at(rev, paths)?))
}

// ---------- meanings ----------

/// An item's meaning as fields: its model without source locations and without its ID.
pub fn meaning<T: Serialize>(x: &T) -> Fields {
    fn strip(v: &mut Value) {
        match v {
            Value::Object(m) => {
                m.shift_remove("loc");
                m.values_mut().for_each(strip);
            }
            Value::Array(a) => a.iter_mut().for_each(strip),
            _ => {}
        }
    }
    let mut v = serde_json::to_value(x).unwrap_or_default();
    strip(&mut v);
    let mut m = match v {
        Value::Object(m) => m,
        _ => Fields::new(),
    };
    m.shift_remove("id");
    m
}

/// A rule's meaning. `watches` and `rests_on` are left out of the hash when empty; here they are
/// `[]`, so they compare like any list.
pub fn rule_meaning(r: &Rule) -> Fields {
    let mut m = meaning(r);
    for k in ["watches", "rests_on"] {
        m.entry(k).or_insert(json!([]));
    }
    m
}

pub fn decision_meaning(d: &Decision) -> Fields {
    let mut m = Fields::new();
    if d.adr {
        m.insert("adr".into(), json!(true));
        m.insert("supersedes".into(), json!(d.supersedes.as_ref().map(|l| &l.path)));
    }
    m.insert("status".into(), json!(d.status));
    m.insert("says".into(), json!(d.says));
    m.insert("because".into(), json!(d.because));
    m.insert("considered".into(), json!(d.considered));
    m.insert("superseded_by".into(), json!(d.superseded_by.as_ref().map(|l| &l.path)));
    m
}

pub fn component_meaning(c: &Component) -> Fields {
    let mut m = Fields::new();
    m.insert("depends".into(), json!(c.depends.iter().map(|d| &d.component).collect::<Vec<_>>()));
    m.insert("uses".into(), json!(c.uses.iter().map(|d| &d.component).collect::<Vec<_>>()));
    m.insert("owns".into(), json!(c.owns.iter().map(|o| &o.path).collect::<Vec<_>>()));
    m.insert("owns_not".into(), json!(c.owns_not.iter().map(|o| &o.path).collect::<Vec<_>>()));
    m.insert("exempt".into(), json!(c.exempt.iter().map(|e| json!({ "path": e.path, "because": e.because })).collect::<Vec<_>>()));
    m
}

/// An event's meaning: its transitions (sources, target, guard).
pub fn event_meaning(m: &Machine, event: &str) -> Fields {
    let ts: Vec<Value> = m.transitions.iter().filter(|t| t.event == event).map(|t| json!({ "from": t.from, "to": t.to, "guard": t.guard })).collect();
    let mut f = Fields::new();
    f.insert("transitions".into(), json!(ts));
    f
}

/// The parts of a rule a reader sees: its cases, then its examples, by ID with their meaning.
pub fn part_meanings(r: &Rule) -> Vec<(String, &'static str, Fields)> {
    r.cases.iter().map(|c| (c.id.clone(), "case", meaning(c))).chain(r.examples.iter().map(|e| (e.id.clone(), "example", meaning(e)))).collect()
}

// ---------- marks ----------

/// The mark of an item from its meaning before and after: `new`, `removed`, `unchanged`, or
/// `changed` with the previous value of each field that differs (`null` for one it lacked).
pub fn mark(before: Option<&Fields>, after: Option<&Fields>) -> (&'static str, Option<Value>) {
    match (before, after) {
        (None, Some(_)) => ("new", None),
        (Some(_), None) => ("removed", None),
        (None, None) => ("unchanged", None),
        (Some(b), Some(a)) => {
            let mut was = Fields::new();
            let keys: Vec<&String> = a.keys().chain(b.keys().filter(|k| !a.contains_key(*k))).collect();
            for k in keys {
                let (x, y) = (b.get(k).unwrap_or(&Value::Null), a.get(k).unwrap_or(&Value::Null));
                if x != y {
                    was.insert(k.clone(), x.clone());
                }
            }
            if was.is_empty() { ("unchanged", None) } else { ("changed", Some(Value::Object(was))) }
        }
    }
}

/// Writes a mark on a JSON item.
pub fn put(v: &mut Value, (change, was): (&'static str, Option<Value>)) {
    v["change"] = json!(change);
    if let Some(w) = was {
        v["was"] = w;
    }
}

pub fn find_rule<'a>(m: &'a Model, reference: &str) -> Option<(&'a Component, &'a Rule)> {
    let (c, r) = reference.split_once('/')?;
    let comp = m.components.get(c)?;
    comp.rules.iter().find(|x| x.id == r).map(|r| (comp, r))
}

pub fn find_decision<'a>(m: &'a Model, reference: &str) -> Option<(&'a Component, &'a Decision)> {
    let (c, d) = reference.split_once('/')?;
    let comp = m.components.get(c)?;
    comp.decisions.iter().find(|x| x.id == d).map(|d| (comp, d))
}

pub fn find_machine<'a>(m: &'a Model, component: &str, machine: &str) -> Option<&'a Machine> {
    m.components.get(component)?.machines.iter().find(|x| x.id == machine)
}

/// Every rule reference of a model, in model order.
pub fn rule_refs(m: &Model) -> Vec<String> {
    m.components.values().flat_map(|c| c.rules.iter().map(move |r| format!("{}/{}", c.id, r.id))).collect()
}

pub fn decision_refs(m: &Model) -> Vec<String> {
    m.components.values().flat_map(|c| c.decisions.iter().map(move |d| format!("{}/{}", c.id, d.id))).collect()
}

/// Every event of a model: (component, machine, event).
pub fn event_refs(m: &Model) -> Vec<(String, String, String)> {
    let mut out = vec![];
    for c in m.components.values() {
        for mc in &c.machines {
            let mut seen = BTreeSet::new();
            for t in mc.transitions.iter().filter(|t| seen.insert(t.event.clone())) {
                out.push((c.id.clone(), mc.id.clone(), t.event.clone()));
            }
        }
    }
    out
}

pub fn rule_mark(before: &Model, after: &Model, reference: &str) -> (&'static str, Option<Value>) {
    let b = find_rule(before, reference).map(|(_, r)| rule_meaning(r));
    let a = find_rule(after, reference).map(|(_, r)| rule_meaning(r));
    mark(b.as_ref(), a.as_ref())
}

pub fn decision_mark(before: &Model, after: &Model, reference: &str) -> (&'static str, Option<Value>) {
    let b = find_decision(before, reference).map(|(_, d)| decision_meaning(d));
    let a = find_decision(after, reference).map(|(_, d)| decision_meaning(d));
    mark(b.as_ref(), a.as_ref())
}

pub fn component_mark(before: &Model, after: &Model, id: &str) -> (&'static str, Option<Value>) {
    let b = before.components.get(id).map(component_meaning);
    let a = after.components.get(id).map(component_meaning);
    mark(b.as_ref(), a.as_ref())
}

pub fn event_mark(before: &Model, after: &Model, c: &str, m: &str, e: &str) -> (&'static str, Option<Value>) {
    let get = |model: &Model| find_machine(model, c, m).filter(|mc| mc.transitions.iter().any(|t| t.event == e)).map(|mc| event_meaning(mc, e));
    mark(get(before).as_ref(), get(after).as_ref())
}

/// Marks of the parts of one rule, the current ones in order, then the removed ones.
pub fn part_marks(before: Option<&Rule>, after: Option<&Rule>) -> Vec<(String, &'static str, Fields, (&'static str, Option<Value>))> {
    let old = before.map(part_meanings).unwrap_or_default();
    let new = after.map(part_meanings).unwrap_or_default();
    let mut out = vec![];
    for (id, kind, m) in &new {
        let b = old.iter().find(|(i, k, _)| i == id && k == kind).map(|x| &x.2);
        out.push((id.clone(), *kind, m.clone(), mark(b, Some(m))));
    }
    for (id, kind, m) in old {
        if !new.iter().any(|(i, k, _)| *i == id && *k == kind) {
            out.push((id, kind, m, ("removed", None)));
        }
    }
    out
}

// ---------- the summary ----------

/// The top-level `against` object: the revision, how many items of each kind are new, changed,
/// removed or unchanged, and what the change re-opens in validation in the working tree.
pub fn summary(base: &Baseline, after: &Model, cx: Option<&Context>) -> Value {
    let before = &base.model;
    let mut counts = Fields::new();
    for k in ["components", "rules", "parts", "events", "decisions"] {
        counts.insert(k.into(), json!({ "new": 0, "changed": 0, "removed": 0, "unchanged": 0 }));
    }
    let mut count = |kind: &str, change: &str| {
        let e = counts.entry(kind).or_insert_with(|| json!({ "new": 0, "changed": 0, "removed": 0, "unchanged": 0 }));
        e[change] = json!(e[change].as_u64().unwrap_or(0) + 1);
    };
    let union = |a: Vec<String>, b: Vec<String>| {
        let mut seen: std::collections::HashSet<String> = a.iter().cloned().collect();
        let mut v = a;
        v.extend(b.into_iter().filter(|x| seen.insert(x.clone())));
        v
    };
    let comps = union(after.components.keys().cloned().collect(), before.components.keys().cloned().collect());
    for c in &comps {
        count("components", component_mark(before, after, c).0);
    }
    let mut tests: BTreeSet<String> = BTreeSet::new();
    let mut judgements: BTreeSet<(String, &'static str)> = BTreeSet::new();
    let has_adequate = |cx: &Context, r: &str| !cx.tests_citing(r).is_empty();
    for r in union(rule_refs(after), rule_refs(before)) {
        let (change, _) = rule_mark(before, after, &r);
        count("rules", change);
        let (b, a) = (find_rule(before, &r).map(|x| x.1), find_rule(after, &r).map(|x| x.1));
        for (_, _, _, (pc, _)) in part_marks(b, a) {
            count("parts", pc);
        }
        if change == "unchanged" {
            if let (Some(cx),Some(ar)) = (cx,a) {
                if ar.methods().is_some() {
                    let decision_changed = ar.rests_on.iter().any(|l|decision_mark(before,after,&l.path).0 != "unchanged");
                    for (method,locations) in cx.method_links.get(&r).into_iter().flatten() {
                        let settings = |model: &Model| model.runners.get(method).map(|d| {
                            (d.path.clone(),crate::typed::props_json(&d.settings))
                        });
                        let old = settings(before);
                        let new = settings(after);
                        if old == new && !decision_changed { continue; }
                        if new.is_some() {
                            tests.extend(locations.iter().map(|l|l.rsplit_once(':').unwrap().0.to_owned()));
                        }
                        let selection = |runner: Option<(String,Value)>| runner.map(|(p,mut v)| {
                            v.as_object_mut().unwrap().remove("inputs");
                            v.as_object_mut().unwrap().remove("timeout");
                            (p,v)
                        });
                        if decision_changed || selection(old)!=selection(new) {
                            judgements.insert((r.clone(),"adequate"));
                        }
                    }
                }
            }
            continue;
        }
        // Its tests (their fingerprint holds its meaning) and its own judgements.
        if let (Some(cx), Some(ar)) = (cx, a) {
            if ar.methods().is_some() {
                // Method links can share a file across runners. Report each affected file
                // once, and one joint review for the whole rule.
                for (method, locations) in cx.method_links.get(&r).into_iter().flatten() {
                    if cx.model.runners.contains_key(method) {
                        tests.extend(locations.iter().map(|l| l.rsplit_once(':').expect("file:line").0.to_owned()));
                        judgements.insert((r.clone(), "adequate"));
                    }
                }
            } else {
                tests.extend(cx.tests_citing(&r).into_iter().cloned());
                if has_adequate(cx, &r) {
                    judgements.insert((r.clone(), "adequate"));
                }
            }
            if ar.judged.is_some() {
                judgements.insert((r.clone(), "judged"));
            }
        }
    }
    for (c, m, e) in {
        let mut v = event_refs(after);
        let mut seen: std::collections::HashSet<(String, String, String)> = v.iter().cloned().collect();
        v.extend(event_refs(before).into_iter().filter(|x| seen.insert(x.clone())));
        v
    } {
        let (change, _) = event_mark(before, after, &c, &m, &e);
        count("events", change);
        let r = format!("{c}/{m}/{e}");
        if let (Some(cx), "new" | "changed") = (cx, change) {
            let ts = cx.tests_citing(&r);
            if !ts.is_empty() {
                judgements.insert((r.clone(), "adequate"));
            }
            tests.extend(ts.into_iter().cloned());
        }
    }
    let mut resting: std::collections::HashMap<String, Vec<String>> = std::collections::HashMap::new();
    for c in after.components.values() {
        for r in &c.rules {
            for l in &r.rests_on {
                resting.entry(l.path.clone()).or_default().push(format!("{}/{}", c.id, r.id));
            }
        }
    }
    for d in union(decision_refs(after), decision_refs(before)) {
        let (change, _) = decision_mark(before, after, &d);
        count("decisions", change);
        if change == "unchanged" {
            continue;
        }
        // The adequate judgement of a rule reads the decisions it rests on.
        if let Some(cx) = cx {
            for r in resting.get(&d).into_iter().flatten() {
                if has_adequate(cx, r) {
                    judgements.insert((r.clone(), "adequate"));
                }
            }
        }
    }
    json!({
        "rev": base.rev,
        "counts": counts,
        "reopens": {
            "tests": tests,
            "judgements": judgements.iter().map(|(r, k)| json!({ "ref": r, "kind": k })).collect::<Vec<_>>(),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_batch_of_objects_is_split_by_size() {
        let out = b"abc blob 5\nhe\nlo\ndef blob 0\n\nghi blob 2\nok\n";
        assert_eq!(split_batch(out).unwrap(), ["he\nlo", "", "ok"]);
    }

    fn model(src: &str) -> Model {
        let (m, diags) = crate::analyze(&[("x.probata".into(), src.into())]);
        assert!(diags.iter().all(|d| d.severity != crate::diag::Severity::Error), "{diags:?}");
        m
    }

    const BASE: &str = "component x;\n\nrule top {\n  says \"Buyers are protected.\";\n}\n\nrule pay {\n  does \"hold the payment\";\n  because \"trust\";\n  case late {\n    when \"the item is late\";\n  }\n}\n\nrule gone {\n  does \"old\";\n}\n";

    #[test]
    fn marks_compare_by_meaning_and_keep_what_was() {
        let base = model(BASE);
        // Moved, reformatted and commented: nothing changed.
        let moved = model("component x;\n\n# a comment\nrule gone {\n  does \"old\";\n}\n\nrule pay { does \"hold the payment\"; because \"trust\"; case late { when \"the item is late\"; } }\n\nrule top {\n  says \"Buyers are protected.\";\n}\n");
        for r in ["x/top", "x/pay", "x/gone"] {
            assert_eq!(rule_mark(&base, &moved, r), ("unchanged", None), "{r}");
        }
        let head = model("component x;\n\nrule top {\n  says \"Buyers are protected.\";\n}\n\nrule pay {\n  watches \"app/x.rs\";\n  does \"hold the payment until the buyer confirms\";\n  because \"trust\";\n  case late {\n    when \"the item is a week late\";\n  }\n  case lost {\n    when \"the item is lost\";\n  }\n}\n\nrule new-one {\n  does \"new\";\n}\n");
        assert_eq!(rule_mark(&base, &head, "x/top").0, "unchanged");
        assert_eq!(rule_mark(&base, &head, "x/gone").0, "removed");
        assert_eq!(rule_mark(&base, &head, "x/new-one").0, "new");
        let (change, was) = rule_mark(&base, &head, "x/pay");
        assert_eq!(change, "changed");
        // Exactly the fields that changed, with their previous values.
        assert_eq!(
            was.unwrap(),
            json!({ "does": ["hold the payment"], "cases": [{ "id": "late", "trigger": { "kind": "when", "text": "the item is late" }, "outcome": null }], "watches": [] })
        );
        let parts = part_marks(find_rule(&base, "x/pay").map(|x| x.1), find_rule(&head, "x/pay").map(|x| x.1));
        let got: Vec<(String, &str)> = parts.iter().map(|(id, _, _, (c, _))| (id.clone(), *c)).collect();
        assert_eq!(got, [("late".to_string(), "changed"), ("lost".to_string(), "new")]);
        assert_eq!(parts[0].3.1, Some(json!({ "trigger": { "kind": "when", "text": "the item is late" } })));
    }

    #[test]
    fn the_summary_counts_and_says_what_reopens() {
        let base = Baseline { rev: "HEAD".into(), model: model(BASE), errors: 0 };
        let head = model("component x;\n\nrule top {\n  says \"Buyers are protected.\";\n}\n\nrule pay {\n  watches \"app/y.rs\";\n  does \"hold the payment\";\n  because \"trust\";\n  case late {\n    when \"the item is late\";\n  }\n}\n");
        let s = summary(&base, &head, None);
        assert_eq!(s["rev"], json!("HEAD"));
        assert_eq!(s["counts"]["rules"], json!({ "new": 0, "changed": 1, "removed": 1, "unchanged": 1 }));
        assert_eq!(s["counts"]["parts"], json!({ "new": 0, "changed": 0, "removed": 0, "unchanged": 1 }));
        assert_eq!(s["counts"]["components"], json!({ "new": 0, "changed": 0, "removed": 0, "unchanged": 1 }));
        // Without a repository, nothing says which tests cite it.
        assert_eq!(s["reopens"], json!({ "tests": [], "judgements": [] }));
    }

    #[test]
    fn decisions_and_components_are_marked() {
        let a = "component x;\n\ndecision keep {\n  status accepted;\n  says \"Keep it.\";\n  because \"b\";\n}\n\nrule r {\n  does \"r\";\n  rests on keep;\n}\n";
        let b = a.replace("status accepted;", "status proposed;");
        let (before, after) = (model(&b), model(a));
        assert_eq!(decision_mark(&before, &after, "x/keep"), ("changed", Some(json!({ "status": "proposed" }))));
        let (two, _) = crate::analyze(&[("x.probata".into(), a.into()), ("y.probata".into(), "component y;\n\nowns src/;\n".into())]);
        assert_eq!(component_mark(&after, &two, "y").0, "new");
        assert_eq!(component_mark(&two, &after, "y").0, "removed");
        assert_eq!(component_mark(&after, &two, "x").0, "unchanged");
    }
}
