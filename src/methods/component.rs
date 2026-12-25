// implements: verification
//! The state of a component and the results of its tests at it. One rule says what a change
//! reopens: a component is its rules, how its methods run, the code marked as implementing it or
//! one of its rules, and its tests, and a change to any of them reopens every test of it.
use super::*;
use crate::ledger::lines;
use crate::ledger::local::Record;

pub(crate) struct ComponentState {
    /// Where the results of its tests are recorded.
    pub fp: String,
    /// The same without the contracts of the components it depends on and the global files: what the review of a parent
    /// rule in a component that depends on this one rests on.
    pub own: String,
    pub inputs: Arc<Vec<ledger::Input>>,
    pub files: Arc<BTreeSet<String>>,
    /// Why its tests cannot run.
    pub problem: Option<String>,
    checks: BTreeMap<String, Test>,
}

/// A test of a component, as earlier versions fingerprinted it.
struct Test {
    reference: String,
    method: String,
    path: PathBuf,
    meaning: String,
    files: BTreeSet<String>,
}

/// Where earlier versions recorded a test, and where a judgment of a unit is recorded.
pub(super) fn path(cx: &Context, c: &Component, unit: &str, method: &str) -> PathBuf {
    ledger::address(&cx.root, &format!("{}/methods/{unit}/{method}.json", c.id))
}

/// The files marked as implementing the component or one of its rules.
fn code(cx: &Context, c: &Component) -> BTreeSet<String> {
    let below = format!("{}/", c.id);
    let of_rules = cx.direct.range(below.clone()..).take_while(|(reference, _)| reference.starts_with(&below));
    cx.direct.get(&c.id).into_iter().chain(of_rules.map(|(_, files)| files)).flatten().cloned().collect()
}

impl ComponentState {
    pub fn of(cx: &Context, c: &Component) -> ComponentState {
        let mut inputs = Inputs::default();
        let mut problem = None;
        let mut checks = BTreeMap::new();
        let mut tests = BTreeSet::new();
        for reference in verify::units_of(c) {
            let unit = reference[c.id.len() + 1..].to_string();
            let (meaning, runnable) = match verify::find_rule(cx.model, &reference) {
                Some(r) => match meaning_with_assets(cx, c, r) {
                    Ok(m) => (m.digest, m.gone.is_none() && r.applies_to.is_none()),
                    Err(why) => {
                        problem.get_or_insert(why);
                        continue;
                    }
                },
                None => match verify::find_event(cx.model, &reference) {
                    Some((_, machine, event)) => (verify::event_hash(machine, event), true),
                    None => continue,
                },
            };
            inputs.add("meaning", reference.clone(), meaning.clone());
            for (method, locations) in cx.method_links.get(&reference).into_iter().flatten() {
                let files: BTreeSet<String> = locations.iter().filter_map(|l| l.rsplit_once(':')).map(|(file, _)| file.to_string()).collect();
                let mut digests: Vec<String> = files.iter().map(|f| cx.file_hash(f)).collect();
                digests.sort();
                let id = format!("{reference}[{method}]");
                inputs.add("check", id.clone(), digest(json!([meaning, method, digests])));
                tests.extend(files.iter().cloned());
                if runnable && method != "manual" && cx.model.runners.contains_key(method) && !cx.model.judged.contains_key(method) {
                    let path = path(cx, c, &unit, method);
                    checks.insert(id, Test { reference: reference.clone(), method: method.clone(), path, meaning: meaning.clone(), files });
                }
            }
        }
        let mut files = BTreeSet::new();
        let mut hash = |inputs: &mut Inputs, problem: &mut Option<String>, method: Option<&str>, role: &str, f: &str| {
            let h = cx.file_hash(f);
            if let Some(method) = method.filter(|_| h == MISSING) {
                problem.get_or_insert_with(|| format!("runner {method}: missing or unreadable input {f}"));
            }
            inputs.add(role, f, h);
            if role != "contract" {
                files.insert(f.to_string());
            }
        };
        let methods: BTreeSet<&str> = checks.values().map(|t| t.method.as_str()).collect();
        let any = methods.first().copied();
        for f in &tests {
            hash(&mut inputs, &mut problem, any, "test", f);
        }
        for f in &code(cx, c) {
            hash(&mut inputs, &mut problem, any, "implementation", f);
        }
        for &method in &methods {
            match plan_of(cx, method, &cx.model.runners[method]) {
                Ok(plan) => {
                    inputs.add("method", method, plan.digest.clone());
                    for (role, f) in &plan.roles {
                        hash(&mut inputs, &mut problem, Some(method), role, f);
                    }
                }
                Err(why) => {
                    problem.get_or_insert(why);
                }
            }
        }
        if let Some(method) = any {
            for (dep, b) in contracts(cx, c) {
                inputs.add("boundary", format!("{dep}/{}", b.id), digest(crate::rules::props_json(&b.props)));
                let Some(path) = crate::boundaries::contract(b) else { continue };
                if !cx.counts(&path) {
                    problem.get_or_insert_with(|| format!("runner {method}: contract `{path}` of boundary `{dep}/{}` is not a file that counts", b.id));
                }
                hash(&mut inputs, &mut problem, Some(method), "contract", &path);
            }
        }
        ComponentState { fp: inputs.state(true), own: inputs.state(false), inputs: Arc::new(inputs.list()), files: Arc::new(files), problem, checks }
    }

    /// Whether an earlier version recorded a pass of every test as it is now.
    fn passed_before(&self, cx: &Context, c: &Component) -> Result<bool, String> {
        for test in self.checks.values() {
            let entry = read_entry(cx, &test.path)?;
            if entry.entries.is_empty() || state(&entry, &test.inputs(cx, c)?.fingerprint()) != "valid" {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

impl Test {
    /// What its fingerprint rested on in earlier versions: the tests and code of its own rule.
    fn inputs(&self, cx: &Context, c: &Component) -> Result<Inputs, String> {
        let mut inputs = Inputs::default();
        for f in &self.files {
            inputs.add("test", f.clone(), cx.file_hash(f));
        }
        for f in code_read(cx, c, &self.reference) {
            let h = cx.file_hash(&f);
            inputs.add("implementation", f, h);
        }
        let plan = plan_of(cx, &self.method, &cx.model.runners[&self.method])?;
        for (role, f) in &plan.roles {
            inputs.add(role, f.clone(), cx.file_hash(f));
        }
        for (dep, b) in contracts(cx, c) {
            inputs.add("boundary", format!("{dep}/{}", b.id), digest(crate::rules::props_json(&b.props)));
            if let Some(path) = crate::boundaries::contract(b) {
                let h = cx.file_hash(&path);
                inputs.add("contract", path, h);
            }
        }
        inputs.add("meaning", "rule", self.meaning.clone());
        inputs.add("method", self.method.clone(), plan.digest.clone());
        Ok(inputs)
    }
}

/// How a test stands at the state of its component.
pub(super) struct Standing {
    pub state: &'static str,
    /// What changed since the last result, when it is stale.
    pub changed: Vec<String>,
    /// The fingerprint an earlier version recorded the result at, when that is what counts.
    pub carried: Option<String>,
}

fn verdict_state(verdict: &str) -> &'static str {
    match verdict {
        "met" => "valid",
        "unmet" => "unmet",
        _ => "incomplete",
    }
}

/// The state of the test `id` of `c`. The ledger says it for the whole component; until it does, the
/// results of this clone say it for each test, and then what an earlier version recorded. Once the
/// component has a state in the ledger, what was recorded before counts only for the whole component.
pub(super) fn standing(cx: &Context, c: &Component, id: &str) -> Result<Standing, String> {
    let now = cx.component_state(c);
    let store = cx.ledger()?;
    let settled = lines::states(store, &c.id)?;
    let at = |state| Ok(Standing { state, changed: vec![], carried: None });
    if settled.contains(&now.fp) {
        return at("valid");
    }
    let local = store.local()?;
    if let Some(record) = local.log(&c.id, &now.fp)?.get(id).filter(|r| !r.shared) {
        return at(verdict_state(&record.verdict));
    }
    let Some(test) = now.checks.get(id) else { return at("missing") };
    let before = read_entry(cx, &test.path)?;
    if !before.entries.is_empty() {
        let fingerprint = test.inputs(cx, c)?.fingerprint();
        let verdict = state(&before, &fingerprint);
        if verdict != "stale" && (verdict != "valid" || settled.is_empty() || now.passed_before(cx, c)?) {
            return Ok(Standing { state: verdict, changed: vec![], carried: Some(fingerprint) });
        }
    }
    let last = local.rested(&c.id);
    if settled.is_empty() && before.entries.is_empty() && last.as_ref().is_none_or(|l| l.fingerprint == now.fp) {
        return at("missing");
    }
    let mut changed = match (&last, before.entries.first()) {
        (Some(last), _) => ledger::component_changes(&last.inputs, &now.inputs),
        (None, Some(newest)) if !newest.inputs.is_empty() => ledger::changes(&newest.inputs, &test.inputs(cx, c)?.list()),
        _ => vec![],
    };
    if changed.is_empty() {
        changed.push(UNKNOWN.into());
    }
    Ok(Standing { state: "stale", changed, carried: None })
}

fn component_of<'a>(cx: &Context<'a>, check: &Check) -> &'a Component {
    &cx.model.components[check.rule.split('/').next().unwrap_or_default()]
}

/// The result of a test at the state of its component, with the evidence this clone has of it.
pub(super) fn recorded(cx: &Context, check: &Check) -> Result<Option<Judgement>, String> {
    let c = component_of(cx, check);
    let Standing { state, carried, .. } = standing(cx, c, &check.id)?;
    let verdict = match state {
        "valid" => "met",
        "unmet" | "incomplete" => state,
        _ => return Ok(None),
    };
    let mut evidence = cx.ledger()?.local()?.log(&c.id, &check.fp)?.remove(&check.id).filter(|r| r.verdict == verdict).map(|r| r.evidence).unwrap_or_default();
    if let Some(old) = &carried {
        evidence = read_entry(cx, &check.path)?.entries.into_iter().find(|j| j.fingerprint == *old).map(|j| j.evidence).unwrap_or_default();
    }
    Ok(Some(Judgement { fingerprint: check.fp.clone(), verdict: verdict.into(), evidence, inputs: vec![], model: None }))
}

/// Keeps the result of a test in this clone. One that is not a pass takes the state out of the
/// ledger, so no clone takes the component as passed; the other tests keep their pass here.
pub(super) fn record(cx: &Context, check: &Check, verdict: &str, evidence: Vec<String>) -> Result<(), String> {
    let c = component_of(cx, check);
    let store = cx.ledger()?;
    let local = store.local()?;
    let log = local.log(&c.id, &check.fp)?;
    if log.is_empty() {
        local.rest(&c.id, &check.fp, &check.fingerprint_inputs)?;
    }
    let mut records = vec![];
    if verdict != "met" {
        if lines::states(store, &c.id)?.contains(&check.fp) {
            records.extend(cx.component_state(c).checks.keys().filter(|id| **id != check.id).map(|id| Record {
                check: id.clone(),
                verdict: "met".into(),
                evidence: log.get(id).filter(|r| r.verdict == "met").map(|r| r.evidence.clone()).unwrap_or_default(),
                shared: false,
            }));
            lines::remove(store, &c.id, &check.fp)?;
        }
        take_back(cx, c, check, verdict)?;
    }
    records.push(Record { check: check.id.clone(), verdict: verdict.into(), evidence, shared: false });
    local.append(&c.id, &check.fp, &records)
}

/// Changes the result an earlier version recorded of the test as it is now, which would count as a
/// pass in another clone.
fn take_back(cx: &Context, c: &Component, check: &Check, verdict: &str) -> Result<(), String> {
    let mut entry = read_entry(cx, &check.path)?;
    let Some(test) = cx.component_state(c).checks.get(&check.id).filter(|_| !entry.entries.is_empty()) else { return Ok(()) };
    let fingerprint = test.inputs(cx, c)?.fingerprint();
    let Some(j) = entry.entries.iter_mut().find(|j| j.fingerprint == fingerprint) else { return Ok(()) };
    j.verdict = verdict.into();
    ledger::write_entry_in(cx.ledger()?, &check.path, &entry)
}

/// Writes the line of a component whose tests all pass, and returns how many states it holds. `main` is
/// its state on the default branch, asked for when the line has no room.
pub(super) fn settle(cx: &Context, c: &Component, main: Option<&str>) -> Result<usize, String> {
    let store = cx.ledger()?;
    let now = cx.component_state(c);
    let held = lines::add(store, &c.id, &now.fp, main)?;
    let local = store.local()?;
    local.rest(&c.id, &now.fp, &now.inputs)?;
    local.share(&c.id, &now.fp)?;
    Ok(held)
}

/// Whether the remote's ledger holds the result of a test.
pub(super) fn shared(files: &BTreeMap<String, String>, check: &Check) -> bool {
    let component = check.rule.split('/').next().unwrap_or_default();
    lines::holds(files, component, &check.fp) || check.carried.as_ref().is_some_and(|old| ledger::holds(files, &check.path, old))
}

/// Where versions before 0.10 recorded each test of `components`, and at which fingerprint.
#[cfg(test)]
pub(crate) fn before(cx: &Context, components: &[&str]) -> Vec<(PathBuf, String)> {
    components.iter().flat_map(|id| {
        let c = &cx.model.components[*id];
        cx.component_state(c).checks.values().map(|t| (t.path.clone(), t.inputs(cx, c).unwrap().fingerprint())).collect::<Vec<_>>()
    }).collect()
}
