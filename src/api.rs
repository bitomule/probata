//! The operations a program runs over a read workspace. The command line calls these and only
//! parses arguments and prints.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::changes::Baseline;
use crate::diag::{Diagnostic, Severity};
use crate::{Source, Workspace, changes, context, coverage, graph, ledger, lint, methods, rename, syntax, verify, view};

/// What `validate` does before it lists what is left.
#[derive(Clone, Copy, Default)]
pub enum Validation<'a> {
    /// Runs nothing.
    #[default]
    List,
    /// Runs the pending checks of each method through its runner and records each pass; `all`
    /// runs every check. `report` also writes the results for CI to that file.
    Run { all: bool, report: Option<&'a Path> },
    /// Records the results of a trusted CI report.
    Import(&'a Path),
}

/// What a validation ran and every item it left not valid.
pub struct Validated {
    pub runs: Vec<verify::FileRun>,
    pub items: Vec<verify::Item>,
}

impl Workspace {
    pub fn errors(&self) -> impl Iterator<Item = &Diagnostic> {
        self.diags.iter().filter(|d| d.severity == Severity::Error)
    }

    /// Specs with errors give a partial model, whose results would pass for complete: nothing is
    /// listed or recorded from it.
    pub(crate) fn refuse_errors(&self) -> Result<(), String> {
        // Nothing to verify is not "everything verified".
        if self.files.is_empty() {
            return Err("no .probata files found".into());
        }
        let errors: Vec<_> = self.errors().map(|d| d.to_string()).collect();
        if errors.is_empty() { Ok(()) } else { Err(format!("the specs have errors:\n{}", errors.join("\n"))) }
    }

    fn verification(&self, root: &Path) -> Result<verify::Context<'_>, String> {
        self.refuse_errors()?;
        let cx = verify::context(&self.model, root)?;
        let new: Vec<_> = cx.untracked(&self.files).into_iter().map(|f| f.display().to_string()).collect();
        if !new.is_empty() {
            return Err(format!("git does not track {}: `git add` it first, a commit would not hold it", new.join(", ")));
        }
        Ok(cx)
    }

    /// What `check` reports: the diagnostics of the specs, and, given the versioned files, the
    /// warnings about validations that rest on far more than they verify.
    pub fn check(&self, files: Option<&[String]>, limits: &lint::Limits) -> Vec<Diagnostic> {
        let mut out = self.diags.clone();
        out.extend(lint::check(&self.model, files, limits));
        out.sort_by(|a, b| (&a.file, a.pos).cmp(&(&b.file, b.pos)));
        out
    }

    /// Does what `how` says (nothing, runs checks, or imports a CI report), then lists every item
    /// that is not valid: checks to run and rules to judge.
    pub fn validate(&self, root: &Path, how: Validation) -> Result<Validated, String> {
        let runs = match how {
            Validation::List => vec![],
            Validation::Run { all, report } => self.run_checks(root, all, report)?,
            Validation::Import(report) => methods::report::import(&self.verification(root)?, report, self)?,
        };
        if !matches!(how, Validation::List) {
            self.ensure_current()?;
        }
        let cx = self.verification(root)?;
        cx.memoize_hashes();
        Ok(Validated { runs, items: verify::validate(&cx)? })
    }

    /// The current fingerprint of one result: see `verify::fingerprint`.
    pub fn fingerprint(&self, root: &Path, subject: &str, kind: &str, method: Option<&str>) -> Result<String, String> {
        let cx = self.verification(root)?;
        cx.memoize_hashes();
        verify::fingerprint(&cx, subject, kind, method)
    }

    fn run_checks(&self, root: &Path, all: bool, report: Option<&Path>) -> Result<Vec<verify::FileRun>, String> {
        let cx = self.verification(root)?;
        let mut runs = vec![];
        if !self.model.runners.is_empty() {
            self.ensure_current()?;
            runs.extend(methods::execute(&cx, all, self)?);
        }
        if !self.model.runners.is_empty() || report.is_some() {
            self.ensure_current()?;
            methods::report::publish(&self.verification(root)?, report)?;
        }
        Ok(runs)
    }

    /// Records a validator's judgement; returns the ledger file written.
    pub fn judge(&self, root: &Path, args: &verify::JudgeArgs) -> Result<PathBuf, String> {
        verify::judge(&self.verification(root)?, args)
    }

    /// Every rule as passed, failed, stale or not verified, from the ledger.
    pub fn status(&self, root: &Path) -> Result<Vec<verify::RuleStatus>, String> {
        let cx = self.verification(root)?;
        cx.memoize_hashes();
        verify::status(&cx)
    }

    /// The graph (`probata.graph/0`); states need a git repository at `root`, else they are null.
    pub fn graph(&self, root: &Path, base: Option<&Baseline>) -> Result<Value, String> {
        self.refuse_errors()?;
        let cx = verify::context(&self.model, root).ok();
        graph::graph(&self.model, cx.as_ref(), base)
    }

    /// The views (`probata.views/0`), of one reference or all.
    pub fn views(&self, root: &Path, only: Option<&str>, base: Option<&Baseline>) -> Value {
        let cx = base.and_then(|_| self.verification(root).ok());
        view::views_against(&self.model, only, base, cx.as_ref())
    }

    /// What changed since `base`, by meaning: counts of new, changed, moved, renamed, removed
    /// and unchanged items, and what that reopens when `root` is a git repository.
    pub fn diff(&self, root: &Path, base: &Baseline) -> Value {
        let cx = self.verification(root).ok();
        changes::summary(base, &self.model, cx.as_ref())
    }

    /// What applies to some code before working on it (`probata.context/0`).
    pub fn context(&self, root: &Path, scope: &context::Scope) -> Result<Value, String> {
        self.refuse_errors()?;
        let cx = verify::context(&self.model, root).ok();
        if let Some(cx) = &cx {
            cx.memoize_hashes();
        }
        context::context(&self.model, root, &self.files, cx.as_ref(), scope)
    }

    /// Renames a rule, rewriting its marks and references and moving its ledger files.
    pub fn rename(&self, root: &Path, from: &str, target: rename::Target) -> Result<rename::Report, String> {
        let files = coverage::git_files(root)?;
        rename::rename(&self.model, &self.files, root, &files, from, target)
    }
}

/// The specs from `source` as the baseline of a comparison, labelled `rev`.
pub fn baseline(source: &Source, paths: &[PathBuf], rev: &str, root: &Path) -> Result<Baseline, String> {
    let (texts, diags) = crate::sources(source, paths)?;
    let mut baseline = Baseline::from_sources(rev, &texts, root);
    baseline.errors += diags.iter().filter(|d| d.severity == Severity::Error).count();
    Ok(baseline)
}

/// A spec's text in the canonical layout: comments, Unicode and the meaning are kept.
pub fn format(text: &str) -> Result<String, Vec<Diagnostic>> {
    let parsed = syntax::parse(text);
    if !parsed.errors.is_empty() {
        return Err(parsed.errors);
    }
    Ok(crate::fmt::format(&parsed))
}

/// The join of two versions of one ledger file, as `merge-ledger` writes it.
pub fn merge_ledger(ours: &str, theirs: &str) -> Result<String, String> {
    ledger::join_texts(ours, theirs)
}
