// implements: clients
//! `probata lsp`: a language server over stdio.
//!
//! Every change re-analyses the whole workspace (the spec files on disk, with the open
//! buffers in place of their files), so diagnostics, completion, hover and definitions always
//! agree with `probata check`. Specs are small; this stays fast.

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::path::{Path, PathBuf};

use lsp_server::{Connection, Message, Notification, Request, Response};
use serde_json::{Value, json};

use probata::diag::{Pos, Severity};
use probata::editor;
use probata::model::Model;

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

// ---------- server ----------

/// The folder whose `extensions` the specs in `root` use: the closest one that has any.
fn project_of(root: &Path) -> PathBuf {
    root.ancestors().find(|dir| dir.join("extensions").is_dir()).unwrap_or(root).to_path_buf()
}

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
            self.open.keys().filter(|p| probata::Kind::of(&p.to_string_lossy()) != probata::Kind::Other && self.root_of(p) == root).cloned(),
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
            let (model, diags) = probata::analyze_at(&sources, &project_of(&root));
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

    fn handle(&mut self, conn: &Connection, req: Request) -> Result<(), Box<dyn Error + Sync + Send>> {
        let p = &req.params;
        let path = p["textDocument"]["uri"].as_str().and_then(uri_to_path);
        let (line, col) = (p["position"]["line"].as_u64().unwrap_or(0) as u32, p["position"]["character"].as_u64().unwrap_or(0) as u32);
        let text = path.as_ref().and_then(|p| self.text(p)).unwrap_or_default();
        let at = Pos { line: line.saturating_add(1), col: scalar_column(line_of(&text, line), col).saturating_add(1) };
        let empty = Model::default();
        let model = path.as_ref().and_then(|p| self.model_for(p)).unwrap_or(&empty);
        let symbol = || path.as_deref().and_then(|f| editor::symbol(model, f, &text, at));
        let result = match req.method.as_str() {
            "textDocument/completion" => {
                let items = path.as_deref().map(|f| editor::completions(model, f, &text, at)).unwrap_or_default();
                json!({ "isIncomplete": false, "items": items.into_iter().map(|c| json!({ "label": c.label, "detail": c.detail, "kind": if c.detail == "keyword" { 14 } else { 7 } })).collect::<Vec<_>>() })
            }
            "textDocument/hover" => match symbol() {
                Some(s) => json!({ "contents": { "kind": "markdown", "value": s.markdown } }),
                None => Value::Null,
            },
            "textDocument/definition" => match symbol().and_then(|s| s.definition) {
                Some(at) => {
                    let l = at.line.saturating_sub(1);
                    json!({ "uri": path_to_uri(Path::new(&at.file)), "range": { "start": { "line": l, "character": 0 }, "end": { "line": l, "character": 0 } } })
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
        "completionProvider": { "triggerCharacters": ["@", ":", " ", "[", "/"] },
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
    fn uris_round_trip() {
        let p = PathBuf::from("/tmp/a b/ñ.feature");
        assert_eq!(uri_to_path(&path_to_uri(&p)).unwrap(), p);
    }
}
