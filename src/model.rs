// implements: language
//! The precise model: what a set of spec files says, merged per component.
//! Built from `.feature`, TOML and Markdown files; every misuse becomes a diagnostic.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use serde::Serialize;

use crate::diag::{Diagnostic, Pos};

#[derive(Debug, Clone, Serialize)]
pub struct Loc {
    pub file: String,
    pub line: u32,
}

/// The kinds of judgment, each a tag of its own.
pub const JUDGMENTS: [&str; 4] = ["agent", "person", "capture", "video"];
/// The tag of a reminder: a person checks it and nothing records it.
pub const MANUAL: &str = "manual";
/// What runs the tests of a project that has nothing to run them with yet.
pub const TESTS: &str = "tests";

/// A judgment: `capture`, `video`, `agent` or `person`, and who judges it, `agent` or
/// `person`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Judging {
    pub kind: String,
    pub by: String,
    /// A file, relative to the root, with what the judge is told to do: its content is part of the
    /// fingerprint of every judgment of the kind.
    pub instructions: Option<String>,
}

impl Judging {
    /// The judgment of a kind, judged by who the project says or by its usual judge.
    pub fn of(kind: &str, by: Option<&str>) -> Option<Judging> {
        let by = match (kind, by) {
            ("capture" | "video", None) => "agent",
            ("capture" | "video", Some(by @ ("agent" | "person"))) => by,
            ("agent" | "person", None) => kind,
            _ => return None,
        };
        Some(Judging { kind: kind.into(), by: by.into(), instructions: None })
    }

    /// Whether the judge looks at evidence files.
    pub fn looks_at_files(&self) -> bool {
        matches!(self.kind.as_str(), "capture" | "video")
    }
}

#[derive(Debug, Default, Serialize)]
pub struct Model {
    /// The names a tag may say its tests run with: each installed extension and each `[runner.<name>]`.
    /// In specs of the form before 0.11, each `[method.<name>]`.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub methods: BTreeMap<String, Loc>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub runners: BTreeMap<String, RunnerDecl>,
    /// The `[runner.<name>]` tables as written.
    #[serde(skip)]
    pub declared: BTreeMap<String, Declared>,
    /// Specs of the form before 0.11, which only `probata migrate` reads.
    #[serde(skip)]
    pub before: bool,
    /// In the form before 0.11, the package capability each method uses.
    #[serde(skip)]
    pub bindings: BTreeMap<String,String>,
    /// The judgments a tag may ask for: what each looks at and who judges it.
    #[serde(skip)]
    pub judged: BTreeMap<String, Judging>,
    #[serde(skip)]
    pub packages: BTreeMap<String,crate::methods::package::Package>,
    /// The `probata.toml` files read: specs that belong to no component.
    #[serde(skip)]
    pub project_files: Vec<String>,
    /// The files every test of the project rests on, as paths or globs: the `global` of `probata.toml`.
    #[serde(skip)]
    pub global: Vec<String>,
    pub components: BTreeMap<String, Component>,
}

impl Model {
    /// An empty model of the form the specs have now, with the kinds of judgment.
    pub fn new() -> Model {
        let judged = JUDGMENTS.iter().map(|kind| (kind.to_string(), Judging::of(kind, None).expect("a kind of judgment"))).collect();
        Model { judged, ..Model::default() }
    }

    /// Whether a tag of this name says how a rule is proved.
    pub fn proves(&self, name: &str) -> bool {
        self.methods.contains_key(name) || self.judged.contains_key(name) || (!self.before && name == MANUAL)
    }

    /// Every name a tag may say a rule is proved with.
    pub fn ways(&self) -> BTreeSet<&str> {
        let manual = (!self.before).then_some(MANUAL);
        self.methods.keys().chain(self.judged.keys()).map(String::as_str).chain(manual).collect()
    }
}

/// `[runner.<name>]`: settings of the extension of that name or, with a `path`, an executable of the
/// project.
#[derive(Debug, PartialEq)]
pub struct Declared {
    pub path: Option<String>,
    pub settings: Vec<crate::rules::Prop>,
}

/// An executable that runs tests, at a path relative to the root.
#[derive(Debug, Serialize)]
pub struct RunnerDecl {
    pub name: String,
    pub path: String,
    /// Settings sent to the runner as `config`, except `timeout` and `param <name>`.
    pub settings: Vec<crate::rules::Prop>,
    pub loc: Loc,
}

#[derive(Debug, Default, Serialize)]
pub struct Component {
    pub id: String,
    pub files: Vec<String>,
    /// Where the component is first declared (`component <id>;` of its first file).
    pub loc: Option<Loc>,
    /// Paths left out of the deletion test.
    pub exempt: Vec<Exempt>,
    /// Components whose rules and decisions this one may cite.
    pub depends: Vec<Dependency>,
    pub terms: Vec<Term>,
    pub rules: Vec<Rule>,
    pub machines: Vec<Machine>,
    pub decisions: Vec<Decision>,
    /// What crosses between this component, their provider, and their consumers.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub boundaries: Vec<Boundary>,
    /// The prose of the `Feature`'s description. It is not part of any meaning or fingerprint.
    #[serde(skip)]
    pub description: Option<String>,
}

/// `boundary <id> { … }`: a contract the component provides; `crate::boundaries` reads its
/// properties.
#[derive(Debug, Serialize)]
pub struct Boundary {
    pub id: String,
    pub props: Vec<crate::rules::Prop>,
    pub loc: Loc,
}

/// An architecture decision record a rule rests on. Its status and the record that replaces it
/// are derived from the `supersedes` of later records.
#[derive(Debug, Serialize)]
pub struct Decision {
    pub supersedes: Option<Link>,
    pub id: String,
    /// accepted or superseded.
    pub status: String,
    /// The decision that replaces this one (`component/decision`), when it is superseded.
    pub superseded_by: Option<Link>,
    pub title: String,
    pub body: String,
    pub loc: Loc,
}

/// `15s`, `20min`, `2h` → seconds.
pub fn duration_secs(w: &str) -> Option<u64> {
    let end = w.find(|c: char| !c.is_ascii_digit())?;
    let (n, unit) = w.split_at(end);
    let n: u64 = n.parse().ok()?;
    match unit {
        "s" => Some(n),
        "min" => n.checked_mul(60),
        "h" => n.checked_mul(3600),
        _ => None,
    }
}

#[derive(Debug, Serialize)]
pub struct Dependency {
    pub component: String,
    pub loc: Loc,
}


/// A path left out of the deletion test.
#[derive(Debug, Serialize)]
pub struct Exempt {
    pub path: String,
    pub loc: Loc,
}

#[derive(Debug, Serialize)]
pub struct Term {
    pub id: String,
    pub says: String,
    pub loc: Loc,
}

/// A `rests on` or `supersedes` target as written (a decision is normalised to
/// `component/decision`), with the line that declares it. Serialised as the bare text, so a rule's meaning holds the
/// target and never its position.
#[derive(Debug, Clone, Serialize)]
#[serde(transparent)]
pub struct Link {
    pub path: String,
    #[serde(skip)]
    pub line: u32,
}

#[derive(Debug, Serialize)]
pub struct Rule {
    pub parent: Option<String>,
    pub has_children: bool,
    pub id: String,
    /// Decisions the rule rests on, as `component/decision`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rests_on: Vec<Link>,
    /// The decision a convention applies to, as `component/decision`: the rule is then checked on
    /// every rule that rests on it (`crate::conventions`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub applies_to: Option<Link>,
    /// The rule as written: its id is the title's slug.
    pub title: String,
    /// The tags that say what runs its tests, its own and those it inherits.
    #[serde(skip)]
    pub tagged: Vec<String>,
    /// What runs its tests: the one its tag names, or the only one there is. None for a rule no test
    /// proves. It is no part of the rule's meaning.
    #[serde(skip)]
    pub runner: Option<String>,
    /// The rule's properties, in the order written.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub props: Vec<crate::rules::Prop>,
    /// The prose of the rule's description. It is not part of its meaning or of any fingerprint.
    #[serde(skip)]
    pub description: Option<String>,
    pub loc: Loc,
}

#[derive(Debug, Serialize)]
pub struct State {
    pub id: String,
    pub initial: bool,
    #[serde(rename = "final")]
    pub is_final: bool,
}

#[derive(Debug, Serialize)]
pub struct Transition {
    pub event: String,
    pub from: Vec<String>,
    pub to: String,
    /// A text label; never evaluated.
    pub guard: Option<String>,
    pub loc: Loc,
}

#[derive(Debug, Serialize)]
pub struct Machine {
    pub id: String,
    /// The names `verify` gives.
    pub verify: Vec<String>,
    /// What runs the tests of its events, as for a rule.
    #[serde(skip)]
    pub runner: Option<String>,
    #[serde(skip)]
    pub verify_line: u32,
    pub states: Vec<State>,
    pub transitions: Vec<Transition>,
    pub loc: Loc,
}

pub fn is_kebab(s: &str) -> bool {
    let mut cs = s.chars();
    matches!(cs.next(), Some('a'..='z'))
        && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !s.ends_with('-')
        && !s.contains("--")
}

pub(crate) fn is_type_name(s: &str) -> bool {
    matches!(s.chars().next(), Some('A'..='Z')) && s.chars().all(|c| c.is_ascii_alphanumeric())
}

/// Reads the facts of one file into the model, reporting what is wrong.
pub struct Builder<'a> {
    pub model: &'a mut Model,
    pub diags: Vec<Diagnostic>,
    pub(crate) file: String,
}

impl<'a> Builder<'a> {
    pub fn new(model: &'a mut Model, file: &str) -> Self {
        Self { model, diags: Vec::new(), file: file.to_string() }
    }

    pub(crate) fn here(&self, line: u32) -> Loc {
        Loc { file: self.file.clone(), line }
    }

    pub(crate) fn err(&mut self, pos: Pos, code: &'static str, msg: impl Into<String>) {
        let mut d = Diagnostic::error(pos, code, msg);
        d.file = self.file.clone();
        self.diags.push(d);
    }

    pub(crate) fn warn(&mut self, pos: Pos, code: &'static str, msg: impl Into<String>) {
        let mut d = Diagnostic::warning(pos, code, msg);
        d.file = self.file.clone();
        self.diags.push(d);
    }

    /// Takes the component `id` out of the model to add this file's facts to it, as the first
    /// declaration of its file at `line`. `close_component` puts it back.
    pub(crate) fn open_component(&mut self, id: &str, line: u32) -> Component {
        let file_name = self.file.clone();
        let mut comp = std::mem::take(self.model.components.entry(id.to_string()).or_default());
        if comp.loc.is_none() {
            comp.loc = Some(Loc { file: file_name.clone(), line });
        }
        comp.id = id.to_string();
        comp.files.push(file_name);
        comp
    }

    pub(crate) fn close_component(&mut self, comp: Component) {
        self.model.components.insert(comp.id.clone(), comp);
    }

    /// `[method.<name>]`, of the form before 0.11: `uses` a package's capability, or `judged` by an
    /// agent or a person.
    pub(crate) fn method(&mut self, name: &str, uses: Option<&str>, judged: Option<&str>, by: Option<&str>, instructions: Option<&str>, line: u32) {
        let judging = judged.and_then(|kind| Judging::of(kind, by));
        let judging = judging.map(|j| Judging { instructions: instructions.map(Into::into), ..j });
        let binding = uses.filter(|u| u.split('/').count() == 2 && u.split('/').all(is_kebab));
        let ok = is_kebab(name)
            && !matches!(name, "true" | "false")
            && ((uses.is_none() && judged.is_none() && by.is_none() && instructions.is_none())
                || (uses.is_some() && binding.is_some() && name != "manual" && judged.is_none() && by.is_none() && instructions.is_none())
                || (judged.is_some() && judging.is_some() && name != "manual" && uses.is_none()));
        if !ok {
            return self.err(Pos { line, col: 1 }, "P119", format!("method `{name}`: declare a verification method with a kebab-case name and optionally `uses = \"<package>/<capability>\"`, or `judged = \"capture\" | \"video\"` with `by = \"agent\" | \"person\"`, or `judged = \"agent\" | \"person\"`, any of them with an optional `instructions = \"<file>\"` (`manual` takes none)"));
        }
        if let Some(first) = self.model.methods.get(name) {
            let message = format!("method `{name}` already declared at {}:{}", first.file, first.line);
            return self.err(Pos { line, col: 1 }, "P119", message);
        }
        self.model.methods.insert(name.into(), self.here(line));
        if let Some(uses) = binding {
            self.model.bindings.insert(name.into(), uses.into());
        }
        if let Some(j) = judging {
            self.model.judged.insert(name.into(), j);
        }
    }

    /// `[runner.<name>]`: an executable of the project at a path relative to the root, or without one
    /// the settings of the extension of that name.
    pub(crate) fn runner(&mut self, name: &str, path: Option<&str>, settings: Vec<crate::rules::Prop>, line: u32) {
        let pos = Pos { line, col: 1 };
        let taken = !self.model.before && (JUDGMENTS.contains(&name) || matches!(name, MANUAL | TESTS));
        if !is_kebab(name) || taken {
            return self.err(pos, "P117", format!("`{name}` is not a valid runner name: use kebab-case, and none of {}, {MANUAL} or {TESTS}", JUDGMENTS.join(", ")));
        }
        if self.model.declared.contains_key(name) {
            return self.err(pos, "P119", format!("duplicate runner for `{name}`"));
        }
        self.model.declared.insert(name.into(), Declared { path: path.map(Into::into), settings: settings.clone() });
        if !self.model.before {
            let loc = self.here(line);
            self.model.methods.insert(name.into(), loc);
        }
        let Some(path) = path else { return };
        if path.is_empty() || path.starts_with('/') || path.split('/').any(|seg| seg == ".." || seg == ".") {
            return self.err(pos, "P117", format!("`{path}`: a runner's path is relative to the root, without `.` or `..`"));
        }
        let decl = RunnerDecl { name: name.into(), path: path.into(), settings, loc: self.here(line) };
        self.model.runners.insert(name.into(), decl);
    }

    pub(crate) fn depends(&mut self, comp: &mut Component, target: &str, line: u32) {
        let pos = Pos { line, col: 1 };
        if target == comp.id {
            return self.err(pos, "P090", "a component does not depend on itself");
        }
        if comp.depends.iter().any(|d| d.component == target) {
            return self.err(pos, "P090", format!("`{target}` is already in `depends`"));
        }
        comp.depends.push(Dependency { component: target.to_string(), loc: self.here(line) });
    }

    pub(crate) fn exempt(&mut self, comp: &mut Component, path: &str, line: u32) {
        if path.is_empty() || path.starts_with('/') || path.split('/').any(|seg| seg == ".." || seg == ".") {
            return self.err(Pos { line, col: 1 }, "P010", format!("`{path}`: paths are relative to the repository root, without `.` or `..`"));
        }
        comp.exempt.push(Exempt { path: path.to_string(), loc: self.here(line) });
    }

    pub(crate) fn term(&mut self, comp: &mut Component, id: &str, says: &str, line: u32) {
        if !is_kebab(id) {
            self.err(Pos { line, col: 1 }, "P011", format!("`{id}` is not a valid term name: use kebab-case like `reserve-the-average`"));
        }
        if says.trim().is_empty() {
            self.err(Pos { line, col: 1 }, "P014", format!("term `{id}` needs `says`"));
        }
        comp.terms.push(Term { id: id.to_string(), says: says.to_string(), loc: self.here(line) });
    }

    pub(crate) fn boundary(&mut self, comp: &mut Component, id: &str, props: Vec<crate::rules::Prop>, line: u32) {
        if !is_kebab(id) {
            self.err(Pos { line, col: 1 }, "P140", "a boundary has one kebab-case identifier");
        }
        comp.boundaries.push(Boundary { id: id.into(), props, loc: self.here(line) });
    }

    /// A rule from its title's slug and its properties: reads its `rests on` links and the decision
    /// it `applies to`.
    pub(crate) fn rule(&mut self, component: &str, id: String, title: String, props: Vec<crate::rules::Prop>, has_children: bool, loc: Loc) -> Rule {
        let mut rests_on: Vec<Link> = vec![];
        use crate::rules::PValue;
        for prop in props.iter().filter(|p| p.name == "rests on") {
            let pos = Pos { line: prop.line, col: 1 };
            match &prop.value {
                PValue::List(items) if !items.is_empty() => {
                    for value in items {
                        let PValue::Text(target) = value else {
                            self.err(pos, "P096", "rests on expects quoted decision identifiers");
                            continue;
                        };
                        let path = if target.contains('/') { target.clone() } else { format!("{component}/{target}") };
                        if rests_on.iter().any(|l| l.path == path) {
                            self.err(pos, "P096", format!("repeated decision `{path}`"));
                        } else {
                            rests_on.push(Link { path, line: prop.line });
                        }
                    }
                }
                _ => self.err(pos, "P096", "rests on expects a nonempty list of quoted decision identifiers"),
            }
        }
        let mut applies_to: Option<Link> = None;
        for prop in props.iter().filter(|p| p.name == "applies to") {
            let pos = Pos { line: prop.line, col: 1 };
            match &prop.value {
                PValue::List(items) if items.len() == 1 && applies_to.is_none() => {
                    let PValue::Text(target) = &items[0] else {
                        self.err(pos, "P096", "applies to expects a quoted decision identifier");
                        continue;
                    };
                    let path = if target.contains('/') { target.clone() } else { format!("{component}/{target}") };
                    applies_to = Some(Link { path, line: prop.line });
                }
                PValue::List(items) if !items.is_empty() => self.err(pos, "P096", "a convention applies to one decision: write one `Applies to:` line"),
                _ => self.err(pos, "P096", "applies to expects one quoted decision identifier"),
            }
        }
        Rule { parent: None, has_children, id, rests_on, applies_to, title, tagged: vec![], runner: None, props, description: None, loc }
    }

    /// An ADR needs a nonblank title and body.
    pub(crate) fn check_decision(&mut self, d: &Decision, pos: Pos) {
        if d.title.trim().is_empty() || d.body.trim().is_empty() {
            self.err(pos, "P094", format!("ADR `{}` requires a nonblank title and body", d.id));
        }
    }

    /// A `supersedes` target: `decision` or `component/decision`, as `component/decision`.
    pub(crate) fn supersedes_link(target: &str, component: &str, line: u32) -> Option<Link> {
        (target.split('/').count() <= 2 && target.split('/').all(is_kebab)).then(|| {
            let path = if target.contains('/') { target.to_string() } else { format!("{component}/{target}") };
            Link { path, line }
        })
    }

    /// The checks of a machine's states and transitions; `sp` is where its states are declared.
    pub(crate) fn check_machine(&mut self, m: &Machine, sp: Pos) {
        let id = &m.id;
        let known: BTreeSet<&str> = m.states.iter().map(|s| s.id.as_str()).collect();
        if !m.states.iter().any(|s| s.initial) {
            self.err(sp, "P065", format!("machine `{id}` has no initial state: mark one with `*`"));
        }
        let mut seen = HashSet::new();
        let mut diags = vec![];
        for t in &m.transitions {
            for st in t.from.iter().chain(std::iter::once(&t.to)) {
                if !known.contains(st.as_str()) {
                    diags.push((t.loc.line, "P066", format!("`{st}` is not a state of `{id}`"), true));
                }
            }
            for f in &t.from {
                if m.states.iter().any(|s| &s.id == f && s.is_final) {
                    diags.push((t.loc.line, "P067", format!("`{f}` is final (`!`) and cannot have transitions out"), true));
                }
                if !seen.insert((t.event.clone(), f.clone(), t.guard.clone())) {
                    diags.push((
                        t.loc.line,
                        "P068",
                        format!("`{}` from `{f}` is declared twice with the same guard", t.event),
                        true,
                    ));
                }
            }
        }
        // Reachability from the initial states.
        let mut reach: BTreeSet<&str> = m.states.iter().filter(|s| s.initial).map(|s| s.id.as_str()).collect();
        loop {
            let before = reach.len();
            for t in &m.transitions {
                if t.from.iter().any(|f| reach.contains(f.as_str())) {
                    reach.insert(t.to.as_str());
                }
            }
            if reach.len() == before {
                break;
            }
        }
        for st in &m.states {
            if !reach.contains(st.id.as_str()) {
                diags.push((m.loc.line, "W104", format!("state `{}` of `{id}` cannot be reached from an initial state", st.id), false));
            }
            if !st.is_final && !m.transitions.iter().any(|t| t.from.contains(&st.id)) {
                diags.push((m.loc.line, "W105", format!("state `{}` of `{id}` has no way out and is not final (`!`)", st.id), false));
            }
        }
        for (line, code, msg, is_err) in diags {
            let pos = Pos { line, col: 1 };
            if is_err { self.err(pos, code, msg) } else { self.warn(pos, code, msg) }
        }
    }
}
/// Checks that need every file of a component: one namespace of IDs per component.
pub fn check_components(model: &Model) -> Vec<Diagnostic> {
    let mut out = vec![];
    for comp in model.components.values() {
        let mut seen: BTreeMap<&str, &Loc> = BTreeMap::new();
        let mut ids: Vec<(&str, &Loc)> = comp
            .terms
            .iter()
            .map(|x| (x.id.as_str(), &x.loc))
            .chain(comp.rules.iter().map(|x| (x.id.as_str(), &x.loc)))
            .chain(comp.machines.iter().map(|x| (x.id.as_str(), &x.loc)))
            .chain(comp.decisions.iter().map(|x| (x.id.as_str(), &x.loc)))
            .chain(comp.boundaries.iter().map(|x| (x.id.as_str(), &x.loc)))
            .collect();
        // The later declaration, by file and line, is the duplicate of the earlier one.
        let file_order = |f: &str| comp.files.iter().position(|x| x == f).unwrap_or(usize::MAX);
        ids.sort_by_key(|(_, loc)| (file_order(&loc.file), loc.line));
        for (id, loc) in ids {
            if let Some(first) = seen.get(id) {
                let mut d = Diagnostic::error(
                    Pos { line: loc.line, col: 1 },
                    "P070",
                    format!("`{}/{id}` is already declared at {}:{}", comp.id, first.file, first.line),
                );
                d.file = loc.file.clone();
                out.push(d);
            } else {
                seen.insert(id, loc);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    const PROJECT: (&str, &str) = ("probata.toml", "[runner.unit]\n");

    fn analyze(files: &[(&str, &str)]) -> (crate::model::Model, Vec<crate::diag::Diagnostic>) {
        let mut sources: Vec<(String, String)> = vec![(PROJECT.0.into(), PROJECT.1.into())];
        sources.extend(files.iter().map(|(n, t)| (n.to_string(), t.to_string())));
        crate::analyze(&sources)
    }

    fn codes(files: &[(&str, &str)]) -> Vec<String> {
        analyze(files).1.iter().map(|d| format!("{}@{}:{}: {}", d.code, d.file, d.pos.line, d.message)).collect()
    }

    // spec: language/authors-can-name-rules-and-find-naming-mistakes/duplicate-names-identify-both-declarations
    #[test]
    fn duplicate_id_reports_the_later_declaration() {
        let feature = "Feature: X\n\n  @unit\n  Scenario: Plan\n    When a [[plan]] is made\n    Then it is kept\n";
        let toml = "[term.plan]\nsays = \"A plan.\"\n";
        let got = codes(&[("x.feature", feature), ("x.toml", toml)]);
        assert_eq!(got.len(), 1, "{got:?}");
        assert!(got[0].starts_with("P070@") && got[0].contains("`x/plan` is already declared at "), "{got:?}");
        // In one file the later scenario is the duplicate of the earlier one.
        let twice = format!("{feature}\n  @unit\n  Scenario: Plan\n    When a plan is made again\n    Then it is kept\n");
        assert_eq!(codes(&[("x.feature", &twice)]), ["P070@x.feature:9: `x/plan` is already declared at x.feature:4"]);
    }

    // spec: language/authors-can-name-rules-and-find-naming-mistakes/child-rules-extend-their-parent-s-reference
    #[test]
    fn children_with_one_title_under_two_parents_are_two_rules() {
        let rule = |title: &str| format!("  Rule: {title}\n\n    @unit\n    Scenario: Pago en línea\n      When a\n      Then b\n\n");
        let one = format!("Feature: X\n\n{}", rule("Cards"));
        let two = format!("Feature: X\n\n{}{}", rule("Transfers"), rule("Cards"));
        let (m, d) = analyze(&[("one.feature", &one), ("two.feature", &two)]);
        let ids: Vec<&str> = m.components["x"].rules.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["cards", "cards/pago-en-linea", "transfers", "transfers/pago-en-linea", "cards", "cards/pago-en-linea"]);
        let got: Vec<String> = d.iter().map(|d| format!("{}@{}:{}", d.code, d.file, d.pos.line)).collect();
        assert_eq!(got, ["P070@two.feature:10", "P070@two.feature:13"]);
    }

    #[test]
    fn a_state_can_be_initial_and_final() {
        let toml = "[machine.M]\nverify = [\"unit\"]\nstates = [\"idle*!\", \"busy\"]\ntransitions = [\n  { event = \"go\", from = \"idle\", to = \"busy\" },\n  { event = \"stop\", from = \"busy\", to = \"idle\" },\n]\n";
        let (model, diags) = analyze(&[("x.feature", "Feature: X\n"), ("x.toml", toml)]);
        let idle = &model.components["x"].machines[0].states[0];
        assert!(idle.initial && idle.is_final, "{idle:?}");
        // `idle` is final, so `go` out of it is refused as for any final state.
        assert_eq!(diags.iter().map(|d| d.code).collect::<Vec<_>>(), ["P067"]);
    }
}
