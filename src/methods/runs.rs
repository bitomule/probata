// implements: verification
//! The runs that prove the rules with a test: the complete one, at the content of the project, and one apart
//! for each runner that declares `inputs`, at the files it rests on. A test has no result of its own: its
//! rule holds while the run it is part of is green.
use super::*;
use crate::ledger::local::Outcome;

/// What says a run is in the lists: the kind of its item, and the subject of the complete one.
pub(crate) const RUN: &str = "run";
pub(crate) const COMPLETE: &str = "complete";
/// The state of a test whose run has not passed. Its run is listed, never the test.
pub(crate) const WAITING: &str = "waiting";

/// Runner → the files of the tests it runs.
pub(crate) type Tests = BTreeMap<String, BTreeSet<String>>;

pub(crate) struct Run {
    /// The runner of a run apart; none for the complete run.
    pub runner: Option<String>,
    /// What it passes at.
    pub content: String,
    /// What the content of a run apart rests on.
    pub inputs: Arc<Vec<ledger::Input>>,
    /// The files and the patterns a run apart rests on.
    pub files: BTreeSet<String>,
    pub patterns: Vec<String>,
    pub state: &'static str,
    pub changed: Vec<String>,
    /// What the last run at this content gave in this clone.
    pub outcome: Option<Outcome>,
}

/// Whether the tests of a runner are left out of the complete run.
pub(crate) fn is_apart(d: &RunnerDecl) -> bool {
    d.settings.iter().any(|p| p.name == "inputs")
}

/// The tests that a runner of the project runs, those of `keep` among the components.
pub(crate) fn tests_of(cx: &Context, keep: impl Fn(&str) -> bool) -> Tests {
    let mut out = Tests::new();
    for (reference, methods) in cx.method_links.iter().filter(|(reference, _)| keep(reference.split('/').next().unwrap_or_default())) {
        // The checks of a convention are on the rules that follow it.
        if verify::find_rule(cx.model, reference).is_some_and(crate::conventions::is_convention) {
            continue;
        }
        for (method, locations) in methods.iter().filter(|(m, _)| is_run(cx.model, m)) {
            out.entry(method.clone()).or_default().extend(locations.iter().filter_map(|l| l.rsplit_once(':')).map(|(file, _)| file.to_string()));
        }
    }
    for (c, r) in crate::conventions::all(cx.model).into_iter().filter(|(c, _)| keep(&c.id)) {
        let methods: Vec<&str> = r.methods().into_iter().flatten().filter(|m| is_run(cx.model, m)).collect();
        if methods.is_empty() {
            continue;
        }
        for (_, tests, code) in convention_files(cx, c, r) {
            if tests.is_empty() && code.is_empty() {
                continue;
            }
            for method in &methods {
                out.entry(method.to_string()).or_default().extend(tests.iter().map(|(f, _)| f.clone()));
            }
        }
    }
    out
}

/// Whether the project runs the tests of `method`.
pub(crate) fn is_run(model: &Model, method: &str) -> bool {
    model.runners.contains_key(method) && !model.judged.contains_key(method)
}

impl Run {
    fn complete(cx: &Context) -> Result<Run, String> {
        let content = cx.content()?;
        Run { runner: None, content, inputs: Arc::default(), files: BTreeSet::new(), patterns: vec![], state: "missing", changed: vec![], outcome: None }.with_state(cx)
    }

    fn apart(cx: &Context, name: &str, d: &RunnerDecl, tests: &BTreeSet<String>) -> Result<Run, String> {
        let plan = plan_of(cx, name, d)?;
        let config = json!([PROTOCOL, d.path, cx.model.packages.get(name).map(|p| &p.uses), crate::rules::props_json(&d.settings)]);
        let mut inputs = Inputs::default();
        inputs.add("method", name, digest(config));
        let mut files = BTreeSet::new();
        for (role, f) in plan.roles.iter().map(|(role, f)| (*role, f)).chain(tests.iter().map(|f| ("test", f))) {
            let h = cx.file_hash(f);
            if h == MISSING {
                return Err(format!("runner {name}: missing or unreadable input {f}"));
            }
            inputs.add(role, f.clone(), h);
            files.insert(f.clone());
        }
        let patterns = settings(d)?.1.into_iter().chain(cx.model.global.iter().cloned()).collect();
        Run { runner: Some(name.into()), content: inputs.fingerprint(), inputs: Arc::new(inputs.list()), files, patterns, state: "missing", changed: vec![], outcome: None }.with_state(cx)
    }

    /// The ledger file a clone keeps what the last pass of a run apart rested on under.
    fn key(&self) -> String {
        format!("_runs/{}", self.name())
    }

    /// The name of the run: its runner, or `complete`.
    pub fn name(&self) -> &str {
        self.runner.as_deref().unwrap_or(COMPLETE)
    }

    fn with_state(mut self, cx: &Context) -> Result<Run, String> {
        let store = cx.ledger()?;
        let local = store.local()?;
        let runner = self.runner.as_deref();
        self.outcome = local.outcome(runner, &self.content);
        if ledger::runs::passed(store, runner, &self.content)? {
            self.state = "valid";
            // A red run of before this one, or one of some of its tests.
            self.outcome = self.outcome.filter(Outcome::green);
            return Ok(self);
        }
        if self.outcome.as_ref().is_some_and(Outcome::red) {
            self.state = "unmet";
            return Ok(self);
        }
        if runner.is_some() {
            if let Some(rested) = local.rested(&self.key()) {
                self.state = "stale";
                self.changed = ledger::changes(&rested.inputs, &self.inputs);
            } else if ledger::runs::known(store, self.name())? {
                self.state = "stale";
            }
            if self.state == "stale" && self.changed.is_empty() {
                self.changed = vec![UNKNOWN.into()];
            }
        }
        Ok(self)
    }

    /// The tests that failed in this clone at this content.
    pub fn failed(&self) -> Vec<String> {
        let Some(outcome) = &self.outcome else { return vec![] };
        let row = |id: &str, detail: &str| match detail.lines().next().unwrap_or_default().trim() {
            "" => id.to_string(),
            why => format!("{id}: {why}"),
        };
        let cited = outcome.checks.iter().filter(|(_, t)| !t.passed).map(|(id, t)| row(id, &t.detail));
        cited.chain(outcome.failed.iter().map(|u| row(&u.id, &u.detail))).collect()
    }

    pub fn item(&self) -> Item {
        Item {
            method: self.runner.clone(),
            kind: RUN,
            subject: self.name().into(),
            state: self.state,
            read: self.failed().into_iter().map(|t| format!("failed {t}")).collect(),
            changed: self.changed.clone(),
            on: None,
        }
    }

    /// Records in this clone that the run passed, and in the ledger.
    pub fn pass(&self, cx: &Context) -> Result<(), String> {
        let store = cx.ledger()?;
        ledger::runs::add(store, self.runner.as_deref(), &self.content)?;
        if self.runner.is_some() {
            store.local()?.rest(&self.key(), &self.content, &self.inputs)?;
        }
        Ok(())
    }

    /// Takes out what the run gave before: one that starts over is not passed until it ends.
    pub fn forget(&self, cx: &Context) -> Result<(), String> {
        let store = cx.ledger()?;
        ledger::runs::remove(store, self.runner.as_deref(), &self.content)?;
        store.local()?.forget(self.runner.as_deref(), &self.content)
    }
}

/// The id of the check an item is of, as the protocol names it.
fn check_id(item: &Item) -> String {
    let id = format!("{}[{}]", item.subject, item.method.as_deref().unwrap_or_default());
    item.on.as_ref().map_or_else(|| id.clone(), |on| format!("{id}@{on}"))
}

pub(crate) struct Runs(pub Vec<Run>);

impl Runs {
    /// The runs of a project whose runners run `tests`: the complete one first, then those apart by name.
    pub fn of(cx: &Context, tests: &Tests) -> Result<Runs, String> {
        if let Some(pattern) = cx.model.global.iter().find(|p| crate::coverage::matching(p, &cx.files).next().is_none()) {
            return Err(format!("global file `{pattern}` matches no file"));
        }
        let (apart, together): (Vec<_>, Vec<_>) = tests.iter().partition(|(name, _)| is_apart(&cx.model.runners[*name]));
        for (name, _) in &together {
            plan_of(cx, name, &cx.model.runners[*name])?;
        }
        let mut runs = if together.is_empty() { vec![] } else { vec![Run::complete(cx)?] };
        for (name, tests) in apart {
            runs.push(Run::apart(cx, name, &cx.model.runners[name], tests)?);
        }
        Ok(Runs(runs))
    }

    /// The run the tests of `method` are part of.
    pub fn of_method(&self, method: &str) -> Option<&Run> {
        self.0.iter().find(|r| r.runner.as_deref() == Some(method)).or_else(|| self.0.iter().find(|r| r.runner.is_none()))
    }

    /// The items with each test that waits as its run left it: gone when the run is green, unmet when the
    /// test failed.
    pub fn applied(&self, items: Vec<Item>) -> Vec<Item> {
        items.into_iter().filter_map(|mut item| {
            if item.state != WAITING {
                return Some(item);
            }
            let Some(run) = self.of_method(item.method.as_deref().unwrap_or_default()) else { return Some(item) };
            if run.state == "valid" {
                return None;
            }
            if let Some(tested) = run.outcome.as_ref().and_then(|o| o.checks.get(&check_id(&item))).filter(|t| !t.passed) {
                item.state = "unmet";
                item.read.extend(tested.detail.lines().next().filter(|l| !l.trim().is_empty()).map(|l| format!("failed: {}", l.trim())));
            }
            Some(item)
        }).collect()
    }

    /// What validate lists: the runs that are not green, then `items` without the tests that wait for one.
    pub fn listed(&self, items: Vec<Item>) -> Vec<Item> {
        let pending = self.0.iter().filter(|r| r.state != "valid").map(Run::item);
        pending.chain(self.applied(items).into_iter().filter(|i| i.state != WAITING)).collect()
    }

    /// What a test that waits for its run says.
    pub fn wait(&self, method: &str) -> String {
        const NAMED: usize = 5;
        let Some(run) = self.of_method(method) else { return "waits for its run".into() };
        let what = match &run.runner {
            Some(name) => format!("waits for the run of {name}"),
            None => "waits for the complete run".into(),
        };
        let Some(outcome) = &run.outcome else { return what };
        let failed: Vec<&String> = outcome.checks.iter().filter(|(_, t)| !t.passed).map(|(id, _)| id).chain(outcome.failed.iter().map(|u| &u.id)).collect();
        if failed.is_empty() {
            return what;
        }
        let more = failed.len().saturating_sub(NAMED);
        let named = failed.iter().take(NAMED).map(|f| f.as_str()).collect::<Vec<_>>().join(", ");
        format!("{what}, where {named}{} failed", if more > 0 { format!(" and {more} more") } else { String::new() })
    }
}

/// Records that every run of the project passed.
#[cfg(test)]
pub(crate) fn pass_all(cx: &Context) {
    cx.runs().unwrap().0.iter().for_each(|run| run.pass(cx).unwrap());
    save(cx).unwrap();
}

/// The digest of how the tests of the complete run are run, with the global files.
pub(crate) fn how(cx: &Context) -> Result<String, String> {
    let hashed = |f: &String| json!([f, cx.file_hash(f)]);
    let global: BTreeSet<&String> = cx.model.global.iter().flat_map(|p| crate::coverage::matching(p, &cx.files)).collect();
    let mut all = vec![json!([cx.model.global, global.into_iter().map(hashed).collect::<Vec<_>>()])];
    for (name, d) in cx.model.runners.iter().filter(|(_, d)| !is_apart(d)) {
        let plan = plan_of(cx, name, d)?;
        let package: Vec<_> = cx.model.packages.get(name).into_iter().flat_map(|p| p.files()).map(hashed).collect();
        all.push(json!([name, d.path, crate::rules::props_json(&d.settings), plan.roles.iter().map(|(_, f)| hashed(f)).collect::<Vec<_>>(), package]));
    }
    Ok(digest(json!(all)))
}
