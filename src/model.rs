//! The precise model: what a set of `.probata` files says, merged per component.
//! Built from the generic syntax tree; every misuse becomes a diagnostic.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use serde::Serialize;

use crate::diag::{Diagnostic, Pos};
use crate::lexer::{Tok, Token};
use crate::render;
use crate::syntax::{self, Stmt};

#[derive(Debug, Clone, Serialize)]
pub struct Loc {
    pub file: String,
    pub line: u32,
}

/// A judgment method: `capture`, `video`, `agent` or `person`, and who judges it, `agent` or
/// `person`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Judging {
    pub kind: String,
    pub by: String,
}

impl Judging {
    /// Whether the judge looks at evidence files.
    pub fn looks_at_files(&self) -> bool {
        matches!(self.kind.as_str(), "capture" | "video")
    }
}

#[derive(Debug, Default, Serialize)]
pub struct Model {
    /// Method names are shared across the loaded specs, independent of installed runners.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub methods: BTreeMap<String, Loc>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub runners: BTreeMap<String, RunnerDecl>,
    #[serde(skip)]
    pub bindings: BTreeMap<String,String>,
    /// The judgment methods: what each looks at and who judges it.
    #[serde(skip)]
    pub judged: BTreeMap<String, Judging>,
    /// The place each method sees, when it says `sees <place>`.
    #[serde(skip)]
    pub sees: BTreeMap<String, crate::places::Place>,
    #[serde(skip)]
    pub packages: BTreeMap<String,crate::methods::package::Package>,
    pub components: BTreeMap<String, Component>,
}

/// `runner <method> "<path>" { setting: value … }`: an executable that runs a method's checks,
/// at a path relative to the root.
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
    #[serde(skip)] pub scopes: Vec<String>,
    pub id: String,
    pub files: Vec<String>,
    /// Where the component is first declared (`component <id>;` of its first file).
    pub loc: Option<Loc>,
    /// Paths and globs whose code this component answers for.
    pub owns: Vec<Owns>,
    /// Exclusions from `owns`.
    pub owns_not: Vec<Owns>,
    /// Paths left out of the deletion test.
    pub exempt: Vec<Exempt>,
    /// Components whose rules and decisions this one may cite.
    pub depends: Vec<Dependency>,
    pub terms: Vec<Term>,
    pub rules: Vec<Rule>,
    pub machines: Vec<Machine>,
    pub decisions: Vec<Decision>,
    /// Where its rules are seen unless they say: `seen in <place>`.
    #[serde(skip)]
    pub seen_in: Option<(crate::places::Place, Loc)>,
    /// The screens it draws: `screens [id, …]`. With any, every rule needs a place.
    #[serde(skip)]
    pub screens: Vec<(String, Loc)>,
    /// `owns rest`: it owns every versioned file no other component owns.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owns_rest: Option<Loc>,
    /// Files its specs regenerate.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub regenerates: Vec<Owns>,
    /// What crosses between this component, their provider, and their consumers.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub boundaries: Vec<Boundary>,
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

/// One `owns` or `owns not` path, with where it is declared.
#[derive(Debug, Serialize)]
pub struct Owns {
    pub path: String,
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
    #[serde(skip)] pub scopes: Vec<String>,
    pub parent: Option<String>,
    pub has_children: bool,
    pub id: String,
    /// Decisions the rule rests on, as `component/decision`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rests_on: Vec<Link>,
    /// The rule as written: its id is the title's slug.
    pub title: String,
    /// The rule's properties, in the order written.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub props: Vec<crate::rules::Prop>,
    /// Where the rule is seen (`seen in: <place>`); outside its properties and its fingerprint.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seen_in: Option<crate::places::Place>,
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
    /// The methods that prove each event, as a rule's `verify` does.
    pub verify: Vec<String>,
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

fn is_type_name(s: &str) -> bool {
    matches!(s.chars().next(), Some('A'..='Z')) && s.chars().all(|c| c.is_ascii_alphanumeric())
}

/// Reads the facts of one file into the model, reporting what is wrong.
pub struct Builder<'a> {
    pub model: &'a mut Model,
    pub diags: Vec<Diagnostic>,
    file: String,
}

fn word(t: Option<&Token>) -> Option<&str> {
    match t.map(|t| &t.tok) {
        Some(Tok::Word(w)) => Some(w),
        _ => None,
    }
}

fn string(t: Option<&Token>) -> Option<&str> {
    match t.map(|t| &t.tok) {
        Some(Tok::Str(s)) => Some(s),
        _ => None,
    }
}

impl<'a> Builder<'a> {
    pub fn new(model: &'a mut Model, file: &str) -> Self {
        Self { model, diags: Vec::new(), file: file.to_string() }
    }

    fn loc(&self, s: &Stmt) -> Loc {
        Loc { file: self.file.clone(), line: s.pos.line }
    }

    fn err(&mut self, pos: Pos, code: &'static str, msg: impl Into<String>) {
        let mut d = Diagnostic::error(pos, code, msg);
        d.file = self.file.clone();
        self.diags.push(d);
    }

    fn warn(&mut self, pos: Pos, code: &'static str, msg: impl Into<String>) {
        let mut d = Diagnostic::warning(pos, code, msg);
        d.file = self.file.clone();
        self.diags.push(d);
    }

    /// `kw "text";` → the text.
    fn text_fact(&mut self, s: &Stmt) -> Option<String> {
        let kw = s.keyword().unwrap_or_default().to_string();
        if s.body.is_some() || s.head.len() != 2 || string(s.head.get(1)).is_none() {
            self.err(s.pos, "P010", format!("`{kw}` takes one quoted text: `{kw} \"…\";`"));
            return None;
        }
        string(s.head.get(1)).map(str::to_string)
    }

    /// `kw <id> { … }` → the id, checked.
    fn block_id(&mut self, s: &Stmt, type_name: bool) -> Option<String> {
        let kw = s.keyword().unwrap_or_default().to_string();
        let id = word(s.head.get(1)).map(str::to_string);
        let ok_shape = s.head.len() == 2 && s.body.is_some();
        match id {
            Some(id) if ok_shape => {
                let valid = if type_name { is_type_name(&id) } else { is_kebab(&id) };
                if !valid {
                    let want = if type_name { "a type name like `Plan`" } else { "kebab-case like `reserve-the-average`" };
                    self.err(s.head[1].pos, "P011", format!("`{id}` is not a valid {kw} name: use {want}"));
                }
                Some(id)
            }
            _ => {
                let shape = if type_name { "Name" } else { "<id>" };
                self.err(s.pos, "P012", format!("expected `{kw} {shape} {{ … }}`"));
                None
            }
        }
    }

    pub fn file(&mut self, file: &syntax::File) {
        let mut stmts = file.stmts.iter();
        let Some(first) = stmts.next() else {
            self.err(Pos { line: 1, col: 1 }, "P020", "empty file: it must start with `component <id>;`");
            return;
        };
        let comp_id = match (first.keyword(), word(first.head.get(1))) {
            (Some("component"), Some(id)) if first.head.len() == 2 && (first.body.is_none() || first.bare) => {
                if !is_kebab(id) {
                    self.err(first.head[1].pos, "P011", format!("`{id}` is not a valid component name: use kebab-case"));
                }
                id.to_string()
            }
            _ => {
                self.err(first.pos, "P020", "a file starts with `component <id>;`");
                return;
            }
        };
        let file_name = self.file.clone();
        let mut comp = std::mem::take(self.model.components.entry(comp_id.clone()).or_default());
        if comp.loc.is_none() {
            comp.loc = Some(Loc { file: file_name.clone(), line: first.pos.line });
        }
        comp.id = comp_id;
        comp.files.push(file_name);
        // `component id { owns "…" … }`: the block holds ownership, exemptions and dependencies.
        for s in first.body.iter().flatten() {
            match s.keyword() {
                Some("owns" | "exempt" | "depends" | "scope" | "seen" | "screens" | "regenerates") => self.top(&mut comp, s),
                _ => self.err(s.pos, "P110", "a component block holds `owns \"path\"`, `owns not \"path\"`, `owns rest`, `exempt \"path\"`, `scope \"path\"`, `regenerates \"path\"`, `depends on <component>`, `seen in <place>` and `screens [id, …]`"),
            }
        }
        for s in stmts {
            self.top(&mut comp, s);
        }
        self.model.components.insert(comp.id.clone(), comp);
    }

    fn scope(&mut self, paths:&mut Vec<String>, s:&Stmt) {
        if let [_,Token{tok:Tok::Str(p),..}]=s.head.as_slice(){
            if !p.trim().is_empty() && !p.starts_with('/') && !p.split('/').any(|x| x==".." || x==".") && !paths.contains(p) {
                paths.push(p.clone());
                return;
            }
        }
        self.err(s.pos,"P010","scope needs a distinct nonempty quoted relative path or pattern");
    }

    fn top(&mut self, comp: &mut Component, s: &Stmt) {
        match s.keyword() {
            Some("component") => self.err(s.pos, "P021", "one `component` per file, on its first line"),
            Some("scope") => self.scope(&mut comp.scopes,s),
            Some("owns") if s.body.is_none() && s.head.len() == 2 && matches!(&s.head[1].tok, Tok::Word(w) if w == "rest") => {
                if comp.owns_rest.is_some() {
                    self.err(s.pos, "P143", "`owns rest` is given twice");
                }
                comp.owns_rest = Some(self.loc(s));
            }
            Some("regenerates") => {
                let mut paths = vec![];
                self.scope(&mut paths, s);
                comp.regenerates.extend(paths.into_iter().map(|path| Owns { path, loc: self.loc(s) }));
            }
            Some("boundary") => {
                let (Some(id), Some(items)) = (word(s.head.get(1)), &s.props) else {
                    return self.err(s.pos, "P140", "a boundary is `boundary <id> { title: … consumers: [...] … }`");
                };
                if !is_kebab(id) || s.head.len() != 2 {
                    self.err(s.pos, "P140", "a boundary has one kebab-case identifier");
                }
                let props = self.props(items, &format!("boundary `{id}`"));
                comp.boundaries.push(Boundary { id: id.into(), props, loc: self.loc(s) });
            }
            Some("owns") => {
                let negated = word(s.head.get(1)) == Some("not");
                let at = if negated { 2 } else { 1 };
                let p = match (s.body.is_some(), s.head.len() == at + 1, s.head.get(at).map(|t| &t.tok)) {
                    (false, true, Some(Tok::Word(w) | Tok::Str(w))) => w.clone(),
                    _ => {
                        return self.err(
                            s.pos,
                            "P010",
                            "`owns` takes one path: a file, a folder ending in `/`, or a glob (`owns crates/disk/src/;`, `owns not crates/disk/src/tests/;`)",
                        );
                    }
                };
                if p.starts_with('/') || p.split('/').any(|seg| seg == ".." || seg == ".") {
                    return self.err(s.pos, "P010", format!("`{p}`: paths are relative to the repository root, without `.` or `..`"));
                }
                let o = Owns { path: p, loc: self.loc(s) };
                if negated { comp.owns_not.push(o) } else { comp.owns.push(o) }
            }
            Some("method") => {
                let name = word(s.head.get(1)).unwrap_or_default();
                let rest: Vec<Option<&str>> = s.head.iter().skip(2).map(|t| word(Some(t))).collect();
                let mut ok = s.body.is_none() && is_kebab(name) && !matches!(name, "true" | "false");
                let mut at = 0;
                let mut binding = None;
                let mut judging = None;
                if rest.first() == Some(&Some("judged")) {
                    let kind = rest.get(1).copied().flatten();
                    let by = match (rest.get(2).copied().flatten(), rest.get(3).copied().flatten()) {
                        (Some("by"), Some(judge)) => {
                            at = 4;
                            Some(judge)
                        }
                        _ => {
                            at = 2;
                            None
                        }
                    };
                    judging = match (kind, by) {
                        (Some(k @ ("capture" | "video")), None | Some("agent" | "person")) => Some(Judging { kind: k.into(), by: by.unwrap_or("agent").into() }),
                        (Some(k @ ("agent" | "person")), None) => Some(Judging { kind: k.into(), by: k.into() }),
                        _ => None,
                    };
                    ok &= judging.is_some() && name != "manual";
                } else if rest.first() == Some(&Some("uses")) {
                    match rest.get(1).copied().flatten() {
                        Some(u) if name != "manual" && u.split('/').count() == 2 && u.split('/').all(is_kebab) => binding = Some(u),
                        _ => ok = false,
                    }
                    at = 2;
                }
                let mut sees = None;
                if ok && rest.get(at) == Some(&Some("sees")) {
                    match rest.get(at + 1).copied().flatten() {
                        Some(p) if name != "manual" => match crate::places::Place::parse(p) {
                            Some(place) => sees = Some(place),
                            None => return self.err(s.pos, "P131", format!("method `{name}` sees `{p}`, which is not a place: {}", crate::places::PLACES)),
                        },
                        _ => ok = false,
                    }
                    at += 2;
                }
                if judging.is_some() && sees.is_some() {
                    ok = false;
                }
                if !ok || at != rest.len() {
                    self.err(s.pos, "P119", "declare a verification method with `method <kebab-case-name> [uses <package>/<capability>] [sees test|snapshot|app];`, or a judgment method with `method <name> judged capture|video [by agent|person];` or `judged agent|person;` (`manual` takes none)");
                } else if let Some(first) = self.model.methods.get(name) {
                    self.err(s.pos, "P119", format!("method `{name}` already declared at {}:{}", first.file, first.line));
                } else {
                    self.model.methods.insert(name.into(), self.loc(s));
                    if let Some(uses)=binding {self.model.bindings.insert(name.into(),uses.into());}
                    if let Some(place) = sees { self.model.sees.insert(name.into(), place); }
                    if let Some(j) = judging {
                        let place = if j.looks_at_files() { crate::places::Place::App } else { crate::places::Place::Test };
                        self.model.sees.insert(name.into(), place);
                        self.model.judged.insert(name.into(), j);
                    }
                }
            }
            Some("seen") => match (word(s.head.get(1)), word(s.head.get(2)), s.head.len(), &s.body) {
                (Some("in"), Some(p), 3, None) => match (crate::places::Place::parse(p), &comp.seen_in) {
                    (Some(place), None) => comp.seen_in = Some((place, self.loc(s))),
                    (Some(_), Some((_, first))) => {
                        let at = format!("{}:{}", first.file, first.line);
                        self.err(s.pos, "P131", format!("component `{}` already says where it is seen, at {at}", comp.id))
                    }
                    (None, _) => self.err(s.pos, "P131", format!("`{p}` is not a place: {}", crate::places::PLACES)),
                },
                _ => self.err(s.pos, "P131", "expected `seen in test|snapshot|app`"),
            },
            Some("screens") => {
                let h = &s.head;
                let listed = h.len() >= 3 && h[1].tok == Tok::Punct("[") && h[h.len() - 1].tok == Tok::Punct("]") && s.body.is_none();
                let inner = if listed { &h[2..h.len() - 1] } else { &h[..0] };
                if inner.is_empty() || inner.len() % 2 == 0 {
                    return self.err(s.pos, "P131", "expected `screens [id, …]` with at least one kebab-case screen id");
                }
                for (i, t) in inner.iter().enumerate() {
                    if i % 2 == 1 {
                        if t.tok != Tok::Punct(",") {
                            return self.err(s.pos, "P131", "screen ids are separated by commas: `screens [cart, checkout]`");
                        }
                        continue;
                    }
                    let id = match &t.tok {
                        Tok::Word(w) if is_kebab(w) => w.clone(),
                        other => {
                            self.err(t.pos, "P131", format!("`{}` is not a screen id: use kebab-case like `task-detail`", render::tok(other)));
                            continue;
                        }
                    };
                    if comp.screens.iter().any(|(x, _)| *x == id) {
                        self.err(t.pos, "P131", format!("screen `{id}` is listed twice in component `{}`", comp.id));
                        continue;
                    }
                    comp.screens.push((id, self.loc(s)));
                }
            }
            Some("runner") if s.bare => self.runner_decl(s),
            Some("depends") => match (word(s.head.get(1)), word(s.head.get(2)), s.head.len(), &s.body) {
                (Some("on"), Some(c), 3, None) => {
                    if c == comp.id {
                        return self.err(s.pos, "P090", "a component does not depend on itself");
                    }
                    if comp.depends.iter().any(|d| d.component == c) {
                        return self.err(s.pos, "P090", format!("`depends on {c}` is already declared"));
                    }
                    comp.depends.push(Dependency { component: c.to_string(), loc: self.loc(s) });
                }
                _ => self.err(s.pos, "P090", "expected `depends on <component>;`"),
            },
            Some("exempt") => {
                let path = match (s.head.get(1).map(|t| &t.tok), s.head.len(), &s.body) {
                    (Some(Tok::Word(w) | Tok::Str(w)), 2, None) => w.clone(),
                    _ => return self.err(s.pos, "P017", "expected `exempt \"<path>\";`"),
                };
                if path.starts_with('/') || path.split('/').any(|seg| seg == ".." || seg == ".") {
                    return self.err(s.pos, "P010", format!("`{path}`: paths are relative to the repository root, without `.` or `..`"));
                }
                comp.exempt.push(Exempt { path, loc: self.loc(s) });
            }
            Some("term") => {
                let Some(id) = self.block_id(s, false) else { return };
                let mut says = None;
                for c in s.body.iter().flatten() {
                    match c.keyword() {
                        Some("says") => says = self.text_fact(c),
                        _ => self.err(c.pos, "P013", "a `term` only holds `says \"…\";`"),
                    }
                }
                if says.is_none() {
                    self.err(s.pos, "P014", format!("term `{id}` needs `says \"…\";`"));
                }
                comp.terms.push(Term { id, says: says.unwrap_or_default(), loc: self.loc(s) });
            }
            Some("rule") => self.rule_tree(comp, s, None),
            Some("machine") => {
                if let Some(m) = self.machine(s) {
                    comp.machines.push(m);
                }
            }
            Some("adr") => {
                if let Some(d) = self.adr(s, &comp.id) {
                    comp.decisions.push(d);
                }
            }
            Some(k) => self.err(
                s.pos,
                "P016",
                format!("unknown declaration `{k}`: expected term, rule, machine, adr, boundary, method, runner, owns, exempt, scope, regenerates or depends on"),
            ),
            None => self.err(s.pos, "P016", "a declaration starts with a keyword"),
        }
    }

    /// Property entries → properties (a typed rule's body, an extension's settings).
    fn props(&mut self, items: &[syntax::Item], what: &str) -> Vec<crate::rules::Prop> {
        use crate::rules::{Prop, parse_value};
        let mut out: Vec<Prop> = vec![];
        for it in items {
            let line = it.pos.line;
            let Some(value) = parse_value(&it.value) else {
                if !it.value.is_empty() {
                    self.err(it.pos, "P110", format!("`{}` has a value that is not \"text\", a number, true or false, a name, or a list `[a, b]`", it.name));
                }
                continue;
            };
            if out.iter().any(|p| p.name == it.name) {
                self.err(it.pos, "P116", format!("`{}` is given twice in {what}", it.name));
                continue;
            }
            out.push(Prop { name: it.name.clone(), value, line });
        }
        out
    }

    /// `rule "Title" { when: "…" then: "…" verify: [method, …] rests on: ["adr"] }`.
    fn method_rule(&mut self, s: &Stmt, component: &str) -> Option<Rule> {
        let [_, Token { tok: Tok::Str(title), .. }] = s.head.as_slice() else {
            self.err(s.pos, "P110", "a rule is `rule \"Title\" { when: \"…\" then: \"…\" verify: [method] }`");
            return None;
        };
        let id = crate::rules::slug(title);
        if id.is_empty() {
            self.err(s.pos, "P110", format!("rule \"{title}\" needs a title with letters or digits: its id is the title's slug"));
            return None;
        }
        let props = self.props(s.props.as_deref().unwrap_or_default(), &format!("rule `{id}`"));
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
        let mut props = props;
        let mut seen_in = None;
        {
            if let Some(i) = props.iter().position(|p| p.name == "seen in") {
                let p = props.remove(i);
                let pos = Pos { line: p.line, col: 1 };
                match &p.value {
                    crate::rules::PValue::Name(n) => match crate::places::Place::parse(n) {
                        Some(place) => seen_in = Some(place),
                        None => self.err(pos, "P131", format!("`{n}` is not a place: {}", crate::places::PLACES)),
                    },
                    _ => self.err(pos, "P131", format!("`seen in` takes a place, unquoted: {}", crate::places::PLACES)),
                }
            }
        }
        let mut scopes=vec![];
        for child in s.body.iter().flatten().filter(|x|x.keyword()==Some("scope")) {self.scope(&mut scopes,child);}
        Some(Rule {
            scopes,
            parent: None,
            has_children: s.body.iter().flatten().any(|x|x.keyword()==Some("rule")),
            id,
            rests_on,
            title: title.clone(),
            props,
            seen_in,
            loc: self.loc(s),
        })
    }

    /// A rule and the rules inside it. A child's id is its parent's id, `/`, and its own slug.
    fn rule_tree(&mut self, comp: &mut Component, s: &Stmt, parent: Option<&str>) {
        let Some(mut r) = self.method_rule(s, &comp.id) else { return };
        if let Some(parent) = parent {
            r.id = format!("{parent}/{}", r.id);
            r.parent = Some(format!("{}/{parent}", comp.id));
        }
        let id = r.id.clone();
        comp.rules.push(r);
        for child in s.body.iter().flatten().filter(|x| x.keyword() == Some("rule")) {
            self.rule_tree(comp, child, Some(&id));
        }
    }

    /// `runner <method> "<path>" [{ setting: value … }]`.
    fn runner_decl(&mut self, s: &Stmt) {
        let (Some(name), Some(path)) = (word(s.head.get(1)), string(s.head.get(2))) else {
            return self.err(s.pos, "P117", "a runner is declared as `runner <method> \"<path to its executable>\"`");
        };
        if !is_kebab(name) {
            return self.err(s.head[1].pos, "P117", format!("`{name}` is not a valid runner name: use kebab-case"));
        }
        if path.is_empty() || path.starts_with('/') || path.split('/').any(|seg| seg == ".." || seg == ".") {
            return self.err(s.pos, "P117", format!("`{path}`: a runner's path is relative to the root, without `.` or `..`"));
        }
        if self.model.runners.contains_key(name) {
            return self.err(s.pos, "P119", format!("duplicate runner for `{name}`"));
        }
        let settings = self.props(s.props.as_deref().unwrap_or_default(), &format!("runner `{name}`"));
        let decl = RunnerDecl { name: name.into(), path: path.into(), settings, loc: self.loc(s) };
        self.model.runners.insert(name.into(), decl);
    }

    /// `adr <id> { title: "…" body: """…""" supersedes: "<id>" }`
    fn adr(&mut self, s: &Stmt, component: &str) -> Option<Decision> {
        let (Some(id), Some(items)) = (word(s.head.get(1)), &s.props) else {
            self.err(s.pos, "P094", "expected an ADR with an identifier and a property block");
            return None;
        };
        if !is_kebab(id) {
            self.err(s.head[1].pos, "P011", "an ADR identifier must be kebab-case");
        }
        let mut d = Decision {
            id: id.into(), status: "accepted".into(), supersedes: None, superseded_by: None,
            title: String::new(), body: String::new(), loc: self.loc(s),
        };
        let mut seen = std::collections::BTreeSet::new();
        for item in items {
            if !seen.insert(&item.name) {
                self.err(item.pos, "P116", format!("duplicate ADR property `{}`", item.name));
                continue;
            }
            let value = item.value.first().map(|t| &t.tok);
            match (item.name.as_str(), value) {
                ("title", Some(Tok::Str(text))) => d.title = text.clone(),
                ("body", Some(Tok::Raw(text) | Tok::Str(text))) => d.body = text.clone(),
                ("supersedes", Some(Tok::Str(target))) if target.split('/').count() <= 2 && target.split('/').all(is_kebab) => {
                    let path = if target.contains('/') { target.clone() } else { format!("{component}/{target}") };
                    d.supersedes = Some(Link { path, line: item.pos.line });
                }
                ("supersedes", _) => self.err(item.pos, "P095", "supersedes expects one quoted decision identifier"),
                _ => self.err(item.pos, "P094", "an ADR holds title, body and optional supersedes as text"),
            }
        }
        if d.title.trim().is_empty() || d.body.trim().is_empty() {
            self.err(s.pos, "P094", format!("ADR `{id}` requires a nonblank title and body"));
        }
        Some(d)
    }

    fn machine(&mut self, s: &Stmt) -> Option<Machine> {
        let id = self.block_id(s, true)?;
        let mut m = Machine { id: id.clone(), verify: vec![], verify_line: 0, states: vec![], transitions: vec![], loc: self.loc(s) };
        let mut states_pos = None;
        for c in s.body.iter().flatten() {
            if c.keyword() == Some("states") && c.head.get(1).map(|t| &t.tok) != Some(&Tok::Punct(":")) {
                states_pos = Some(c.pos);
                for t in &c.head[1..] {
                    match &t.tok {
                        Tok::Punct(",") => {}
                        Tok::Word(w) => {
                            // `a*` initial, `a!` final, `a*!` both: a machine that may start done.
                            let sid = w.trim_end_matches(['*', '!']).to_string();
                            let marks = &w[sid.len()..];
                            let initial = marks.contains('*');
                            let is_final = marks.contains('!');
                            if !is_kebab(&sid) {
                                self.err(t.pos, "P011", format!("`{sid}` is not a valid state name: use kebab-case"));
                            }
                            if m.states.iter().any(|x| x.id == sid) {
                                self.err(t.pos, "P060", format!("state `{sid}` is declared twice"));
                                continue;
                            }
                            m.states.push(State { id: sid, initial, is_final });
                        }
                        _ => self.err(t.pos, "P061", "states are listed as `states a*, b, c!;` (* initial, ! final)"),
                    }
                }
                continue;
            }
            if c.keyword() == Some("verify") && c.head.get(1).map(|t| &t.tok) == Some(&Tok::Punct(":")) {
                match crate::rules::parse_value(&c.head[2..]) {
                    Some(crate::rules::PValue::List(items)) if !items.is_empty() && m.verify.is_empty() && c.body.is_none() => {
                        for v in items {
                            match v {
                                crate::rules::PValue::Name(n) if !m.verify.contains(&n) => m.verify.push(n),
                                _ => self.err(c.pos, "P119", "`verify` lists distinct method names: `verify: [unit];`"),
                            }
                        }
                        m.verify_line = c.pos.line;
                    }
                    _ => self.err(c.pos, "P119", "a machine says once which methods prove its events: `verify: [unit];`"),
                }
                continue;
            }
            // event: a | b -> c [guard];
            let h = &c.head;
            let arrow = h.iter().position(|t| t.tok == Tok::Punct("->"));
            let ok = c.body.is_none() && word(h.first()).is_some() && h.get(1).map(|t| &t.tok) == Some(&Tok::Punct(":"));
            let (Some(arrow), true) = (arrow, ok) else {
                self.err(c.pos, "P062", "a machine holds `verify: [method];`, `states …;` and transitions `event: from | from -> to [guard];`");
                continue;
            };
            let event = word(h.first()).unwrap().to_string();
            if !is_kebab(&event) {
                self.err(h[0].pos, "P011", format!("`{event}` is not a valid event name: use kebab-case"));
            }
            let mut from = vec![];
            for t in &h[2..arrow] {
                match &t.tok {
                    Tok::Punct("|") => {}
                    Tok::Word(w) => from.push(w.clone()),
                    _ => self.err(t.pos, "P062", "sources are state names separated by `|`"),
                }
            }
            let to = word(h.get(arrow + 1)).map(str::to_string);
            let rest = &h[(arrow + 2).min(h.len())..];
            let guard = match rest {
                [] => None,
                [open, inner @ .., close] if open.tok == Tok::Punct("[") && close.tok == Tok::Punct("]") && !inner.is_empty() => {
                    Some(render::join(inner))
                }
                _ => {
                    self.err(c.pos, "P063", "after the target state only a guard label `[…]` may follow");
                    None
                }
            };
            match (to, from.is_empty()) {
                (Some(to), false) => m.transitions.push(Transition { event, from, to, guard, loc: self.loc(c) }),
                _ => self.err(c.pos, "P062", "a transition is `event: from -> to;`"),
            }
        }
        // Semantic checks.
        let Some(sp) = states_pos else {
            self.err(s.pos, "P064", format!("machine `{id}` needs `states …;`"));
            return Some(m);
        };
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
        Some(m)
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
    fn codes(src: &str) -> Vec<String> {
        let (_, diags) = crate::analyze(&[("x.probata".into(), src.into())]);
        diags.iter().map(|d| format!("{}@{}: {}", d.code, d.pos.line, d.message)).collect()
    }

    // spec: language/authors-can-reuse-methods-across-files-and-find-naming-mistakes/duplicate-names-identify-both-declarations [unit]
    #[test]
    fn duplicate_id_reports_the_later_declaration() {
        let src = "component x;\nmethod unit;\n\nterm plan {\n  says \"A plan.\";\n}\n\nrule \"Plan\" {\n  when: \"a [[plan]] is made\"\n  then: \"it is kept\"\n  verify: [unit]\n}\n";
        assert_eq!(codes(src), ["P070@8: `x/plan` is already declared at x.probata:4"]);
    }

    // spec: language/authors-can-reuse-methods-across-files-and-find-naming-mistakes/child-rules-extend-their-parent-s-reference [unit]
    #[test]
    fn children_with_one_title_under_two_parents_are_two_rules() {
        let rule = |title: &str, body: &str| format!("rule \"{title}\" {{\n{body}}}\n");
        let leaf = rule("Pago en línea", "  when: \"a\"\n  then: \"b\"\n  verify: [unit]\n");
        let one = format!("component x;\nmethod unit;\n{}", rule("Cards", &leaf));
        let two = format!("component x;\n{}{}", rule("Transfers", &leaf), rule("Cards", &leaf));
        let (m, d) = crate::analyze(&[("one.probata".into(), one), ("two.probata".into(), two)]);
        let ids: Vec<&str> = m.components["x"].rules.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["cards", "cards/pago-en-linea", "transfers", "transfers/pago-en-linea", "cards", "cards/pago-en-linea"]);
        let got: Vec<String> = d.iter().map(|d| format!("{}@{}:{}", d.code, d.file, d.pos.line)).collect();
        assert_eq!(got, ["P070@two.probata:9", "P070@two.probata:10"]);
    }

    #[test]
    fn a_state_can_be_initial_and_final() {
        let src = "component x;\n\nmethod unit;\n\nmachine M {\n  verify: [unit];\n  states idle*!, busy;\n  go: idle -> busy;\n  stop: busy -> idle;\n}\n";
        let (model, diags) = crate::analyze(&[("x.probata".into(), src.into())]);
        let idle = &model.components["x"].machines[0].states[0];
        assert!(idle.initial && idle.is_final, "{idle:?}");
        // `idle` is final, so `go` out of it is refused as for any final state.
        assert_eq!(diags.iter().map(|d| d.code).collect::<Vec<_>>(), ["P067"]);
    }

    #[test]
    fn owns_keeps_where_it_is_declared() {
        let src = "component x;\n\nowns src/;\nowns not src/tests/;\n";
        let (model, _) = crate::analyze(&[("x.probata".into(), src.into())]);
        let x = &model.components["x"];
        assert_eq!((x.owns[0].path.as_str(), x.owns[0].loc.line), ("src/", 3));
        assert_eq!((x.owns_not[0].path.as_str(), x.owns_not[0].loc.line), ("src/tests/", 4));
    }
}
