// implements: clients
//! `probata lsp`: a language server over stdio.
//!
//! Every change re-analyses the whole workspace (the `.probata` files on disk, with the open
//! buffers in place of their files), so diagnostics, completion, hover and definitions always
//! agree with `probata check`. Specs are small; this stays fast.

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::path::{Path, PathBuf};

use lsp_server::{Connection, Message, Notification, Request, Response};
use serde_json::{Value, json};

use probata::diag::Severity;
use probata::model::{Loc, Model};

const TOP: &[&str] = &["component", "depends", "term", "rule", "machine", "adr", "boundary", "method", "runner", "exempt"];
const MACHINE: &[&str] = &["verify", "states"];

struct Server {
    /// Independent workspaces: every spec under one root is analysed together.
    roots: Vec<PathBuf>,
    /// Open buffers by path.
    open: BTreeMap<PathBuf, String>,
    /// The last model of each root.
    models: BTreeMap<PathBuf, Model>,
    /// Files that got diagnostics last time, to clear them.
    published: BTreeSet<PathBuf>,
}

// ---------- uris ----------

fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let mut out = Vec::new();
    let b = rest.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&rest[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    Some(PathBuf::from(String::from_utf8_lossy(&out).into_owned()))
}

fn path_to_uri(p: &Path) -> String {
    let mut s = String::from("file://");
    for c in p.to_string_lossy().chars() {
        match c {
            'A'..='Z' | 'a'..='z' | '0'..='9' | '/' | '-' | '_' | '.' | '~' => s.push(c),
            _ => {
                let mut buf = [0u8; 4];
                for b in c.encode_utf8(&mut buf).bytes() {
                    s.push_str(&format!("%{b:02X}"));
                }
            }
        }
    }
    s
}

// ---------- text helpers ----------

fn line_of(text: &str, line: u32) -> &str {
    text.lines().nth(line as usize).unwrap_or("")
}

// The parser counts Unicode scalars, while LSP defaults to UTF-16 code units.
fn scalar_column(line: &str, units: u32) -> u32 {
    let mut left = units as usize;
    line.chars().take_while(|c| {
        if c.len_utf16() > left { return false; }
        left -= c.len_utf16();
        true
    }).count() as u32
}

fn utf16_column(line: &str, col: u32) -> u32 {
    line.chars().take(col as usize).map(|c| c.len_utf16() as u32).sum()
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '/')
}

/// The word under (line, col), 0-based.
fn word_at(text: &str, line: u32, col: u32) -> Option<String> {
    let chars: Vec<char> = line_of(text, line).chars().collect();
    let col = (col as usize).min(chars.len());
    let mut s = col;
    while s > 0 && is_word(chars[s - 1]) {
        s -= 1;
    }
    let mut e = col;
    while e < chars.len() && is_word(chars[e]) {
        e += 1;
    }
    (s < e).then(|| chars[s..e].iter().collect())
}

/// Text before the cursor with strings and comments blanked, so braces inside them do not count.
fn code_before(text: &str, line: u32, col: u32) -> String {
    let mut out = String::new();
    let mut multiline = false;
    for (i, l) in text.lines().enumerate() {
        let l: String = if i as u32 == line { l.chars().take(col as usize).collect() } else { l.to_string() };
        let mut in_str = false;
        let mut esc = false;
        let mut chars = l.chars();
        while let Some(c) = chars.next() {
            if !in_str && c == '"' && chars.as_str().starts_with("\"\"") {
                chars.next();
                chars.next();
                multiline = !multiline;
                out.push('"');
                continue;
            }
            if multiline {
                out.push(' ');
                continue;
            }
            if in_str {
                out.push(if c == '"' && !esc { in_str = false; '"' } else { ' ' });
                esc = c == '\\' && !esc;
                continue;
            }
            match c {
                '#' => break,
                '"' => {
                    in_str = true;
                    out.push('"');
                }
                _ => out.push(c),
            }
        }
        if i as u32 == line {
            break;
        }
        out.push('\n');
    }
    out
}

/// Heads of the blocks open at the cursor (outermost first), and the fact typed so far.
fn context(text: &str, line: u32, col: u32) -> (Vec<Vec<String>>, String) {
    let code = code_before(text, line, col);
    let mut stack: Vec<Vec<String>> = vec![];
    let mut current = String::new();
    for c in code.chars() {
        match c {
            '{' => {
                stack.push(current.split_whitespace().map(str::to_string).collect());
                current.clear();
            }
            '}' => {
                stack.pop();
                current.clear();
            }
            ';' => current.clear(),
            _ => current.push(c),
        }
    }
    (stack, current.trim_start().to_string())
}

fn component_of(text: &str) -> Option<String> {
    let code = code_before(text, u32::MAX, 0);
    let mut words = code.split(|c: char| c.is_whitespace() || c == ';').filter(|w| !w.is_empty());
    (words.next() == Some("component")).then(|| words.next().map(str::to_string)).flatten()
}

// ---------- model lookups ----------

/// What a name refers to: (markdown, location).
fn describe(model: &Model, comp: &str, name: &str) -> Option<(String, Loc)> {
    // A local `Machine/event` reads as this component's.
    let full;
    let name = match name.split_once('/') {
        Some((first, _)) if !model.components.contains_key(first) => {
            full = format!("{comp}/{name}");
            full.as_str()
        }
        _ => name,
    };
    // `comp/Machine/event`: the transition.
    if let [c, m, e] = name.split('/').collect::<Vec<_>>().as_slice() {
        if let Some(mach) = model.components.get(*c).and_then(|c| c.machines.iter().find(|x| x.id == *m)) {
            let ts: Vec<String> = mach
                .transitions
                .iter()
                .filter(|t| t.event == *e)
                .map(|t| format!("`{} -> {}`{}", t.from.join(" | "), t.to, t.guard.as_ref().map(|g| format!(" [{g}]")).unwrap_or_default()))
                .collect();
            let first = mach.transitions.iter().find(|t| t.event == *e)?;
            return Some((format!("**transition** `{name}`\n\n{}", ts.join("\n\n")), first.loc.clone()));
        }
    }
    let (cid, local) = match name.split_once('/') {
        Some((c, n)) => (c, n),
        None => (comp, name),
    };
    let c = model.components.get(cid)?;
    if let Some(t) = c.terms.iter().find(|x| x.id == local) {
        return Some((format!("**term** `{}/{}`\n\n{}", c.id, t.id, t.says), t.loc.clone()));
    }
    if let Some(m) = c.machines.iter().find(|x| x.id == local) {
        let st: Vec<String> = m.states.iter().map(|s| format!("{}{}{}", s.id, if s.initial { "*" } else { "" }, if s.is_final { "!" } else { "" })).collect();
        return Some((format!("**machine** `{}/{}`\n\n{}", c.id, m.id, st.join(", ")), m.loc.clone()));
    }
    if let Some(r) = c.rules.iter().find(|x| x.id == local) {
        let mut md = format!("**rule** `{}/{}`\n\n", c.id, r.id);
        md.push_str(&r.title);
        let props = probata::rules::props_json(&r.props);
        for key in ["when", "then"] {
            let value = probata::rules::step_text(&props, key);
            if !value.is_empty() {
                md.push_str(&format!("\n\n**{key}** {value}"));
            }
        }
        if let Some(methods) = r.methods() {
            md.push_str(&format!("\n\n**verify** {}", methods.collect::<Vec<_>>().join(", ")));
        }
        return Some((md, r.loc.clone()));
    }
    if let Some(d) = c.decisions.iter().find(|x| x.id == local) {
        return Some((format!("**ADR** `{}/{}` ({})\n\n{}", c.id, d.id, d.status, d.title), d.loc.clone()));
    }
    // A machine state.
    for m in &c.machines {
        if let Some(s) = m.states.iter().find(|s| s.id == local) {
            return Some((format!("**state** `{}` of machine `{}/{}`", s.id, c.id, m.id), m.loc.clone()));
        }
    }
    None
}

// Only resolve methods in method slots: a rule and a method can share the same name.
fn in_verify_list(code: &str) -> Option<&str> {
    let (prefix, items) = code.rsplit_once('[')?;
    let owner = prefix.trim_end().strip_suffix(':')?.split_whitespace().last()?;
    (owner == "verify" && !items.contains(']')).then_some(items)
}

fn symbol_at(model: &Model, comp: &str, path: &Path, text: &str, line: u32, col: u32) -> Option<(String, Loc)> {
    let prefix = code_before(text, line, col);
    let current = prefix.rsplit([';', '{', '}']).next()?.trim_start();
    if current.starts_with("rule \"") && current.matches('"').count() == 1 {
        let rule = model.components.get(comp)?.rules.iter().find(|r| r.loc.line == line + 1
            && Path::new(&r.loc.file) == path)?;
        return describe(model, comp, &rule.id);
    }
    let word = word_at(text, line, col)?;
    if in_verify_list(&prefix).is_some() || matches!(current.split_whitespace().next(), Some("runner" | "method")) {
        return method_symbol(model, &word);
    }
    describe(model, comp, &word)
}

/// Everything a `[[…]]` reference can name from `comp`: local names bare, others qualified.
fn reference_targets(model: &Model, comp: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    for c in model.components.values() {
        let q = |id: &str| if c.id == comp { id.to_string() } else { format!("{}/{id}", c.id) };
        for r in &c.rules {
            out.push((q(&r.id), "rule".to_string()));
        }
        for t in &c.terms {
            out.push((q(&t.id), "term".to_string()));
        }
        for m in &c.machines {
            out.push((q(&m.id), "machine".to_string()));
            let mut events: Vec<&str> = m.transitions.iter().map(|t| t.event.as_str()).collect();
            events.dedup();
            for e in events {
                out.push((q(&format!("{}/{e}", m.id)), "transition".to_string()));
            }
        }
    }
    out
}

// ---------- feature files ----------

fn is_feature(p: &Path) -> bool {
    p.extension().is_some_and(|e| e == "feature")
}

/// The component a feature file is, or the one its `@spec:` tag names.
fn component_of_file<'m>(model: &'m Model, path: &Path) -> Option<&'m str> {
    model.components.values().find(|c| c.files.iter().any(|f| Path::new(f) == path)).map(|c| c.id.as_str())
}

/// The keys a description may carry.
const FEATURE_KEYS: [&str; 5] = ["Rests on:", "Criteria:", "Crosses:", "Assets:", "Evidence:"];

/// Where the cursor is in a `.feature` file.
#[derive(Debug, PartialEq)]
enum Spot {
    /// In a tag line: the tag typed so far, without `@`.
    Tag(String),
    /// In a description, at the start of a line: what is typed, and whether the description is a `Rule`'s.
    Key { typed: String, rule: bool },
    /// In a description after `Key:`: the key in lowercase and what is typed after it.
    Value { key: String, typed: String },
    /// Anywhere else: steps, titles, tables.
    Prose,
}

const STEPS: [&str; 6] = ["Given ", "When ", "Then ", "And ", "But ", "* "];
const HEADERS: [&str; 8] = ["Feature:", "Rule:", "Scenario:", "Scenario Outline:", "Scenario Template:", "Example:", "Background:", "Examples:"];

fn spot(text: &str, line: u32, col: u32) -> Spot {
    let before: String = line_of(text, line).chars().take(col as usize).collect();
    let trimmed = before.trim_start();
    if trimmed.starts_with('@') {
        let token = trimmed.rsplit(char::is_whitespace).next().unwrap_or("");
        return Spot::Tag(token.trim_start_matches('@').to_string());
    }
    if trimmed.starts_with(['|', '#']) || STEPS.iter().any(|k| trimmed.starts_with(k)) || HEADERS.iter().any(|h| trimmed.starts_with(h)) {
        return Spot::Prose;
    }
    // A description is the text between a title and its first step.
    let mut rule = false;
    let lines: Vec<&str> = text.lines().collect();
    let mut found = false;
    for l in lines[..(line as usize).min(lines.len())].iter().rev() {
        let t = l.trim();
        if STEPS.iter().any(|k| t.starts_with(k)) || t.starts_with('|') || t.starts_with("\"\"\"") {
            return Spot::Prose;
        }
        if let Some(h) = HEADERS.iter().find(|h| t.starts_with(**h)) {
            rule = *h == "Rule:";
            found = !matches!(*h, "Background:" | "Examples:");
            break;
        }
    }
    if !found {
        return Spot::Prose;
    }
    match trimmed.split_once(':') {
        Some((key, typed)) => Spot::Value { key: key.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase(), typed: typed.trim_start().to_string() },
        None => Spot::Key { typed: trimmed.to_string(), rule },
    }
}

/// The ADRs a feature may cite from `comp`: its own bare, those of what it depends on qualified.
fn decisions_for(model: &Model, comp: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    for c in model.components.values() {
        let local = c.id == comp;
        if !local && !model.components.get(comp).is_some_and(|here| here.depends.iter().any(|d| d.component == c.id)) {
            continue;
        }
        for d in c.decisions.iter().filter(|d| d.status == "accepted") {
            out.push((if local { d.id.clone() } else { format!("{}/{}", c.id, d.id) }, d.title.clone()));
        }
    }
    out
}

/// Completions in a `.feature` file: (label, detail).
fn feature_completion(model: &Model, path: &Path, text: &str, line: u32, col: u32) -> Vec<(String, String)> {
    let comp = component_of_file(model, path).unwrap_or_default();
    let methods = || model.methods.keys().map(|m| (m.clone(), "verification method".to_string()));
    match spot(text, line, col) {
        Spot::Tag(typed) => match typed.split_once(':') {
            Some(("decision", _)) => decisions_for(model, comp).into_iter().map(|(id, title)| (id, format!("decision: {title}"))).collect(),
            Some(("spec", _)) => model.components.keys().map(|c| (format!("{c}."), "component".to_string())).collect(),
            Some(_) => vec![],
            None => methods().chain(["decision:", "id:", "spec:"].map(|k| (k.to_string(), "keyword".to_string()))).collect(),
        },
        Spot::Key { rule, .. } => {
            let mut keys: Vec<&str> = FEATURE_KEYS.to_vec();
            if rule {
                keys.extend(["When:", "Then:"]);
            }
            keys.into_iter().map(|k| (k.to_string(), "keyword".to_string())).collect()
        }
        Spot::Value { key, .. } if key == "rests on" => decisions_for(model, comp).into_iter().map(|(id, title)| (id, format!("decision: {title}"))).collect(),
        Spot::Value { key, .. } if key == "crosses" => {
            let mut out = vec![];
            for c in model.components.values().filter(|c| c.id == comp || model.components.get(comp).is_some_and(|h| h.depends.iter().any(|d| d.component == c.id))) {
                for b in &c.boundaries {
                    for (kind, name) in probata::boundaries::crossings(b) {
                        let id = if c.id == comp { format!("{}/{name}", b.id) } else { format!("{}/{}/{name}", c.id, b.id) };
                        out.push((id, format!("{kind} of boundary {}", b.id)));
                    }
                }
            }
            out
        }
        _ => vec![],
    }
}

/// What a method is, as hover and definition say it.
fn method_symbol(model: &Model, word: &str) -> Option<(String, Loc)> {
    let loc = model.methods.get(word)?;
    let detail = match (word, model.runners.get(word)) {
        ("manual", _) => "Manual reminder. No recorded verdict.".to_string(),
        _ if model.judged.contains_key(word) => {
            let j = &model.judged[word];
            format!("Judgment: {} judged by {}. Record it with `probata judge --method {word} --by {}`.", j.kind, j.by, j.by)
        }
        (_, Some(runner)) => format!("Runner: `{}`", runner.path),
        _ => "No runner configured.".to_string(),
    };
    Some((format!("**method** `{word}`\n\n{detail}"), loc.clone()))
}

/// What the tag or the `Rests on:` value under the cursor of a `.feature` file names.
fn feature_symbol(model: &Model, path: &Path, text: &str, line: u32, col: u32) -> Option<(String, Loc)> {
    let comp = component_of_file(model, path).unwrap_or_default();
    let row = line_of(text, line);
    let trimmed = row.trim_start();
    let chars: Vec<char> = row.chars().collect();
    let at = (col as usize).min(chars.len());
    if trimmed.starts_with('@') {
        let start = chars[..at].iter().rposition(|c| c.is_whitespace()).map_or(0, |i| i + 1);
        let end = chars[at..].iter().position(|c| c.is_whitespace()).map_or(chars.len(), |i| at + i);
        let token: String = chars[start..end].iter().collect();
        let token = token.trim_start_matches('@');
        return match token.split_once(':') {
            Some(("decision", id)) => describe(model, comp, id),
            Some(("spec", spec)) => spec.split_once('.').and_then(|(c, name)| describe(model, c, name)),
            Some(_) => None,
            None => method_symbol(model, token),
        };
    }
    let (key, value) = trimmed.split_once(':')?;
    (key.trim().eq_ignore_ascii_case("rests on")).then(|| describe(model, comp, value.trim())).flatten()
}

// ---------- server ----------

impl Server {
    /// The root a file belongs to: the longest configured root that contains it, else its folder.
    fn root_of(&self, p: &Path) -> PathBuf {
        self.roots
            .iter()
            .filter(|r| p.starts_with(r))
            .max_by_key(|r| r.components().count())
            .cloned()
            .unwrap_or_else(|| p.parent().map(Path::to_path_buf).unwrap_or_default())
    }

    fn files_of(&self, root: &Path) -> Vec<PathBuf> {
        let mut set: BTreeSet<PathBuf> = probata::spec_files(&[root.to_path_buf()])
            .into_iter()
            .filter(|p| self.root_of(p) == root)
            .collect();
        set.extend(
            self.open.keys().filter(|p| p.extension().is_some_and(|e| e == "probata" || e == "feature") && self.root_of(p) == root).cloned(),
        );
        set.into_iter().collect()
    }

    fn model_for(&self, p: &Path) -> Option<&Model> {
        self.models.get(&self.root_of(p))
    }

    fn text(&self, p: &Path) -> Option<String> {
        self.open.get(p).cloned().or_else(|| std::fs::read_to_string(p).ok())
    }

    fn reanalyze(&mut self, conn: &Connection) -> Result<(), Box<dyn Error + Sync + Send>> {
        let mut groups: BTreeSet<PathBuf> = self.roots.iter().cloned().collect();
        groups.extend(self.open.keys().map(|p| self.root_of(p)));
        let mut by_file: BTreeMap<PathBuf, Vec<Value>> = BTreeMap::new();
        for root in groups {
            let files = self.files_of(&root);
            let sources: Vec<(String, String)> =
                files.iter().filter_map(|p| self.text(p).map(|t| (p.display().to_string(), t))).collect();
            let (model, diags) = probata::analyze(&sources);
            self.models.insert(root.clone(), model);
            by_file.extend(files.iter().map(|p| (p.clone(), vec![])));
            self.collect(&sources, diags, &mut by_file);
        }
        self.publish(conn, by_file)
    }

    fn collect(&self, sources: &[(String, String)], diags: Vec<probata::diag::Diagnostic>, by_file: &mut BTreeMap<PathBuf, Vec<Value>>) {
        for d in diags {
            let p = PathBuf::from(&d.file);
            let text = sources.iter().find(|(n, _)| *n == d.file).map(|(_, t)| t.as_str()).unwrap_or("");
            let line = d.pos.line.saturating_sub(1);
            let col = d.pos.col.saturating_sub(1);
            let row = line_of(text, line);
            let len = row.chars().count() as u32;
            let end = if d.pos.col <= 1 { len } else { (col + 1).max(word_at(text, line, col).map_or(col + 1, |w| col + w.chars().count() as u32)) };
            let col = utf16_column(row, col);
            let end = utf16_column(row, end);
            by_file.entry(p).or_default().push(json!({
                "range": { "start": { "line": line, "character": col }, "end": { "line": line, "character": end.max(col + 1) } },
                "severity": if d.severity == Severity::Error { 1 } else { 2 },
                "code": d.code,
                "source": "probata",
                "message": d.message,
            }));
        }
    }

    fn publish(&mut self, conn: &Connection, mut by_file: BTreeMap<PathBuf, Vec<Value>>) -> Result<(), Box<dyn Error + Sync + Send>> {
        for p in std::mem::take(&mut self.published) {
            by_file.entry(p).or_default();
        }
        for (p, ds) in by_file {
            if !ds.is_empty() {
                self.published.insert(p.clone());
            }
            conn.sender.send(Message::Notification(Notification::new(
                "textDocument/publishDiagnostics".into(),
                json!({ "uri": path_to_uri(&p), "diagnostics": ds }),
            )))?;
        }
        Ok(())
    }

    fn completion(&self, model: &Model, text: &str, line: u32, col: u32) -> Vec<Value> {
        let (stack, fact) = context(text, line, col);
        let comp = component_of(text).unwrap_or_default();
        let to_items = |items: Vec<(String, String)>| -> Vec<Value> {
            items
                .into_iter()
                .map(|(label, detail)| {
                    let kind = if detail == "keyword" { 14 } else if detail.contains("value") || detail == "state" { 20 } else { 7 };
                    json!({ "label": label, "detail": detail, "kind": kind })
                })
                .collect()
        };
        // Inside `[[…` in a text: everything a reference can name.
        let raw: String = line_of(text, line).chars().take(col as usize).collect();
        if raw.rfind("[[").is_some_and(|o| raw.rfind("]]").is_none_or(|c| c < o)) {
            return to_items(reference_targets(model, &comp));
        }
        // Unlike classic facts, properties need no semicolon between them.
        let head = stack.last().map(|h| h.join(" ")).unwrap_or_default();
        let method_rule = head.starts_with("rule \"") && head.ends_with('"');
        if method_rule || head.starts_with("adr ") {
            let code = code_before(text, line, col);
            let body = code.rsplit('{').next().unwrap_or("");
            if method_rule && let Some(items) = in_verify_list(body) {
                let used: BTreeSet<_> = items.split(',').map(str::trim).collect();
                return to_items(model.methods.keys().filter(|n| !used.contains(n.as_str()))
                    .map(|n| (n.clone(), "verification method".into())).collect());
            }
            if body.matches('"').count() % 2 != 0 { return vec![]; }
            let mut keys = if method_rule { vec!["given", "when", "then", "examples", "verify", "criteria", "evidence", "assets", "crosses"] } else { vec!["title", "body", "supersedes"] };
            if method_rule {
                let mut decisions = vec![];
                for c in model.components.values() {
                    let local = c.id == comp;
                    if !local && !model.components.get(&comp).is_some_and(|here| here.depends.iter().any(|d| d.component == c.id)) {
                        continue;
                    }
                    for d in c.decisions.iter().filter(|d| d.status == "accepted") {
                        let id = if local { d.id.clone() } else { format!("{}/{}", c.id, d.id) };
                        decisions.push((format!("\"{id}\""), d.title.clone()));
                    }
                }
                if let Some((before, after)) = body.rsplit_once('[')
                    && before.trim_end().strip_suffix(':').is_some_and(|s| s.trim_end().ends_with("rests on"))
                    && !after.contains(']')
                {
                    return to_items(decisions);
                }
                if !decisions.is_empty() { keys.push("rests on"); }
            }
            return to_items(keys.into_iter().filter(|key| {
                !body.match_indices(':').any(|(i, _)| body[..i].trim_end().ends_with(*key))
            }).map(|key| (format!("{key}:"), "keyword".into())).collect());
        }
        if head.starts_with("machine ") && let Some(items) = in_verify_list(&code_before(text, line, col)) {
            let used: BTreeSet<_> = items.split(',').map(str::trim).collect();
            return to_items(model.methods.keys().filter(|n| !used.contains(n.as_str())).map(|n| (n.clone(), "verification method".into())).collect());
        }
        let words: Vec<&str> = fact.split_whitespace().collect();
        let typing_new_word = fact.is_empty() || !fact.ends_with(char::is_whitespace);
        let head = |i: usize| stack.get(i).and_then(|h| h.first()).map(String::as_str);
        let block = stack.last().and_then(|h| h.first()).map(String::as_str);
        let kw = |list: &[&str]| -> Vec<(String, String)> { list.iter().map(|k| (k.to_string(), "keyword".to_string())).collect() };

        let first = words.first().copied().unwrap_or("");
        let nwords = words.len() - usize::from(typing_new_word && !fact.is_empty());
        let items: Vec<(String, String)> = match (block, first, nwords) {
            // Starting a fact: keywords of the block.
            (_, _, 0) => match block {
                None => kw(TOP),
                Some("machine") => kw(MACHINE),
                Some("term") => kw(&["says"]),
                _ => vec![],
            },
            (None, "depends", 1) => kw(&["on"]),
            (None, "depends", 2) => model.components.keys().filter(|c| **c != comp).map(|c| (c.clone(), "component".to_string())).collect(),
            (Some("machine"), _, _) if fact.contains(':') => {
                let m = head(stack.len() - 1).and(stack.last().and_then(|h| h.get(1))).and_then(|id| {
                    model.components.get(&comp)?.machines.iter().find(|m| &m.id == id)
                });
                m.map(|m| m.states.iter().map(|s| (s.id.clone(), "state".to_string())).collect()).unwrap_or_default()
            }
            _ => vec![],
        };
        to_items(items)
    }

    fn handle(&mut self, conn: &Connection, req: Request) -> Result<(), Box<dyn Error + Sync + Send>> {
        let p = &req.params;
        let path = p["textDocument"]["uri"].as_str().and_then(uri_to_path);
        let (line, col) = (p["position"]["line"].as_u64().unwrap_or(0) as u32, p["position"]["character"].as_u64().unwrap_or(0) as u32);
        let text = path.as_ref().and_then(|p| self.text(p)).unwrap_or_default();
        let col = scalar_column(line_of(&text, line), col);
        let comp = component_of(&text).unwrap_or_default();
        let empty = Model::default();
        let model = path.as_ref().and_then(|p| self.model_for(p)).unwrap_or(&empty);
        let result = match req.method.as_str() {
            "textDocument/formatting" if path.as_deref().is_some_and(is_feature) => Value::Null,
            "textDocument/formatting" => {
                let parsed = probata::syntax::parse(&text);
                if parsed.errors.is_empty() {
                    let out = probata::fmt::format(&parsed);
                    let lines = text.bytes().filter(|&b| b == b'\n').count();
                    let end = text.rsplit('\n').next().unwrap_or("").encode_utf16().count();
                    json!([{ "range": { "start": { "line": 0, "character": 0 }, "end": { "line": lines, "character": end } }, "newText": out }])
                } else {
                    Value::Null
                }
            }
            "textDocument/completion" if path.as_deref().is_some_and(is_feature) => {
                let items = feature_completion(model, path.as_deref().unwrap_or(Path::new("")), &text, line, col);
                json!({ "isIncomplete": false, "items": items.into_iter().map(|(label, detail)| json!({ "label": label, "detail": detail, "kind": if detail == "keyword" { 14 } else { 7 } })).collect::<Vec<_>>() })
            }
            "textDocument/completion" => json!({ "isIncomplete": false, "items": self.completion(model, &text, line, col) }),
            "textDocument/hover" if path.as_deref().is_some_and(is_feature) => match path.as_deref().and_then(|file| feature_symbol(model, file, &text, line, col)) {
                Some((md, _)) => json!({ "contents": { "kind": "markdown", "value": md } }),
                None => Value::Null,
            },
            "textDocument/definition" if path.as_deref().is_some_and(is_feature) => match path.as_deref().and_then(|file| feature_symbol(model, file, &text, line, col)) {
                Some((_, loc)) => {
                    let l = loc.line.saturating_sub(1);
                    json!({ "uri": path_to_uri(Path::new(&loc.file)), "range": { "start": { "line": l, "character": 0 }, "end": { "line": l, "character": 0 } } })
                }
                None => Value::Null,
            },
            "textDocument/hover" => match path.as_deref().and_then(|file| symbol_at(model, &comp, file, &text, line, col)) {
                Some((md, _)) => json!({ "contents": { "kind": "markdown", "value": md } }),
                None => Value::Null,
            },
            "textDocument/definition" => match path.as_deref().and_then(|file| symbol_at(model, &comp, file, &text, line, col)) {
                Some((_, loc)) => {
                    let l = loc.line.saturating_sub(1);
                    json!({ "uri": path_to_uri(Path::new(&loc.file)), "range": { "start": { "line": l, "character": 0 }, "end": { "line": l, "character": 0 } } })
                }
                None => Value::Null,
            },
            _ => Value::Null,
        };
        conn.sender.send(Message::Response(Response::new_ok(req.id, result)))?;
        Ok(())
    }
}

pub fn run() -> Result<(), Box<dyn Error + Sync + Send>> {
    let (conn, io) = Connection::stdio();
    let caps = json!({
        "textDocumentSync": { "openClose": true, "change": 1, "save": true },
        "documentFormattingProvider": true,
        "completionProvider": { "triggerCharacters": [" ", ":", "|", "/", "[", ","] },
        "hoverProvider": true,
        "definitionProvider": true,
    });
    let init = conn.initialize(caps)?;
    let root = init["workspaceFolders"][0]["uri"]
        .as_str()
        .or_else(|| init["rootUri"].as_str())
        .and_then(uri_to_path);
    // `initializationOptions.roots`: folders (relative to the workspace) that are independent spec
    // workspaces. Without it, the whole workspace is one.
    let mut roots: Vec<PathBuf> = init["initializationOptions"]["roots"]
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str()).filter_map(|r| root.as_ref().map(|w| w.join(r))).collect())
        .unwrap_or_default();
    if roots.is_empty() {
        roots.extend(root);
    }
    let mut s = Server { roots, open: BTreeMap::new(), models: BTreeMap::new(), published: BTreeSet::new() };
    s.reanalyze(&conn)?;
    for msg in &conn.receiver {
        match msg {
            Message::Request(req) => {
                if conn.handle_shutdown(&req)? {
                    break;
                }
                s.handle(&conn, req)?;
            }
            Message::Notification(n) => {
                let path = n.params["textDocument"]["uri"].as_str().and_then(uri_to_path);
                match (n.method.as_str(), path) {
                    ("textDocument/didOpen", Some(p)) => {
                        s.open.insert(p, n.params["textDocument"]["text"].as_str().unwrap_or("").to_string());
                    }
                    ("textDocument/didChange", Some(p)) => {
                        if let Some(t) = n.params["contentChanges"].as_array().and_then(|c| c.last()).and_then(|c| c["text"].as_str()) {
                            s.open.insert(p, t.to_string());
                        }
                    }
                    ("textDocument/didClose", Some(p)) => {
                        s.open.remove(&p);
                    }
                    ("textDocument/didSave", _) | ("workspace/didChangeWatchedFiles", _) => {}
                    _ => continue,
                }
                s.reanalyze(&conn)?;
            }
            Message::Response(_) => {}
        }
    }
    // The writer thread ends only when every sender is gone.
    drop(conn);
    io.join()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_tracks_blocks_and_ignores_braces_in_strings() {
        let text = "component x;\nrule \"R\" {\n  then: \"a { b\"\n  rule \"C\" {\n    ";
        let (stack, fact) = context(text, 4, 4);
        assert_eq!(stack.len(), 2, "{stack:?}");
        assert_eq!(stack[0][0], "rule");
        assert_eq!(fact, "");
    }

    fn labels(s: &Server, model: &Model, text: &str) -> Vec<String> {
        let line = text.lines().count() as u32 - 1;
        let col = text.lines().last().unwrap().chars().count() as u32;
        s.completion(model, text, line, col).iter().map(|i| i["label"].as_str().unwrap().to_string()).collect()
    }

    #[test]
    fn completes_methods_decisions_and_references() {
        let spec = "component item;\n\nmethod unit;\nmethod cli;\n\nadr keep {\n  title: \"Keep it\"\n  body: \"Because.\"\n}\n\nrule \"Card\" {\n  when: \"w\"\n  then: \"x\"\n  verify: [unit]\n}\n";
        let (model, diags) = probata::analyze(&[("i.probata".into(), spec.into())]);
        assert!(diags.iter().all(|d| d.severity != Severity::Error), "{diags:?}");
        let s = Server { roots: vec![], open: BTreeMap::new(), models: BTreeMap::new(), published: BTreeSet::new() };
        let base = "component item;\nrule \"Other\" {\n  ";
        assert_eq!(labels(&s, &model, base), ["given:", "when:", "then:", "examples:", "verify:", "criteria:", "evidence:", "assets:", "crosses:", "rests on:"]);
        assert_eq!(labels(&s, &model, &format!("{base}verify: [unit, ")), ["cli"]);
        assert_eq!(labels(&s, &model, &format!("{base}rests on: [")), ["\"keep\""]);
        assert!(labels(&s, &model, &format!("{base}then: \"like [[")).contains(&"card".to_string()));
        assert!(labels(&s, &model, "component item;\n").contains(&"rule".to_string()));
    }

    const FEATURE: &str = "@unit\nFeature: Item\n\n  Scenario: Card\n    Prose here.\n    Rests on: keep\n    When w\n    Then x\n";

    fn feature_model() -> Model {
        let sources = [
            ("specs/probata.toml".to_string(), "[method.unit]\n\n[method.cli]\n".to_string()),
            ("specs/item.feature".to_string(), FEATURE.to_string()),
            ("specs/adr/keep.md".to_string(), "---\ntitle: Keep it\n---\nBecause.\n".to_string()),
            ("specs/item.toml".to_string(), "[boundary.api]\ntitle = \"The API\"\nconsumers = [{ outside = \"anyone\" }]\noperations = [\"charge\"]\ncompatibility = \"Additive\"\n".to_string()),
        ];
        let (model, diags) = probata::analyze(&sources);
        assert!(diags.iter().all(|d| d.severity != Severity::Error), "{diags:?}");
        model
    }

    fn at(model: &Model, text: &str) -> Vec<String> {
        let line = text.lines().count() as u32 - 1;
        let col = text.lines().last().unwrap().chars().count() as u32;
        feature_completion(model, Path::new("specs/item.feature"), text, line, col).into_iter().map(|(l, _)| l).collect()
    }

    // spec: clients/features-and-tags-complete-in-the-editor [unit]
    #[test]
    fn feature_files_complete_tags_keys_and_decisions() {
        let model = feature_model();
        assert_eq!(at(&model, "Feature: Item\n\n  @"), ["cli", "unit", "decision:", "id:", "spec:"]);
        assert_eq!(at(&model, "Feature: Item\n\n  @unit @decision:"), ["keep"]);
        assert_eq!(at(&model, "Feature: Item\n\n  Scenario: Card\n    "), ["Rests on:", "Criteria:", "Crosses:", "Assets:", "Evidence:"]);
        assert_eq!(at(&model, "Feature: Item\n\n  Rule: Group\n    "), ["Rests on:", "Criteria:", "Crosses:", "Assets:", "Evidence:", "When:", "Then:"]);
        assert_eq!(at(&model, "Feature: Item\n\n  Scenario: Card\n    Rests on: "), ["keep"]);
        assert_eq!(at(&model, "Feature: Item\n\n  Scenario: Card\n    Crosses: "), ["api/charge"]);
        // After the first step the lines are steps, not a description.
        assert!(at(&model, "Feature: Item\n\n  Scenario: Card\n    When w\n    ").is_empty());
        assert!(at(&model, "Feature: Item\n\n  Scenario: Card\n    Then ").is_empty());
    }

    // spec: clients/features-and-tags-complete-in-the-editor [unit]
    #[test]
    fn feature_files_hover_and_define_methods_and_decisions() {
        let model = feature_model();
        let path = Path::new("specs/item.feature");
        let (md, loc) = feature_symbol(&model, path, FEATURE, 0, 2).unwrap();
        assert!(md.contains("**method** `unit`"), "{md}");
        assert_eq!(loc.file, "specs/probata.toml");
        let (md, loc) = feature_symbol(&model, path, FEATURE, 5, 16).unwrap();
        assert!(md.contains("Keep it"), "{md}");
        assert_eq!(loc.file, "specs/adr/keep.md");
        assert!(feature_symbol(&model, path, FEATURE, 6, 6).is_none());
    }

    #[test]
    fn spots_are_found_by_the_text_before_the_cursor() {
        assert_eq!(spot("@unit @de", 0, 9), Spot::Tag("de".into()));
        assert_eq!(spot("Scenario: A\n  Rests", 1, 7), Spot::Key { typed: "Rests".into(), rule: false });
        assert_eq!(spot("Scenario: A\n  Rests on: x", 1, 13), Spot::Value { key: "rests on".into(), typed: "x".into() });
        assert_eq!(spot("Scenario: A\n  Given x\n  ", 2, 2), Spot::Prose);
    }

    #[test]
    fn uris_round_trip() {
        let p = PathBuf::from("/tmp/a b/ñ.probata");
        assert_eq!(uri_to_path(&path_to_uri(&p)).unwrap(), p);
    }
}
