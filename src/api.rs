// implements: library
//! The operations a program runs over a read workspace. The command line calls these and only
//! parses arguments and prints.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::changes::Baseline;
use crate::diag::{Diagnostic, Severity};
use crate::{Source, Workspace, changes, context, coverage, graph, ledger, limits, lint, methods, rename, snapshot, timing, verify, view};

/// What `validate` does before it lists what is left.
#[derive(Clone, Copy, Default)]
pub enum Validation<'a> {
    /// Runs nothing.
    #[default]
    List,
    /// Runs the pending checks of each method through its runner and records each pass; `all`
    /// runs every check. `component` runs only the checks of that component, and the others stay
    /// as they were. `report` also writes the results for CI to that file.
    Run { all: bool, component: Option<&'a str>, report: Option<&'a Path> },
    /// Records the results of a trusted CI report.
    Import(&'a Path),
}

/// What a validation ran and every item it left not valid.
pub struct Validated {
    pub runs: Vec<verify::FileRun>,
    pub items: Vec<verify::Item>,
    /// The `adequate/` folders of the ledger earlier versions wrote, removed by this run.
    pub retired: Vec<String>,
}

impl Workspace {
    pub fn errors(&self) -> impl Iterator<Item = &Diagnostic> {
        self.diags.iter().filter(|d| d.severity == Severity::Error)
    }

    /// What `check` reports: the diagnostics of the specs and the warnings about methods that run the same.
    pub fn check(&self) -> Vec<Diagnostic> {
        let mut out = self.diags.clone();
        out.extend(lint::check(&self.model));
        out.sort_by(|a, b| (&a.file, a.pos).cmp(&(&b.file, b.pos)));
        out
    }

    /// `check` plus what the files of `root` say: the marks in a form or a place no mark has, and the
    /// size limits of the components. A root whose marks cannot be read adds no limits:
    /// `coverage` and `validate` report them.
    pub fn check_in(&self, root: &Path) -> Vec<Diagnostic> {
        let mut out = self.check();
        if let Ok(survey) = crate::survey::of(root) {
            out.extend(coverage::misplaced(&self.model, &survey));
            if let Ok(cx) = verify::context_of(&self.model, root, std::sync::Arc::new(survey)) {
                out.extend(limits::check(&self.model, &cx));
            }
        }
        out.extend(crate::lint::documents(root));
        out.sort_by(|a, b| (&a.file, a.pos).cmp(&(&b.file, b.pos)));
        out
    }

    /// Does what `how` says (nothing, runs checks, or imports a CI report), then lists every item
    /// that is not valid: checks to run and rules to judge.
    pub fn validate(&self, root: &Path, how: Validation) -> Result<Validated, String> {
        let retired = match how {
            Validation::List => vec![],
            _ => {
                // What a teammate already passed does not run again.
                let store = ledger::store::open(root)?;
                store.read_specs(&self.spec_roots);
                tell(store.fetch()?);
                ledger::retire_adequate(root)?
            }
        };
        let runs = match how {
            Validation::List => Ok(vec![]),
            Validation::Run { all, component, report } => self.run_checks(root, all, component, report),
            Validation::Import(report) => verify::context(&self.model, root).and_then(|cx| methods::report::import(&cx, report, self)),
        };
        let settled = match how {
            Validation::List => Ok(()),
            Validation::Run { component, .. } => self.settle(root, component),
            Validation::Import(_) => self.settle(root, None),
        };
        if !matches!(how, Validation::List) {
            // What passed before a failure is kept and shared all the same.
            tell(ledger::finish(root)?);
        }
        let runs = runs?;
        settled?;
        if !matches!(how, Validation::List) {
            self.ensure_current()?;
        }
        let cx = verify::context_with_ledger(&self.model, root)?;
        cx.memoize_hashes();
        let in_git = cx.survey.as_ref().is_some_and(|s| s.tree.is_some());
        let position = if in_git { cx.ledger()?.local()?.position().ok() } else { None };
        let items = verify::validate(&cx)?;
        timing::mark("evaluate every check");
        if let Some(position) = position {
            snapshot::save(self, &cx, position, &items);
        }
        Ok(Validated { runs, items, retired })
    }

    /// The targets that `select` chooses, in the terms of the runner `runner`, with no pass in the ledger
    /// at their present fingerprint, whether or not a rule cites them. `runner` may be left out when the
    /// project has one. Runs no test and writes nothing.
    pub fn unpassed_targets(&self, root: &Path, runner: Option<&str>, select: &str) -> Result<Vec<ledger::targets::Target>, String> {
        let names = || self.model.runners.keys().map(|n| format!("`{n}`")).collect::<Vec<_>>().join(", ");
        let runner = match runner {
            Some(name) => self.model.runners.get(name).ok_or_else(|| format!("no runner `{name}`: there is {}", names()))?,
            None if self.model.runners.len() == 1 => self.model.runners.values().next().unwrap(),
            None if self.model.runners.is_empty() => return Err("no extension or runner is installed".into()),
            None => return Err(format!("choose a runner with --runner: {}", names())),
        };
        let cx = verify::context_with_ledger(&self.model, root)?;
        methods::unpassed(&cx, runner, select)
    }

    fn settle(&self, root: &Path, component: Option<&str>) -> Result<(), String> {
        let cx = verify::context(&self.model, root)?;
        cx.memoize_hashes();
        methods::settle(&cx, component)
    }

    fn run_checks(&self, root: &Path, all: bool, component: Option<&str>, report: Option<&Path>) -> Result<Vec<verify::FileRun>, String> {
        if let Some(id) = component.filter(|id| !self.model.components.contains_key(*id)) {
            return Err(format!("no component `{id}` in these specs"));
        }
        let cx = verify::context(&self.model, root)?;
        cx.memoize_hashes();
        let mut runs = vec![];
        if !self.model.runners.is_empty() {
            self.ensure_current()?;
            runs.extend(methods::execute(&cx, all, component, self)?);
        }
        if !self.model.runners.is_empty() || report.is_some() {
            self.ensure_current()?;
            methods::report::publish(&verify::context(&self.model, root)?, report)?;
        }
        Ok(runs)
    }

    /// Records a validator's judgement and returns what it gave; an adequate review is on demand
    /// and writes nothing.
    pub fn judge(&self, root: &Path, args: &verify::JudgeArgs) -> Result<verify::Judged, String> {
        self.ensure_current()?;
        let judged = verify::judge(&verify::context(&self.model, root)?, args)?;
        if judged.recorded.is_some() {
            let store = ledger::store::open(root)?;
            store.read_specs(&self.spec_roots);
            tell(store.finish()?);
        }
        Ok(judged)
    }

    /// Every check with its state and the fingerprint its result is recorded at, valid ones
    /// included. Runs and records nothing.
    pub fn checks(&self, root: &Path) -> Result<Vec<verify::Check>, String> {
        let cx = verify::context_with_ledger(&self.model, root)?;
        cx.memoize_hashes();
        verify::checks(&cx)
    }

    /// Every rule as passed, failed, stale or not verified, from the ledger.
    pub fn status(&self, root: &Path) -> Result<Vec<verify::RuleStatus>, String> {
        let cx = verify::context_with_ledger(&self.model, root)?;
        cx.memoize_hashes();
        verify::status(&cx)
    }

    /// The graph (`probata.graph/0`); states come from the ledger under `root`: an error when its files cannot be read.
    pub fn graph(&self, root: &Path, base: Option<&Baseline>) -> Result<Value, String> {
        let cx = verify::context(&self.model, root)?;
        graph::graph(&self.model, Some(&cx), base)
    }

    /// The views (`probata.views/0`), of one reference or all.
    pub fn views(&self, root: &Path, only: Option<&str>, base: Option<&Baseline>) -> Value {
        let cx = base.and_then(|_| verify::context(&self.model, root).ok());
        view::views_against(&self.model, only, base, cx.as_ref())
    }

    /// What changed since `base`, by meaning: counts of new, changed, moved, renamed, removed
    /// and unchanged items, and what that reopens, when the files under `root` can be read.
    pub fn diff(&self, root: &Path, base: &Baseline) -> Value {
        let cx = verify::context(&self.model, root).ok();
        changes::summary(base, &self.model, cx.as_ref())
    }

    /// What applies to some code before working on it (`probata.context/0`).
    pub fn context(&self, root: &Path, scope: &context::Scope) -> Result<Value, String> {
        let cx = verify::context(&self.model, root)?;
        cx.memoize_hashes();
        context::context(&self.model, root, &self.files, &cx, scope)
    }

    /// Renames a rule, rewriting its marks and references and moving its ledger files.
    pub fn rename(&self, root: &Path, from: &str, target: rename::Target) -> Result<rename::Report, String> {
        let files = crate::folder::files(root)?;
        let report = rename::rename(&self.model, &self.files, root, &files, from, target)?;
        if !report.moved.is_empty() {
            tell(ledger::finish(root)?);
        }
        Ok(report)
    }
}

/// The specs from `source` as the baseline of a comparison, labelled `rev`.
pub fn baseline(source: &Source, paths: &[PathBuf], rev: &str) -> Result<Baseline, String> {
    let (sources, unread) = crate::sources(source, paths)?;
    Ok(Baseline::from_read(rev, &sources, &unread))
}

/// What the ledger says while it saves and shares (a remote it cannot reach, a folder that moved
/// into the ref) goes to stderr, as progress does: stdout stays the command's answer.
pub(crate) fn tell(notes: Vec<String>) {
    for n in notes {
        eprintln!("ledger: {n}");
    }
}
