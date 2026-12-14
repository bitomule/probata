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

#[derive(Debug, Default, Serialize)]
pub struct Model {
    /// Method names are shared across the loaded specs, independent of installed runners.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub methods: BTreeMap<String, Loc>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub runners: BTreeMap<String, ExtDecl>,
    #[serde(skip)]
    pub bindings: BTreeMap<String,String>,
    /// The place each method sees, when it says `sees <place>`.
    #[serde(skip)]
    pub sees: BTreeMap<String, crate::places::Place>,
    #[serde(skip)]
    pub packages: BTreeMap<String,crate::methods::package::Package>,
    pub components: BTreeMap<String, Component>,
    /// Extensions declared with `extension <name> "<path>"`, in any file: one namespace.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ext_decls: Vec<ExtDecl>,
    /// The rule types by name: built-in ones and those the declared extensions describe.
    #[serde(skip)]
    pub types: BTreeMap<String, crate::typed::TypeSchema>,
}

/// `extension <name> "<path>" { setting: value … }`: an executable that speaks
/// `probata.extension/1`, at a path relative to the root.
#[derive(Debug, Serialize)]
pub struct ExtDecl {
    pub name: String,
    pub path: String,
    /// Settings sent to the extension as `config`, except `timeout` and `param <name>`.
    pub settings: Vec<crate::typed::Prop>,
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
    /// Paths left out of the deletion test, each with its reason.
    pub exempt: Vec<Exempt>,
    /// Components whose kinds or rules this one may cite.
    pub depends: Vec<Dependency>,
    /// Extensions declared here.
    pub extensions: Vec<Extension>,
    /// Extensions this component's rules may use: `name` or `component/name`.
    pub uses: Vec<Dependency>,
    pub terms: Vec<Term>,
    pub kinds: Vec<Kind>,
    pub rules: Vec<Rule>,
    pub machines: Vec<Machine>,
    pub decisions: Vec<Decision>,
    /// Where its rules are seen unless they say: `seen in <place>`.
    #[serde(skip)]
    pub seen_in: Option<(crate::places::Place, Loc)>,
    /// The screens it draws: `screens [id, …]`. With any, every rule needs a place.
    #[serde(skip)]
    pub screens: Vec<(String, Loc)>,
}

/// A decision a rule rests on, with its status: the reason behind several rules, written once.
#[derive(Debug, Serialize)]
pub struct Decision {
    /// ADRs keep a forward declaration on the replacement. Status and reverse links are derived.
    pub adr: bool,
    pub supersedes: Option<Link>,
    pub id: String,
    /// proposed, accepted, rejected or superseded.
    pub status: String,
    /// The decision that replaces this one (`component/decision`), when it is superseded.
    pub superseded_by: Option<Link>,
    /// What was decided.
    pub says: String,
    /// Why.
    pub because: String,
    /// The alternatives weighed and turned down.
    pub considered: Vec<String>,
    pub loc: Loc,
}

pub const DECISION_STATUSES: &[&str] = &["proposed", "accepted", "rejected", "superseded"];

/// A project-defined extension: typed facts for rules and where their evidence lives.
#[derive(Debug, Serialize)]
pub struct Extension {
    pub id: String,
    pub says: Option<String>,
    pub facts: Vec<FactDef>,
    /// Path patterns; `{field}` is replaced by that field's value in each use.
    pub evidence: Vec<String>,
    /// How this extension runs the tests that cite rules, if it does: `bazel` or `mav`.
    pub runner: Option<Runner>,
    pub loc: Loc,
}

/// A built-in way to run tests and read their results, configured by an extension.
#[derive(Debug, Serialize)]
pub struct Runner {
    /// bazel or mav.
    pub kind: String,
    /// The program (and leading arguments) to call: `bazelisk` by default for bazel, `mav` for mav.
    pub command: Vec<String>,
    /// Which files this runner runs. Default for bazel: any file a Bazel test target holds.
    pub runs: Vec<String>,
    /// mav flow parameters whose value is the output of a command: name → program and arguments.
    pub params: Vec<(String, Vec<String>)>,
    /// bazel only: arguments for `bazel test` before the target (`--config=testing`).
    pub test_args: Vec<String>,
    pub timeout_secs: u64,
}

pub const RUNNERS: &[&str] = &["bazel", "mav"];

#[derive(Debug, Serialize)]
pub struct FactDef {
    pub name: String,
    pub fields: Vec<Field>,
}

/// One use of an extension's fact inside a rule.
#[derive(Debug, Serialize)]
pub struct ExtFact {
    pub name: String,
    pub args: Vec<Arg>,
    #[serde(skip)]
    pub line: u32,
}

#[derive(Debug, Serialize)]
pub struct Arg {
    pub name: String,
    pub value: String,
    #[serde(skip)]
    pub tokens: Vec<Token>,
}

/// `name: value, name: value` → args; `None` if it is not that shape.
pub fn parse_args(h: &[Token]) -> Option<Vec<Arg>> {
    if h.is_empty() {
        return Some(vec![]);
    }
    let mut out = vec![];
    let mut parts: Vec<&[Token]> = vec![];
    let (mut depth, mut start) = (0i32, 0usize);
    for (i, t) in h.iter().enumerate() {
        match t.tok {
            Tok::Punct("[") => depth += 1,
            Tok::Punct("]") => depth -= 1,
            Tok::Punct(",") if depth == 0 => {
                parts.push(&h[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&h[start..]);
    for p in parts {
        match p {
            [n, colon, value @ ..] if colon.tok == Tok::Punct(":") && !value.is_empty() => {
                let Tok::Word(name) = &n.tok else { return None };
                out.push(Arg { name: name.clone(), value: render::join(value), tokens: value.to_vec() });
            }
            _ => return None,
        }
    }
    Some(out)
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

#[derive(Debug, Serialize)]
pub struct Exempt {
    pub path: String,
    pub because: String,
    pub loc: Loc,
}

#[derive(Debug, Serialize)]
pub struct Term {
    pub id: String,
    pub says: String,
    pub loc: Loc,
}

#[derive(Debug, Serialize)]
pub struct Kind {
    pub id: String,
    pub values: Vec<String>,
    pub loc: Loc,
}

#[derive(Debug, Serialize)]
pub struct Field {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: String,
    pub default: Option<String>,
    #[serde(skip)]
    pub default_tokens: Vec<Token>,
    #[serde(skip)]
    pub line: u32,
}

/// A `watches`, `rests on` or `superseded by` target as written (a decision is normalised to
/// `component/decision`), with the line that declares it. Serialised as the bare text, so a rule's meaning holds the
/// target and never its position.
#[derive(Debug, Clone, Serialize)]
#[serde(transparent)]
pub struct Link {
    pub path: String,
    #[serde(skip)]
    pub line: u32,
}

/// `when`, `while` or `if`, with its explanation.
#[derive(Debug, Clone, Serialize)]
pub struct Trigger {
    pub kind: String,
    pub text: String,
}

/// The result of a case: a domain verb with optional exact text (`refuse "…"`, `allow`, `then "…"`).
#[derive(Debug, Clone, Serialize)]
pub struct Outcome {
    pub verb: String,
    /// Exact text: part of the contract.
    pub exact: Option<String>,
    #[serde(skip)]
    pub line: u32,
}

#[derive(Debug, Serialize)]
pub struct Case {
    pub id: String,
    pub trigger: Option<Trigger>,
    pub outcome: Option<Outcome>,
    pub loc: Loc,
}

/// A `given` or `expect`: either prose or a typed binding `name: Type = value`.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum Binding {
    Prose { text: String },
    Typed {
        name: String,
        #[serde(rename = "type")]
        ty: String,
        value: String,
        #[serde(skip)]
        value_tokens: Vec<Token>,
        #[serde(skip)]
        line: u32,
    },
}

#[derive(Debug, Serialize)]
pub struct Example {
    pub id: String,
    pub given: Vec<Binding>,
    pub on: Option<String>,
    pub expect: Vec<Binding>,
    pub loc: Loc,
}

#[derive(Debug, Default, Serialize)]
pub struct Judgement {
    /// `capture`, `video` or `person`.
    pub by: String,
    pub evidence: Vec<String>,
    pub across: Vec<Across>,
    pub criteria: Vec<String>,
}

/// One dimension of the capture matrix: a kind, and the subset of its values (empty = all).
#[derive(Debug, Serialize)]
pub struct Across {
    pub kind: String,
    pub values: Vec<String>,
    #[serde(skip)]
    pub line: u32,
}

#[derive(Debug, Serialize)]
pub struct Rule {
    #[serde(skip)] pub scopes: Vec<String>,
    pub parent: Option<String>,
    pub has_children: bool,
    pub id: String,
    pub trigger: Option<Trigger>,
    pub does: Vec<String>,
    pub says: Option<String>,
    pub because: Option<String>,
    /// The kind whose values are the verbs of its cases and `otherwise`.
    pub decides: Option<String>,
    #[serde(skip)]
    pub decides_line: u32,
    pub cases: Vec<Case>,
    pub otherwise: Option<Outcome>,
    pub examples: Vec<Example>,
    pub judged: Option<Judgement>,
    /// Facts that come from extensions (`snapshot test: "…", device: iphone-16;`).
    pub facts: Vec<ExtFact>,
    /// Versioned files the rule depends on without its component owning them: every test that
    /// cites the rule rests on them too. Left out of the meaning when empty, like `rests_on`, so
    /// rules without them keep the fingerprints they had.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub watches: Vec<Link>,
    /// Decisions the rule rests on, as `component/decision`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rests_on: Vec<Link>,
    /// A typed rule's title (`rule "Title": type { … }`); its id is the title's slug.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// A typed rule's type: what proves it.
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub ty: Option<String>,
    /// A typed rule's properties, in the order written.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub props: Vec<crate::typed::Prop>,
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
    pub states: Vec<State>,
    pub transitions: Vec<Transition>,
    pub loc: Loc,
}

/// Native judges. `agent` reads the evidence (code, docs, captures) and must say what it read.
pub const JUDGES: &[&str] = &["capture", "video", "agent", "person"];
pub const CORE_RULE_FACTS: &[&str] = &[
    "when", "while", "if", "does", "says", "because", "decides", "case", "otherwise", "example", "judged",
    "evidence", "across", "criteria", "watches", "rests",
];
const TRIGGERS: &[&str] = &["when", "while", "if"];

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
                Some("owns" | "exempt" | "depends" | "scope" | "seen" | "screens") => self.top(&mut comp, s),
                _ => self.err(s.pos, "P110", "a component block holds `owns \"path\"`, `owns not \"path\"`, `exempt \"path\" because \"…\"`, `depends on <component>`, `seen in <place>` and `screens [id, …]`"),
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
            Some("uses") => match (s.head.get(1).map(|t| &t.tok), s.head.len(), &s.body) {
                (Some(Tok::Word(e)), 2, None) => {
                    if comp.uses.iter().any(|u| &u.component == e) {
                        return self.err(s.pos, "P103", format!("`uses {e}` is already declared"));
                    }
                    comp.uses.push(Dependency { component: e.clone(), loc: self.loc(s) });
                }
                _ => self.err(s.pos, "P103", "expected `uses <extension>;` or `uses <component>/<extension>;`"),
            },
            Some("method") => {
                let name = word(s.head.get(1)).unwrap_or_default();
                let rest: Vec<Option<&str>> = s.head.iter().skip(2).map(|t| word(Some(t))).collect();
                let mut ok = s.body.is_none() && is_kebab(name) && !matches!(name, "true" | "false");
                let mut at = 0;
                let mut binding = None;
                if rest.first() == Some(&Some("uses")) {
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
                if !ok || at != rest.len() {
                    self.err(s.pos, "P119", "declare a verification method with `method <kebab-case-name> [uses <package>/<capability>] [sees test|snapshot|app];` (`manual` takes neither)");
                } else if let Some(first) = self.model.methods.get(name) {
                    self.err(s.pos, "P119", format!("method `{name}` already declared at {}:{}", first.file, first.line));
                } else {
                    self.model.methods.insert(name.into(), self.loc(s));
                    if let Some(uses)=binding {self.model.bindings.insert(name.into(),uses.into());}
                    if let Some(place) = sees { self.model.sees.insert(name.into(), place); }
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
            Some("extension" | "runner") if s.bare => self.ext_decl(s),
            Some("extension") => {
                let Some(id) = self.block_id(s, false) else { return };
                let mut ext = Extension { id: id.clone(), says: None, facts: vec![], evidence: vec![], runner: None, loc: self.loc(s) };
                let strings = |c: &Stmt, from: usize| -> Option<Vec<String>> {
                    let v: Option<Vec<String>> = c.head[from..].iter().map(|t| if let Tok::Str(x) = &t.tok { Some(x.clone()) } else { None }).collect();
                    v.filter(|v| !v.is_empty())
                };
                for c in s.body.iter().flatten() {
                    match c.keyword() {
                        Some("says") => ext.says = self.text_fact(c),
                        Some("runner") => match word(c.head.get(1)) {
                            Some(k) if c.head.len() == 2 && RUNNERS.contains(&k) && ext.runner.is_none() => {
                                let command = if k == "bazel" { vec!["bazelisk".to_string()] } else { vec!["mav".to_string()] };
                                ext.runner = Some(Runner { kind: k.to_string(), command, runs: vec![], params: vec![], test_args: vec![], timeout_secs: 3600 });
                            }
                            _ => self.err(c.pos, "P104", format!("expected `runner bazel;` or `runner mav;`, once per extension")),
                        },
                        Some(k @ ("command" | "runs" | "param" | "test" | "timeout")) => {
                            let Some(r) = ext.runner.as_mut() else {
                                self.err(c.pos, "P104", format!("`{k}` configures a runner: declare `runner bazel;` or `runner mav;` first"));
                                continue;
                            };
                            match k {
                                "command" => match strings(c, 1) {
                                    Some(v) => r.command = v,
                                    None => self.err(c.pos, "P104", "`command` is the program and its leading arguments, each quoted: `command \"mise\" \"exec\" \"--\" \"bazelisk\";`"),
                                },
                                "test" => match strings(c, 1) {
                                    Some(v) if r.kind == "bazel" => r.test_args = v,
                                    _ => self.err(c.pos, "P104", "`test \"arg\"…;` gives a bazel runner's `bazel test` its extra arguments, each quoted: `test \"--config=testing\";`"),
                                },
                                "runs" => match (string(c.head.get(1)), c.head.len()) {
                                    (Some(g), 2) => r.runs.push(g.to_string()),
                                    _ => self.err(c.pos, "P104", "`runs` is one quoted glob of the files this runner runs"),
                                },
                                "param" => match (word(c.head.get(1)), strings(c, 2)) {
                                    (Some(n), Some(cmd)) if r.kind == "mav" => r.params.push((n.to_string(), cmd)),
                                    _ => self.err(c.pos, "P104", "`param <name> \"program\" \"arg\"…;` gives a mav flow parameter the output of a command"),
                                },
                                _ => match word(c.head.get(1)).and_then(duration_secs) {
                                    Some(n) if c.head.len() == 2 && n > 0 => r.timeout_secs = n,
                                    _ => self.err(c.pos, "P104", "`timeout` is a duration: `timeout 30min;`"),
                                },
                            }
                        }
                        Some("evidence") => match (string(c.head.get(1)), c.head.len()) {
                            (Some(p), 2) => ext.evidence.push(p.to_string()),
                            _ => self.err(c.pos, "P100", "`evidence` in an extension is one quoted pattern: `evidence \"**/__Snapshots__/{test}/*.png\";`"),
                        },
                        Some("fact") => {
                            let Some(name) = self.block_id(c, false) else { continue };
                            if CORE_RULE_FACTS.contains(&name.as_str()) {
                                self.err(c.pos, "P100", format!("`{name}` is a core fact of rules; an extension fact needs another name"));
                                continue;
                            }
                            if ext.facts.iter().any(|f| f.name == name) {
                                self.err(c.pos, "P100", format!("fact `{name}` is declared twice in extension `{id}`"));
                                continue;
                            }
                            let mut fields = vec![];
                            for f in c.body.iter().flatten() {
                                match self.binding(f, false) {
                                    Some(Binding::Typed { name, ty, value, value_tokens, line }) => fields.push(Field {
                                        name,
                                        ty,
                                        default: (!value.is_empty()).then_some(value),
                                        default_tokens: value_tokens,
                                        line,
                                    }),
                                    _ => self.err(f.pos, "P100", "a fact field is `name: Type;` (`T?` when it is optional)"),
                                }
                            }
                            ext.facts.push(FactDef { name, fields });
                        }
                        _ => self.err(c.pos, "P100", "an extension holds `says`, `fact <name> { … }`, `evidence \"…\";` and a `runner` with its settings"),
                    }
                }
                // Every `{field}` in an evidence pattern must be a field of one of its facts.
                for p in &ext.evidence {
                    for hole in p.split('{').skip(1).filter_map(|x| x.split_once('}')).map(|x| x.0) {
                        if !ext.facts.iter().any(|f| f.fields.iter().any(|fl| fl.name == hole)) {
                            self.err(s.pos, "P100", format!("evidence `{p}` uses `{{{hole}}}`, which no fact of `{id}` has"));
                        }
                    }
                }
                if ext.runner.as_ref().is_some_and(|r| r.runs.is_empty()) {
                    self.err(s.pos, "P104", format!("extension `{id}` has a runner but no `runs \"…\";`: say which files are its tests"));
                }
                comp.extensions.push(ext);
            }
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
                // exempt <path> because "<reason>";
                let path = match s.head.get(1).map(|t| &t.tok) {
                    Some(Tok::Word(w) | Tok::Str(w)) => Some(w.clone()),
                    _ => None,
                };
                match (path, word(s.head.get(2)), string(s.head.get(3)), s.head.len(), &s.body) {
                    (Some(path), Some("because"), Some(reason), 4, None) => {
                        if path.starts_with('/') || path.split('/').any(|seg| seg == ".." || seg == ".") {
                            return self.err(s.pos, "P010", format!("`{path}`: paths are relative to the repository root, without `.` or `..`"));
                        }
                        comp.exempt.push(Exempt { path, because: reason.to_string(), loc: self.loc(s) });
                    }
                    _ => self.err(
                        s.pos,
                        "P017",
                        "expected `exempt <path> because \"…\";`: an exemption always says why",
                    ),
                }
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
            Some("kind") => {
                let Some(id) = self.block_id(s, true) else { return };
                let mut values: Vec<String> = Vec::new();
                for c in s.body.iter().flatten() {
                    match (word(c.head.first()), c.head.len(), &c.body) {
                        (Some(v), 1, None) => {
                            if matches!(v, "none" | "true" | "false") {
                                self.err(c.pos, "P011", format!("`{v}` cannot be a value of kind `{id}`: it is a literal (`none`, `true`, `false`)"));
                                continue;
                            }
                            if !is_kebab(v) {
                                self.err(c.pos, "P011", format!("`{v}` is not a valid value of kind `{id}`: use kebab-case like `free` or `iphone-16`"));
                            }
                            if values.iter().any(|x| x == v) {
                                self.err(c.pos, "P015", format!("`{v}` is listed twice in kind `{id}`"));
                                continue;
                            }
                            values.push(v.to_string());
                        }
                        _ => self.err(c.pos, "P013", "a `kind` lists one value per fact: `free;`"),
                    }
                }
                comp.kinds.push(Kind { id, values, loc: self.loc(s) });
            }
            Some("shape") => self.err(
                s.pos,
                "P018",
                "`shape` is not part of Probata: nothing checks a shape's fields, so it would only restate the code. Name the values a rule decides with a `kind`, and the exact ones in its examples",
            ),
            Some("rule") if s.props.is_some() => {
                if let Some(r) = self.typed_rule(s, &comp.id) {
                    let parent = format!("{}/{}", comp.id, r.id);
                    comp.rules.push(r);
                    for child in s.body.iter().flatten().filter(|x|x.keyword()==Some("rule")) {
                        let index = comp.rules.len();
                        self.top(comp, child);
                        if let Some(r) = comp.rules.get_mut(index) { r.parent = Some(parent.clone()); }
                    }
                }
            }
            Some("rule") => {
                if let Some(mut r) = self.rule(s) {
                    // A local `rests on decision` names this component's.
                    for l in r.rests_on.iter_mut() {
                        if !l.path.contains('/') {
                            l.path = format!("{}/{}", comp.id, l.path);
                        }
                    }
                    comp.rules.push(r);
                }
            }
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
            Some("decision") => {
                if let Some(mut d) = self.decision(s) {
                    if let Some(l) = d.superseded_by.as_mut().filter(|l| !l.path.contains('/')) {
                        l.path = format!("{}/{}", comp.id, l.path);
                    }
                    comp.decisions.push(d);
                }
            }
            Some(k) => self.err(
                s.pos,
                "P016",
                format!("unknown declaration `{k}`: expected term, kind, rule, machine, decision, adr, method, runner, extension, uses, owns, exempt or depends on"),
            ),
            None => self.err(s.pos, "P016", "a declaration starts with a keyword"),
        }
    }

    /// Property entries → properties (a typed rule's body, an extension's settings).
    fn props(&mut self, items: &[syntax::Item], what: &str) -> Vec<crate::typed::Prop> {
        use crate::typed::{Prop, parse_value};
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

    /// `rule "Title": type { name: value … }`.
    fn typed_rule(&mut self, s: &Stmt, component: &str) -> Option<Rule> {
        let (title, ty) = match s.head.as_slice() {
            [_, Token { tok: Tok::Str(t), .. }, Token { tok: Tok::Punct(":"), .. }, Token { tok: Tok::Word(ty), .. }] => (t.clone(), Some(ty.clone())),
            [_, Token { tok: Tok::Str(t), .. }] => (t.clone(), None),
            _ => {
                self.err(s.pos, "P110", "a typed rule is `rule \"Title\": type { name: value … }`");
                return None;
            }
        };
        let id = crate::typed::slug(&title);
        if id.is_empty() {
            self.err(s.pos, "P110", format!("rule \"{title}\" needs a title with letters or digits: its id is the title's slug"));
            return None;
        }
        let props = self.props(s.props.as_deref().unwrap_or_default(), &format!("rule `{id}`"));
        let mut rests_on: Vec<Link> = vec![];
        if ty.is_none() {
            use crate::typed::PValue;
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
        }
        let mut props = props;
        let mut seen_in = None;
        if ty.is_none() {
            if let Some(i) = props.iter().position(|p| p.name == "seen in") {
                let p = props.remove(i);
                let pos = Pos { line: p.line, col: 1 };
                match &p.value {
                    crate::typed::PValue::Name(n) => match crate::places::Place::parse(n) {
                        Some(place) => seen_in = Some(place),
                        None => self.err(pos, "P131", format!("`{n}` is not a place: {}", crate::places::PLACES)),
                    },
                    _ => self.err(pos, "P131", format!("`seen in` takes a place, unquoted: {}", crate::places::PLACES)),
                }
            }
        }
        let judged = ty.as_deref().and_then(|name| crate::typed::builtin_judgement(name, &props));
        let mut scopes=vec![];
        for child in s.body.iter().flatten().filter(|x|x.keyword()==Some("scope")) {self.scope(&mut scopes,child);}
        Some(Rule {
            scopes,
            parent: None,
            has_children: s.body.iter().flatten().any(|x|x.keyword()==Some("rule")),
            id,
            trigger: None,
            does: vec![],
            says: None,
            because: None,
            decides: None,
            decides_line: 0,
            cases: vec![],
            otherwise: None,
            examples: vec![],
            judged,
            facts: vec![],
            watches: vec![],
            rests_on,
            title: Some(title),
            ty,
            props,
            seen_in,
            loc: self.loc(s),
        })
    }

    /// `extension <name> "<path>" [{ setting: value … }]`.
    fn ext_decl(&mut self, s: &Stmt) {
        let (Some(name), Some(path)) = (word(s.head.get(1)), string(s.head.get(2))) else {
            return self.err(s.pos, "P117", "an extension is declared as `extension <name> \"<path to its executable>\"`");
        };
        if !is_kebab(name) {
            return self.err(s.head[1].pos, "P117", format!("`{name}` is not a valid extension name: use kebab-case"));
        }
        if path.is_empty() || path.starts_with('/') || path.split('/').any(|seg| seg == ".." || seg == ".") {
            return self.err(s.pos, "P117", format!("`{path}`: an extension's path is relative to the root, without `.` or `..`"));
        }
        if s.keyword() == Some("runner") {
            if self.model.runners.contains_key(name) {
                return self.err(s.pos, "P119", format!("duplicate runner for `{name}`"));
            }
            let settings = self.props(s.props.as_deref().unwrap_or_default(), &format!("runner `{name}`"));
            let decl = ExtDecl { name: name.into(), path: path.into(), settings, loc: self.loc(s) };
            self.model.runners.insert(name.into(), decl);
            return;
        }
        if let Some(prev) = self.model.ext_decls.iter().find(|d| d.name == name) {
            let at = format!("{}:{}", prev.loc.file, prev.loc.line);
            return self.err(s.pos, "P117", format!("extension `{name}` is already declared at {at}"));
        }
        let settings = self.props(s.props.as_deref().unwrap_or_default(), &format!("extension `{name}`"));
        if let Some(p) = settings.iter().find(|p| p.name == "adequate") {
            if !matches!(&p.value, crate::typed::PValue::Name(w) | crate::typed::PValue::Text(w) if w == "required") {
                let pos = Pos { line: p.line, col: 1 };
                self.err(pos, "P117", format!("`adequate` of extension `{name}` can only be `required` (every rule of its types needs an adequate judgement); leave it out to keep each type's policy"));
            }
        }
        let decl = ExtDecl { name: name.to_string(), path: path.to_string(), settings, loc: self.loc(s) };
        self.model.ext_decls.push(decl);
    }

    fn trigger(&mut self, s: &Stmt, slot: &mut Option<Trigger>) {
        let kind = s.keyword().unwrap_or_default().to_string();
        if let Some(text) = self.text_fact(s) {
            if slot.is_some() {
                self.err(s.pos, "P030", "only one trigger (`when`, `while` or `if`) per rule or case");
            }
            *slot = Some(Trigger { kind, text });
        }
    }

    /// `verb;` or `verb "exact text";`
    fn outcome(&mut self, s: &Stmt) -> Option<Outcome> {
        let verb = s.keyword()?.to_string();
        match (s.head.len(), string(s.head.get(1)), &s.body) {
            (1, _, None) => Some(Outcome { verb, exact: None, line: s.pos.line }),
            (2, Some(t), None) => Some(Outcome { verb, exact: Some(t.to_string()), line: s.pos.line }),
            _ => {
                self.err(s.pos, "P031", format!("an outcome is `{verb};` or `{verb} \"exact text\";`"));
                None
            }
        }
    }

    /// `"prose"` or `name: Type = value` (with `allow_untyped_value`, the `= value` is required).
    fn binding(&mut self, s: &Stmt, in_example: bool) -> Option<Binding> {
        let h = if in_example { &s.head[1..] } else { &s.head[..] };
        if s.body.is_some() {
            return None;
        }
        if let ([t], true) = (h, in_example) {
            if let Tok::Str(text) = &t.tok {
                return Some(Binding::Prose { text: text.clone() });
            }
        }
        let name = word(h.first())?.to_string();
        // `name = value`: the type comes from the literal.
        if in_example && h.get(1).map(|t| &t.tok) == Some(&Tok::Punct("=")) {
            let value_tokens = h[2..].to_vec();
            let Some(ty) = crate::types::infer_type(&value_tokens) else {
                let msg = match value_tokens.as_slice() {
                    [Token { tok: Tok::Word(n), .. }, Token { tok: Tok::Word(u), .. }] if n.parse::<f64>().is_ok() => {
                        format!("`{name}`: write `{n}{u}` without a space; a unit is glued to its number")
                    }
                    [Token { tok: Tok::Word(w), .. }] => format!("`{name} = {w}`: a bare word is a kind value, and its kind cannot be inferred: write `{name}: Kind = {w};`"),
                    _ => format!("the type of `{name}` cannot be inferred from its value (a list needs one type for all its items): write `{name}: Type = value;`"),
                };
                self.err(s.pos, "P042", msg);
                return Some(Binding::Prose { text: String::new() });
            };
            let value = render::join(&value_tokens);
            return Some(Binding::Typed { name, ty, value, value_tokens, line: s.pos.line });
        }
        if h.get(1).map(|t| &t.tok) != Some(&Tok::Punct(":")) {
            return None;
        }
        let eq = h.iter().position(|t| t.tok == Tok::Punct("="));
        let ty_toks = &h[2..eq.unwrap_or(h.len())];
        if ty_toks.is_empty() {
            return None;
        }
        let value_tokens = eq.map(|e| h[e + 1..].to_vec()).unwrap_or_default();
        let value = render::join(&value_tokens);
        if in_example && value.is_empty() {
            self.err(s.pos, "P040", "a typed `given`/`expect` needs a value: `name: Type = value;`");
        }
        Some(Binding::Typed { name, ty: render::join(ty_toks), value, value_tokens, line: s.pos.line })
    }

    fn rule(&mut self, s: &Stmt) -> Option<Rule> {
        let id = self.block_id(s, false)?;
        let mut r = Rule {
            scopes:vec![],
            parent: None,
            has_children: false,
            id: id.clone(),
            trigger: None,
            does: vec![],
            says: None,
            because: None,
            decides: None,
            decides_line: 0,
            cases: vec![],
            otherwise: None,
            examples: vec![],
            judged: None,
            facts: vec![],
            watches: vec![],
            rests_on: vec![],
            title: None,
            ty: None,
            props: vec![],
            seen_in: None,
            loc: self.loc(s),
        };
        let mut judged_pos = None;
        let mut evidence = vec![];
        let mut criteria = vec![];
        let mut across = vec![];
        let mut sub_ids: HashSet<String> = HashSet::new();
        for c in s.body.iter().flatten() {
            let kw = c.keyword().unwrap_or_default();
            match kw {
                k if TRIGGERS.contains(&k) => self.trigger(c, &mut r.trigger),
                "does" => r.does.extend(self.text_fact(c)),
                "says" => {
                    if r.says.is_some() {
                        self.err(c.pos, "P032", "one `says` per rule");
                    }
                    r.says = self.text_fact(c);
                }
                "because" => {
                    if r.because.is_some() {
                        self.err(c.pos, "P032", "one `because` per rule: keep the reason short");
                    }
                    r.because = self.text_fact(c);
                }
                "rests" => match (word(c.head.get(1)), c.head.get(2).map(|t| &t.tok), c.head.len(), &c.body) {
                    (Some("on"), Some(Tok::Word(w)), 3, None) => {
                        if r.rests_on.iter().any(|l| &l.path == w) {
                            self.err(c.pos, "P096", format!("`rests on {w}` is already declared in rule `{id}`"));
                        } else {
                            r.rests_on.push(Link { path: w.clone(), line: c.pos.line });
                        }
                    }
                    _ => self.err(c.pos, "P096", "expected `rests on <decision>;` or `rests on <component>/<decision>;`"),
                },
                "watches" => match (c.head.get(1).map(|t| &t.tok), c.head.len(), &c.body) {
                    (Some(Tok::Word(p) | Tok::Str(p)), 2, None) => {
                        if p.starts_with('/') || p.split('/').any(|seg| seg == ".." || seg == ".") {
                            self.err(c.pos, "P010", format!("`{p}`: paths are relative to the repository root, without `.` or `..`"));
                        } else if !r.watches.iter().any(|l| &l.path == p) {
                            r.watches.push(Link { path: p.clone(), line: c.pos.line });
                        }
                    }
                    _ => self.err(c.pos, "P010", "`watches` takes one path: a file, a folder ending in `/`, or a glob (`watches \"app/routes/*.rs\";`)"),
                },
                "law" => self.err(
                    c.pos,
                    "P038",
                    "`law` is not part of Probata: no test could cite it. Write it as its own rule, `rule <name> { says \"…\"; because \"…\"; }`, and cite that",
                ),
                "decides" => match (word(c.head.get(1)), c.head.len(), &c.body) {
                    (Some(k), 2, None) => {
                        if r.decides.is_some() {
                            self.err(c.pos, "P032", "one `decides` per rule");
                        }
                        r.decides = Some(k.to_string());
                        r.decides_line = c.pos.line;
                    }
                    _ => self.err(c.pos, "P081", "`decides` names a kind: `decides Verdict;`"),
                },
                "case" => {
                    if r.otherwise.is_some() {
                        self.err(c.pos, "P033", "a `case` after `otherwise` never applies: the first case that matches wins");
                    }
                    let Some(cid) = self.block_id(c, false) else { continue };
                    if !sub_ids.insert(cid.clone()) {
                        self.err(c.pos, "P034", format!("`{cid}` is used twice in rule `{id}`"));
                    }
                    let mut case = Case { id: cid.clone(), trigger: None, outcome: None, loc: self.loc(c) };
                    for f in c.body.iter().flatten() {
                        match f.keyword() {
                            Some(k) if TRIGGERS.contains(&k) => self.trigger(f, &mut case.trigger),
                            Some(_) => {
                                if case.outcome.is_some() {
                                    self.err(f.pos, "P035", format!("case `{cid}` has more than one outcome"));
                                }
                                case.outcome = self.outcome(f);
                            }
                            None => self.err(f.pos, "P013", "a case holds a trigger and, in a rule that `decides`, one outcome"),
                        }
                    }
                    if case.trigger.is_none() {
                        self.err(c.pos, "P036", format!("case `{cid}` needs `when \"…\";` (or `while`/`if`)"));
                    }
                    r.cases.push(case);
                }
                "otherwise" => {
                    if r.otherwise.is_some() {
                        self.err(c.pos, "P032", "one `otherwise` per rule");
                    }
                    let tail = Stmt { head: c.head[1..].to_vec(), ..c.clone() };
                    if tail.head.is_empty() {
                        self.err(c.pos, "P031", "`otherwise` names an outcome: `otherwise allow;`");
                    } else {
                        r.otherwise = self.outcome(&tail);
                    }
                }
                "example" => {
                    let Some(eid) = self.block_id(c, false) else { continue };
                    if !sub_ids.insert(eid.clone()) {
                        self.err(c.pos, "P034", format!("`{eid}` is used twice in rule `{id}`"));
                    }
                    let mut ex = Example { id: eid.clone(), given: vec![], on: None, expect: vec![], loc: self.loc(c) };
                    for f in c.body.iter().flatten() {
                        match f.keyword() {
                            Some(k @ ("given" | "expect")) => match self.binding(f, true) {
                                Some(b) if k == "given" => ex.given.push(b),
                                Some(b) => ex.expect.push(b),
                                None => self.err(f.pos, "P040", format!("`{k}` takes `\"prose\"` or `name: Type = value`")),
                            },
                            Some("on") => {
                                if ex.on.is_some() {
                                    self.err(f.pos, "P032", format!("one `on` per example: `{eid}` already has one"));
                                }
                                ex.on = self.text_fact(f);
                            }
                            _ => self.err(f.pos, "P013", "an example holds `given`, `on` and `expect`"),
                        }
                    }
                    if ex.expect.is_empty() {
                        self.err(c.pos, "P041", format!("example `{eid}` needs at least one `expect`"));
                    }
                    r.examples.push(ex);
                }
                "judged" => {
                    match (word(c.head.get(1)), word(c.head.get(2)), c.head.len()) {
                        (Some("by"), Some(by), 3) if JUDGES.contains(&by) => {
                            r.judged = Some(Judgement { by: by.to_string(), ..Default::default() });
                        }
                        _ => self.err(c.pos, "P050", "expected `judged by capture;`, `video`, `agent` or `person`"),
                    }
                    judged_pos = Some(c.pos);
                }
                "evidence" => match (&c.head.get(1).map(|t| &t.tok), c.head.len()) {
                    (Some(Tok::Word(p) | Tok::Str(p)), 2) => evidence.push(p.clone()),
                    _ => self.err(c.pos, "P051", "`evidence` takes one path or glob: `evidence docs/captures/*.png;`"),
                },
                "across" => {
                    // across Kind;  or  across Kind: a | b;
                    let h = &c.head;
                    let kind = word(h.get(1));
                    let values: Vec<String> = h.iter().skip(3).filter_map(|t| word(Some(t)).map(str::to_string)).collect();
                    let ok = match h.len() {
                        2 => true,
                        n if n >= 4 => {
                            h[2].tok == Tok::Punct(":")
                                && h[3..].iter().enumerate().all(|(i, t)| {
                                    if i % 2 == 0 { matches!(t.tok, Tok::Word(_)) } else { t.tok == Tok::Punct("|") }
                                })
                                && h.len() % 2 == 0
                        }
                        _ => false,
                    };
                    match (kind, ok, &c.body) {
                        (Some(k), true, None) => across.push(Across { kind: k.to_string(), values, line: c.pos.line }),
                        _ => self.err(c.pos, "P052", "expected `across Kind;` or `across Kind: a | b;`"),
                    }
                }
                "criteria" => match &c.body {
                    Some(items) if c.head.len() == 1 => {
                        for it in items {
                            match (string(it.head.first()), it.head.len()) {
                                (Some(t), 1) => criteria.push(t.to_string()),
                                _ => self.err(it.pos, "P053", "each criterion is one quoted text: `\"…\";`"),
                            }
                        }
                    }
                    _ => self.err(c.pos, "P053", "expected `criteria { \"…\"; }`"),
                },
                "" => self.err(c.pos, "P013", "a rule fact starts with a keyword"),
                // Anything else may be a fact of an extension; the second pass resolves it.
                k => match (c.body.is_none(), parse_args(&c.head[1..])) {
                    (true, Some(args)) => r.facts.push(ExtFact { name: k.to_string(), args, line: c.pos.line }),
                    _ => self.err(
                        c.pos,
                        "P013",
                        format!("`{k}` is not a rule fact: expected when, while, if, does, says, because, decides, case, otherwise, example, judged by, evidence, across, criteria, watches, rests on, or a fact of an extension used as `{k} name: value, …;`"),
                    ),
                },
            }
        }
        if r.does.is_empty() && r.says.is_none() {
            self.err(s.pos, "P037", format!("rule `{id}` needs `does \"…\";` or `says \"…\";`"));
        }
        if !r.does.is_empty() && r.says.is_some() {
            self.warn(s.pos, "W101", format!("rule `{id}` has both `does` and `says`: `says` is for rules that are a statement, not an action"));
        }
        self.check_decision(&r, s.pos);
        match (&mut r.judged, judged_pos) {
            (Some(j), Some(p)) => {
                if criteria.is_empty() {
                    self.err(p, "P054", format!("rule `{id}` is judged but has no `criteria {{ \"…\"; }}`"));
                }
                if evidence.is_empty() && j.by != "person" {
                    self.err(p, "P055", format!("rule `{id}` is judged by {} but names no `evidence`", j.by));
                }
                j.evidence = evidence;
                j.criteria = criteria;
                j.across = across;
            }
            _ if !evidence.is_empty() || !criteria.is_empty() || !across.is_empty() => {
                self.warn(s.pos, "W103", format!("rule `{id}` has evidence or criteria but no `judged by`: nothing will judge them"));
            }
            _ => {}
        }
        Some(r)
    }

    /// Cases are either the named conditions of a rule (a test cites each one), or, under
    /// `decides <Kind>`, a decision table whose outcomes are contract. A table must carry exact
    /// text somewhere: verbs alone restate the rule's `does` and a test checks nothing more.
    fn check_decision(&mut self, r: &Rule, pos: Pos) {
        let id = &r.id;
        let Some(kind) = &r.decides else {
            for c in r.cases.iter().filter(|c| c.outcome.is_some()) {
                let at = Pos { line: c.loc.line, col: 1 };
                self.err(at, "P080", format!("case `{}` has an outcome, but rule `{id}` has no `decides <Kind>;` naming the verbs it may use. Without one, a case is a named condition: drop its outcome", c.id));
            }
            if r.otherwise.is_some() {
                self.err(pos, "P080", format!("rule `{id}` has `otherwise` but no `decides <Kind>;`: `otherwise` is the last row of a decision table"));
            }
            return;
        };
        for c in r.cases.iter().filter(|c| c.outcome.is_none()) {
            let at = Pos { line: c.loc.line, col: 1 };
            self.err(at, "P036", format!("case `{}` needs an outcome, a {kind}: rule `{id}` decides one in every case", c.id));
        }
        if r.cases.is_empty() {
            self.err(pos, "P039", format!("rule `{id}` decides a {kind} but has no case: drop `decides`, or add the cases it decides between"));
            return;
        }
        if r.otherwise.is_none() {
            self.warn(pos, "W102", format!("rule `{id}` has cases but no `otherwise`: what happens when none matches is unspecified"));
        }
        let outcomes: Vec<&Outcome> = r.cases.iter().filter_map(|c| c.outcome.as_ref()).chain(r.otherwise.as_ref()).collect();
        if outcomes.iter().any(|o| o.exact.is_some()) || outcomes.len() < r.cases.len() {
            return;
        }
        let case_verbs: BTreeSet<&str> = r.cases.iter().filter_map(|c| c.outcome.as_ref()).map(|o| o.verb.as_str()).collect();
        let msg = if case_verbs.len() == 1 {
            format!(
                "every case of rule `{id}` decides `{}` and no outcome carries exact text: these are conditions, not a decision. Drop `decides`, `otherwise` and the outcomes; each case stays a named condition a test cites",
                case_verbs.iter().next().unwrap()
            )
        } else {
            format!(
                "no outcome of rule `{id}` carries exact text, so the {kind} only names what each `does` would say: write one rule per outcome, or give the outcomes their exact text (`refuse \"…\";`)"
            )
        };
        self.err(Pos { line: r.decides_line, col: 1 }, "P039", msg);
    }

    /// `decision <id> { status …; says "…"; because "…"; considered "…"; superseded by <id>; }`
    fn adr(&mut self, s: &Stmt, component: &str) -> Option<Decision> {
        let (Some(id), Some(items)) = (word(s.head.get(1)), &s.props) else {
            self.err(s.pos, "P094", "expected an ADR with an identifier and a property block");
            return None;
        };
        if !is_kebab(id) {
            self.err(s.head[1].pos, "P011", "an ADR identifier must be kebab-case");
        }
        let mut d = Decision {
            id: id.into(), adr: true, status: "accepted".into(), supersedes: None, superseded_by: None,
            says: String::new(), because: String::new(), considered: vec![], loc: self.loc(s),
        };
        let mut seen = std::collections::BTreeSet::new();
        for item in items {
            if !seen.insert(&item.name) {
                self.err(item.pos, "P116", format!("duplicate ADR property `{}`", item.name));
                continue;
            }
            let value = item.value.first().map(|t| &t.tok);
            match (item.name.as_str(), value) {
                ("title", Some(Tok::Str(text))) => d.says = text.clone(),
                ("body", Some(Tok::Raw(text) | Tok::Str(text))) => d.because = text.clone(),
                ("supersedes", Some(Tok::Str(target))) if target.split('/').count() <= 2 && target.split('/').all(is_kebab) => {
                    let path = if target.contains('/') { target.clone() } else { format!("{component}/{target}") };
                    d.supersedes = Some(Link { path, line: item.pos.line });
                }
                ("supersedes", _) => self.err(item.pos, "P095", "supersedes expects one quoted decision identifier"),
                _ => self.err(item.pos, "P094", "an ADR holds title, body and optional supersedes as text"),
            }
        }
        if d.says.trim().is_empty() || d.because.trim().is_empty() {
            self.err(s.pos, "P094", format!("ADR `{id}` requires a nonblank title and body"));
        }
        Some(d)
    }

    fn decision(&mut self, s: &Stmt) -> Option<Decision> {
        let id = self.block_id(s, false)?;
        let mut d = Decision { adr: false, supersedes: None, id: id.clone(), status: String::new(), superseded_by: None, says: String::new(), because: String::new(), considered: vec![], loc: self.loc(s) };
        let (mut says, mut because) = (None, None);
        for c in s.body.iter().flatten() {
            match c.keyword() {
                Some("status") => match (word(c.head.get(1)), c.head.len(), &c.body) {
                    (Some(st), 2, None) if DECISION_STATUSES.contains(&st) && d.status.is_empty() => d.status = st.to_string(),
                    _ => self.err(c.pos, "P094", format!("expected one `status proposed;`, `accepted`, `rejected` or `superseded` in decision `{id}`")),
                },
                Some("says") => {
                    if says.is_some() {
                        self.err(c.pos, "P094", format!("one `says` per decision: `{id}` already has one"));
                    }
                    says = self.text_fact(c);
                }
                Some("because") => {
                    if because.is_some() {
                        self.err(c.pos, "P094", format!("one `because` per decision: `{id}` already has one"));
                    }
                    because = self.text_fact(c);
                }
                Some("considered") => d.considered.extend(self.text_fact(c)),
                Some("superseded") => match (word(c.head.get(1)), c.head.get(2).map(|t| &t.tok), c.head.len(), &c.body) {
                    (Some("by"), Some(Tok::Word(w)), 3, None) if d.superseded_by.is_none() => d.superseded_by = Some(Link { path: w.clone(), line: c.pos.line }),
                    _ => self.err(c.pos, "P095", "expected one `superseded by <decision>;`"),
                },
                _ => self.err(c.pos, "P094", "a decision holds `status`, `says`, `because`, `considered` and `superseded by`"),
            }
        }
        if d.status.is_empty() {
            self.err(s.pos, "P094", format!("decision `{id}` needs `status proposed;` (or `accepted`, `rejected`, `superseded`)"));
        }
        if says.is_none() || because.is_none() {
            self.err(s.pos, "P094", format!("decision `{id}` needs `says \"…\";` (what was decided) and `because \"…\";` (why)"));
        }
        match (d.status.as_str(), &d.superseded_by) {
            ("superseded", None) => self.err(s.pos, "P095", format!("decision `{id}` is superseded: name the decision that replaces it with `superseded by <decision>;`")),
            (st, Some(l)) if st != "superseded" && !st.is_empty() => {
                self.err(Pos { line: l.line, col: 1 }, "P095", format!("decision `{id}` is {st}, not superseded: drop `superseded by`, or make it `status superseded;`"))
            }
            _ => {}
        }
        d.says = says.unwrap_or_default();
        d.because = because.unwrap_or_default();
        Some(d)
    }

    fn machine(&mut self, s: &Stmt) -> Option<Machine> {
        let id = self.block_id(s, true)?;
        let mut m = Machine { id: id.clone(), states: vec![], transitions: vec![], loc: self.loc(s) };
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
            // event: a | b -> c [guard];
            let h = &c.head;
            let arrow = h.iter().position(|t| t.tok == Tok::Punct("->"));
            let ok = c.body.is_none() && word(h.first()).is_some() && h.get(1).map(|t| &t.tok) == Some(&Tok::Punct(":"));
            let (Some(arrow), true) = (arrow, ok) else {
                self.err(c.pos, "P062", "a machine holds `states …;` and transitions `event: from | from -> to [guard];`");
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
            .chain(comp.kinds.iter().map(|x| (x.id.as_str(), &x.loc)))
            .chain(comp.rules.iter().map(|x| (x.id.as_str(), &x.loc)))
            .chain(comp.machines.iter().map(|x| (x.id.as_str(), &x.loc)))
            .chain(comp.decisions.iter().map(|x| (x.id.as_str(), &x.loc)))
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

    // spec: language/duplicate-names-identify-both-declarations [unit]
    #[test]
    fn duplicate_id_reports_the_later_declaration() {
        let src = "component x;\n\nterm plan {\n  says \"A plan.\";\n}\n\nrule plan {\n  does \"make a [[plan]]\";\n}\n";
        assert_eq!(codes(src), ["P070@7: `x/plan` is already declared at x.probata:3"]);
    }

    #[test]
    fn a_state_can_be_initial_and_final() {
        let src = "component x;\n\nmachine M {\n  states idle*!, busy;\n  go: idle -> busy;\n  stop: busy -> idle;\n}\n";
        let (model, diags) = crate::analyze(&[("x.probata".into(), src.into())]);
        let idle = &model.components["x"].machines[0].states[0];
        assert!(idle.initial && idle.is_final, "{idle:?}");
        // `idle` is final, so `go` out of it is refused as for any final state.
        assert_eq!(diags.iter().map(|d| d.code).collect::<Vec<_>>(), ["P067"]);
    }

    #[test]
    fn duplicates_are_reported_once_and_not_added() {
        let src = "component x;\n\nkind Plan {\n  free;\n  free;\n}\n\nmachine M {\n  states a*, b!, b!;\n  go: a -> b;\n}\n\nrule r {\n  does \"r\";\n  example e {\n    given plan: Plan = free;\n    expect \"done\";\n  }\n}\n";
        let (model, diags) = crate::analyze(&[("x.probata".into(), src.into())]);
        let x = &model.components["x"];
        assert_eq!(x.kinds[0].values, ["free"]);
        assert_eq!(x.machines[0].states.len(), 2);
        assert_eq!(diags.iter().map(|d| d.code).collect::<Vec<_>>(), ["P015", "P060"]);
    }

    #[test]
    fn a_fact_declared_twice_is_reported_once_and_not_added() {
        let src = "component x;\n\nuses shots;\n\nextension shots {\n  fact shot {\n    name: Text;\n  }\n  fact shot {\n    name: Text;\n  }\n}\n\nrule r {\n  does \"r\";\n  shot name: \"a\";\n}\n";
        let (model, diags) = crate::analyze(&[("x.probata".into(), src.into())]);
        assert_eq!(model.components["x"].extensions[0].facts.len(), 1);
        assert_eq!(diags.iter().map(|d| d.code).collect::<Vec<_>>(), ["P100"]);
    }

    #[test]
    fn one_on_per_example() {
        let src = "component x;\n\nrule r {\n  does \"r\";\n  example e {\n    on \"first\";\n    on \"second\";\n    expect \"done\";\n  }\n}\n";
        assert_eq!(codes(src), ["P032@7: one `on` per example: `e` already has one"]);
    }

    #[test]
    fn kind_values_are_kebab_case_and_not_literals() {
        let src = "component x;\n\nkind Plan {\n  free;\n  Pro;\n  none;\n  true;\n  iphone-16;\n}\n\nrule r {\n  does \"r\";\n  example e {\n    given plan: Plan = free;\n    expect \"done\";\n  }\n}\n";
        let (model, diags) = crate::analyze(&[("x.probata".into(), src.into())]);
        assert_eq!(diags.iter().map(|d| (d.code, d.pos.line)).collect::<Vec<_>>(), [("P011", 5), ("P011", 6), ("P011", 7)]);
        assert_eq!(model.components["x"].kinds[0].values, ["free", "Pro", "iphone-16"]);
    }

    #[test]
    fn owns_keeps_where_it_is_declared() {
        let src = "component x;\n\nowns src/;\nowns not src/tests/;\n";
        let (model, _) = crate::analyze(&[("x.probata".into(), src.into())]);
        let x = &model.components["x"];
        assert_eq!((x.owns[0].path.as_str(), x.owns[0].loc.line), ("src/", 3));
        assert_eq!((x.owns_not[0].path.as_str(), x.owns_not[0].loc.line), ("src/tests/", 4));
    }

    #[test]
    fn a_case_without_decides_is_a_named_condition() {
        let src = "component x;\n\nrule stays-local {\n  does \"refuse a volume that is not local\";\n  case network {\n    when \"the volume is mounted over the network\";\n  }\n  case read-only {\n    when \"the volume is read-only\";\n  }\n}\n";
        let (model, diags) = crate::analyze(&[("x.probata".into(), src.into())]);
        assert!(diags.is_empty(), "{diags:?}");
        let r = &model.components["x"].rules[0];
        assert_eq!(r.cases.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["network", "read-only"]);
        assert!(r.cases.iter().all(|c| c.outcome.is_none()));
    }

    #[test]
    fn an_outcome_or_otherwise_without_decides_is_refused() {
        let src = "component x;\n\nrule r {\n  does \"r\";\n  case c {\n    when \"bad\";\n    refuse \"No.\";\n  }\n}\n";
        let got = codes(src);
        assert_eq!(got.len(), 1, "{got:?}");
        assert!(got[0].starts_with("P080@5: case `c` has an outcome"), "{got:?}");
        let src = "component x;\n\nrule r {\n  does \"r\";\n  case c {\n    when \"bad\";\n  }\n  otherwise allow;\n}\n";
        let got = codes(src);
        assert_eq!(got.len(), 1, "{got:?}");
        assert!(got[0].starts_with("P080@3: rule `r` has `otherwise`"), "{got:?}");
    }

    #[test]
    fn a_decision_without_exact_text_is_refused() {
        // One verb everywhere and no text: conditions, not a decision.
        let src = "component x;\n\nkind Check {\n  fail;\n  pass;\n}\n\nrule r {\n  does \"check\";\n  decides Check;\n  case a {\n    when \"a\";\n    fail;\n  }\n  case b {\n    when \"b\";\n    fail;\n  }\n  otherwise pass;\n}\n";
        let got = codes(src);
        assert_eq!(got.len(), 1, "{got:?}");
        assert!(got[0].starts_with("P039@10: every case of rule `r` decides `fail`") && got[0].contains("conditions, not a decision"), "{got:?}");
        // Several verbs and no text: one rule per outcome.
        let src = "component x;\n\nkind Verdict {\n  allow;\n  refuse;\n}\n\nrule r {\n  does \"decide\";\n  decides Verdict;\n  case a {\n    when \"a\";\n    refuse;\n  }\n  case b {\n    when \"b\";\n    allow;\n  }\n  otherwise allow;\n}\n";
        let got = codes(src);
        assert_eq!(got.len(), 1, "{got:?}");
        assert!(got[0].starts_with("P039@10:") && got[0].contains("write one rule per outcome"), "{got:?}");
        // Exact text in one outcome is enough.
        let fixed = src.replacen("    refuse;", "    refuse \"No.\";", 1);
        assert_eq!(codes(&fixed), Vec::<String>::new());
        // `decides` with no case.
        let src = "component x;\n\nkind Verdict {\n  allow;\n}\n\nrule r {\n  does \"decide\";\n  decides Verdict;\n}\n";
        let got = codes(src);
        assert!(got.iter().any(|d| d.starts_with("P039@") && d.contains("has no case")), "{got:?}");
    }

    #[test]
    fn law_and_shape_are_not_part_of_the_language() {
        let src = "component x;\n\nrule r {\n  says \"r\";\n  law \"never twice\";\n}\n";
        let got = codes(src);
        assert_eq!(got.len(), 1, "{got:?}");
        assert!(got[0].starts_with("P038@5: `law` is not part of Probata"), "{got:?}");
        let src = "component x;\n\nshape S {\n  a: Int;\n}\n";
        let got = codes(src);
        assert_eq!(got.len(), 1, "{got:?}");
        assert!(got[0].starts_with("P018@3: `shape` is not part of Probata"), "{got:?}");
    }
}
