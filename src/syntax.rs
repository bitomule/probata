//! Generic syntax tree: every fact is `head… ;` and every block is `head… { children }`.
//! Four forms are written without `;` and recognised by their first tokens: a rule
//! (`rule "Title" { name: value … }`), an ADR (`adr id { … }`), a runner declaration
//! (`runner method "path"`) and a component block (`component id { owns "path" … }`).
//! It keeps comments so the formatter can reprint the file.

use crate::diag::{Diagnostic, Pos};
use crate::lexer::{Comment, Tok, Token, lex};

/// Marks a blank line among a statement's leading comments.
pub const BLANK: &str = "\u{1}blank";

/// The words that start an entry of a component block.
const COMPONENT_ITEMS: &[&str] = &["owns", "exempt", "depends", "scope", "seen", "screens", "regenerates"];

#[derive(Debug, Clone)]
pub struct Stmt {
    pub head: Vec<Token>,
    pub body: Option<Vec<Stmt>>,
    /// Own-line comments right before the statement.
    pub leading: Vec<String>,
    /// Comment on the same line as the statement's end.
    pub trailing: Option<String>,
    pub pos: Pos,
    /// Line of the `;` or the closing `}`.
    pub end_line: u32,
    /// A blank line separates it from the previous statement (or its comments do).
    pub blank_before: bool,
    /// The properties of a rule (`rule "Title" { name: value … }`) or an ADR, or the settings
    /// of a runner (`runner method "path" { name: value … }`).
    pub props: Option<Vec<Item>>,
    /// Written without `;`: rules, ADRs, runners and what a component block holds.
    pub bare: bool,
}

/// One entry of a property block: `name: value`.
#[derive(Debug, Clone)]
pub struct Item {
    /// The property name, its words joined by one space (`back to`).
    pub name: String,
    pub pos: Pos,
    /// The value's tokens: a string, a word, or a list `[…]`.
    pub value: Vec<Token>,
    pub leading: Vec<String>,
    pub trailing: Option<String>,
    pub end_line: u32,
    pub blank_before: bool,
}

impl Stmt {
    pub fn keyword(&self) -> Option<&str> {
        match self.head.first().map(|t| &t.tok) {
            Some(Tok::Word(w)) => Some(w),
            _ => None,
        }
    }
}

pub struct File {
    pub stmts: Vec<Stmt>,
    /// Comments after the last statement of the file or of a block are kept here,
    /// keyed by the line of the closing brace (0 for end of file).
    pub dangling: Vec<(u32, Vec<String>)>,
    pub errors: Vec<Diagnostic>,
}

struct Parser {
    tokens: Vec<Token>,
    comments: Vec<Comment>,
    i: usize,
    ci: usize,
    errors: Vec<Diagnostic>,
    dangling: Vec<(u32, Vec<String>)>,
}

pub fn parse(src: &str) -> File {
    let lexed = lex(src);
    let mut p = Parser {
        tokens: lexed.tokens,
        comments: lexed.comments,
        i: 0,
        ci: 0,
        errors: lexed.errors,
        dangling: Vec::new(),
    };
    let stmts = p.stmts(false, 0);
    let rest: Vec<String> = p.comments[p.ci..].iter().map(|c| c.text.clone()).collect();
    if !rest.is_empty() {
        p.dangling.push((0, rest));
    }
    File { stmts, dangling: p.dangling, errors: p.errors }
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.i)
    }

    fn tok_at(&self, k: usize) -> Option<&Tok> {
        self.tokens.get(self.i + k).map(|t| &t.tok)
    }

    fn word_at(&self, k: usize) -> Option<&str> {
        match self.tok_at(k) {
            Some(Tok::Word(w)) => Some(w),
            _ => None,
        }
    }

    fn is_punct(&self, p: &str) -> bool {
        matches!(self.peek(), Some(Token { tok: Tok::Punct(q), .. }) if *q == p)
    }

    /// Own-line comments that start before `line`.
    fn take_leading(&mut self, before: Pos) -> Vec<String> {
        self.take_leading_from(before).0
    }

    /// Own-line comments before `before`, and the line where the first one starts.
    /// A blank line between them, or between the last one and the statement, is kept as [`BLANK`].
    fn take_leading_from(&mut self, before: Pos) -> (Vec<String>, u32) {
        let mut first = before.line;
        let mut last_line = 0;
        let mut out = Vec::new();
        while let Some(c) = self.comments.get(self.ci) {
            if c.pos < before {
                if out.is_empty() {
                    first = c.pos.line;
                } else if c.pos.line > last_line + 1 {
                    out.push(BLANK.to_string());
                }
                out.push(c.text.clone());
                last_line = c.pos.line;
                self.ci += 1;
            } else {
                break;
            }
        }
        if !out.is_empty() && before.line > last_line + 1 {
            out.push(BLANK.to_string());
        }
        (out, first)
    }

    fn take_trailing(&mut self, line: u32) -> Option<String> {
        match self.comments.get(self.ci) {
            Some(c) if c.pos.line == line && !c.own_line => {
                // A compact line can contain several properties, facts or a closing
                // brace. Only its last item owns the comment. Ignore optional ";".
                let next = self.tokens[self.i..].iter().find(|t| t.tok != Tok::Punct(";"));
                if next.is_some_and(|t| t.pos < c.pos) {
                    return None;
                }
                self.ci += 1;
                Some(c.text.clone())
            }
            _ => None,
        }
    }

    /// The comments left inside a block before its `}`, which is consumed. Returns its line.
    fn close_block(&mut self, close: &Token) -> u32 {
        let inner = self.take_leading(close.pos);
        if !inner.is_empty() {
            self.dangling.push((close.pos.line, inner));
        }
        self.i += 1;
        close.pos.line
    }

    /// The forms written without `;`, recognised by their first tokens:
    /// `rule "Title" { … }`, `adr id { … }`, `runner method "path" [{ … }]` and `component id { … }`.
    fn typed_form(&mut self, leading: &[String], blank_before: bool) -> Option<Stmt> {
        let pos = self.peek()?.pos;
        let is_str = |t: Option<&Tok>| matches!(t, Some(Tok::Str(_)));
        let mk = |head: Vec<Token>, end_line: u32| Stmt {
            head,
            body: None,
            leading: leading.to_vec(),
            trailing: None,
            pos,
            end_line,
            blank_before,
            props: None,
            bare: true,
        };
        match self.word_at(0) {
            Some("rule") if is_str(self.tok_at(1)) && matches!(self.tok_at(2), Some(Tok::Punct(":" | "{"))) => {
                let mut head = vec![];
                while let Some(t) = self.peek().cloned() {
                    if matches!(t.tok, Tok::Punct("{" | ";" | "}")) || head.len() == 4 {
                        break;
                    }
                    head.push(t);
                    self.i += 1;
                }
                let mut s = mk(head, pos.line);
                if self.is_punct("{") {
                    let open = self.peek().unwrap().pos;
                    self.i += 1;
                    let mut children = Vec::new();
                    let (items, close) = self.read_items(open, Some(&mut children));
                    if !children.is_empty() { s.body = Some(children); }
                    s.props = Some(items);
                    s.end_line = close;
                } else {
                    self.errors.push(Diagnostic::error(pos, "P110", "a rule is `rule \"Title\" { name: value … }`"));
                    s.props = Some(vec![]);
                }
                s.trailing = self.take_trailing(s.end_line);
                Some(s)
            }
            Some("adr" | "boundary") if self.word_at(1).is_some() && self.tok_at(2) == Some(&Tok::Punct("{")) => {
                let mut s = mk(self.tokens[self.i..self.i + 2].to_vec(), pos.line);
                let open = self.tokens[self.i + 2].pos;
                self.i += 3;
                let (items, close) = self.items(open);
                s.props = Some(items);
                s.end_line = close;
                s.trailing = self.take_trailing(close);
                Some(s)
            }
            Some("runner") if self.word_at(1).is_some() && is_str(self.tok_at(2)) => {
                let head = self.tokens[self.i..self.i + 3].to_vec();
                self.i += 3;
                let mut s = mk(head, self.tokens[self.i - 1].pos.line);
                if self.is_punct("{") {
                    let open = self.peek().unwrap().pos;
                    self.i += 1;
                    let (items, close) = self.items(open);
                    s.props = Some(items);
                    s.end_line = close;
                }
                if self.is_punct(";") {
                    self.i += 1;
                }
                s.trailing = self.take_trailing(s.end_line);
                Some(s)
            }
            Some("component") if self.word_at(1).is_some() && self.tok_at(2) == Some(&Tok::Punct("{")) => {
                let head = self.tokens[self.i..self.i + 2].to_vec();
                let open = self.tokens[self.i + 2].pos;
                self.i += 3;
                let mut s = mk(head, open.line);
                let mut children: Vec<Stmt> = vec![];
                loop {
                    let Some(t) = self.peek().cloned() else {
                        self.errors.push(Diagnostic::error(open, "P004", "block `{` is never closed with `}`"));
                        break;
                    };
                    if t.tok == Tok::Punct("}") {
                        s.end_line = self.close_block(&t);
                        break;
                    }
                    if t.tok == Tok::Punct(";") {
                        self.i += 1;
                        continue;
                    }
                    let (lead, start) = self.take_leading_from(t.pos);
                    let prev = children.last().map(|c| c.end_line).unwrap_or(open.line);
                    let mut head = vec![t.clone()];
                    self.i += 1;
                    while let Some(n) = self.peek() {
                        let starts = matches!(&n.tok, Tok::Word(w) if COMPONENT_ITEMS.contains(&w.as_str()));
                        if starts || matches!(n.tok, Tok::Punct("}" | ";" | "{")) {
                            break;
                        }
                        head.push(n.clone());
                        self.i += 1;
                    }
                    if self.is_punct("{") {
                        let at = self.peek().unwrap().pos;
                        self.errors.push(Diagnostic::error(
                            at,
                            "P110",
                            "a component block holds `owns \"path\"`, `owns not \"path\"`, `exempt \"path\"`, `depends on <component>`, `seen in <place>` and `screens [id, …]`",
                        ));
                        self.i += 1;
                    }
                    let end_line = head.last().unwrap().pos.line;
                    let trailing = self.take_trailing(end_line);
                    children.push(Stmt {
                        head,
                        body: None,
                        leading: lead,
                        trailing,
                        pos: t.pos,
                        end_line,
                        blank_before: start > prev + 1,
                        props: None,
                        bare: true,
                    });
                }
                if self.is_punct(";") {
                    self.i += 1;
                }
                s.body = Some(children);
                s.trailing = self.take_trailing(s.end_line);
                Some(s)
            }
            _ => None,
        }
    }

    /// `name: value` entries up to the closing `}` (consumed).
    /// Returns them and the line of the `}`.
    fn items(&mut self, open: Pos) -> (Vec<Item>, u32) {
        self.read_items(open, None)
    }

    fn read_items(&mut self, open: Pos, mut children: Option<&mut Vec<Stmt>>) -> (Vec<Item>, u32) {
        let mut out: Vec<Item> = vec![];
        loop {
            let Some(t) = self.peek().cloned() else {
                self.errors.push(Diagnostic::error(open, "P004", "block `{` is never closed with `}`"));
                return (out, open.line);
            };
            match &t.tok {
                Tok::Punct("}") => {
                    let close = self.close_block(&t);
                    return (out, close);
                }
                Tok::Punct(";") => {
                    self.i += 1;
                    continue;
                }
                _ => {}
            }
            let (leading, start) = self.take_leading_from(t.pos);
            let prev = out.last().map(|x| x.end_line).unwrap_or(open.line);
            let blank_before = start > prev + 1;
            if let Some(kids) = children.as_deref_mut() {
                if self.word_at(0)==Some("scope") && matches!(self.tok_at(1),Some(Tok::Str(_))) {
                    if kids.iter().any(|k|k.keyword()==Some("rule")) || !out.is_empty() {
                        self.errors.push(Diagnostic::error(t.pos,"P110","put scope before properties and child rules"));
                    }
                    let head=self.tokens[self.i..self.i+2].to_vec();
                    let end_line=head[1].pos.line;
                    self.i+=2;
                    kids.push(Stmt{head,body:None,leading,trailing:self.take_trailing(end_line),pos:t.pos,end_line,blank_before,props:None,bare:true});
                    continue;
                }
                if self.word_at(0) == Some("rule") && matches!(self.tok_at(1), Some(Tok::Str(_))) {
                    if let Some(child) = self.typed_form(&leading, blank_before) {
                        kids.push(child);
                        continue;
                    }
                }
                if kids.iter().any(|s|s.keyword()==Some("rule")) {
                    self.errors.push(Diagnostic::error(t.pos, "P110", "write properties before child rules"));
                }
            }
            // A block inside a rule (`example "name" { … }`): refused, and skipped whole.
            if self.word_at(0) == Some("example") && matches!(self.tok_at(1), Some(Tok::Str(_))) && self.tok_at(2) == Some(&Tok::Punct("{")) {
                let inner_open = self.tokens[self.i + 2].pos;
                self.i += 3;
                self.items(inner_open);
                self.errors.push(Diagnostic::error(
                    t.pos,
                    "P110",
                    "a rule holds `name: value` entries, not blocks",
                ));
                continue;
            }
            // The name is every word up to `:`.
            let mut words = vec![];
            while let Some(Tok::Word(w)) = self.tok_at(0) {
                words.push(w.clone());
                self.i += 1;
            }
            if words.is_empty() || self.tok_at(0) != Some(&Tok::Punct(":")) {
                self.errors.push(Diagnostic::error(t.pos, "P110", "a property is `name: value`"));
                // Skip the rest of the line, but never the `}` that closes the block.
                if words.is_empty() && !matches!(t.tok, Tok::Punct("}")) {
                    self.i += 1;
                }
                while let Some(n) = self.peek() {
                    if n.pos.line != t.pos.line || n.tok == Tok::Punct("}") {
                        break;
                    }
                    self.i += 1;
                }
                continue;
            }
            self.i += 1; // `:`
            let value = self.value();
            if value.is_empty() {
                self.errors.push(Diagnostic::error(
                    t.pos,
                    "P110",
                    format!("`{}:` needs a value: \"text\", a number, true or false, a name, or a list `[a, b]`", words.join(" ")),
                ));
            }
            let end_line = value.last().map_or(t.pos.line, |v| match &v.tok {
                Tok::Raw(s) => v.pos.line + s.matches('\n').count() as u32,
                _ => v.pos.line,
            });
            let trailing = self.take_trailing(end_line);
            out.push(Item { name: words.join(" "), pos: t.pos, value, leading, trailing, end_line, blank_before });
        }
    }

    /// One value: a string, a word, or a bracketed list (lists may nest).
    fn value(&mut self) -> Vec<Token> {
        let mut out = vec![];
        match self.tok_at(0) {
            Some(Tok::Str(_) | Tok::Raw(_) | Tok::Word(_)) => {
                out.push(self.tokens[self.i].clone());
                self.i += 1;
            }
            Some(Tok::Punct("[")) => {
                let mut depth = 0;
                while let Some(t) = self.peek().cloned() {
                    match t.tok {
                        Tok::Punct("[") => depth += 1,
                        Tok::Punct("]") => depth -= 1,
                        Tok::Punct("{" | "}" | ";") => break,
                        _ => {}
                    }
                    out.push(t);
                    self.i += 1;
                    if depth == 0 {
                        break;
                    }
                }
            }
            _ => {}
        }
        out
    }

    /// `prev_end` is the line of the opening `{` (0 at file level).
    fn stmts(&mut self, in_block: bool, prev_end: u32) -> Vec<Stmt> {
        let mut out: Vec<Stmt> = Vec::new();
        let mut prev_end = prev_end;
        loop {
            let Some(tok) = self.peek().cloned() else {
                return out;
            };
            if tok.tok == Tok::Punct("}") {
                if in_block {
                    return out;
                }
                self.errors.push(Diagnostic::error(tok.pos, "P002", "`}` without a matching `{`"));
                self.i += 1;
                continue;
            }
            // A stray `;` (e.g. after a closing brace) is accepted and dropped.
            if tok.tok == Tok::Punct(";") {
                self.i += 1;
                continue;
            }
            let (leading, start_line) = self.take_leading_from(tok.pos);
            if let Some(last) = out.last() {
                prev_end = last.end_line;
            }
            let blank_before = prev_end > 0 && start_line > prev_end + 1;
            let pos = tok.pos;
            if let Some(s) = self.typed_form(&leading, blank_before) {
                out.push(s);
                continue;
            }
            let mut head = Vec::new();
            loop {
                match self.peek().cloned() {
                    None => {
                        self.errors.push(Diagnostic::error(pos, "P003", "fact without its closing `;`"));
                        return out;
                    }
                    Some(t) if t.tok == Tok::Punct(";") => {
                        self.i += 1;
                        let trailing = self.take_trailing(t.pos.line);
                        out.push(Stmt { head, body: None, leading, trailing, pos, end_line: t.pos.line, blank_before, props: None, bare: false });
                        break;
                    }
                    Some(t) if t.tok == Tok::Punct("{") => {
                        self.i += 1;
                        let open_line = t.pos.line;
                        let children = self.stmts(true, open_line);
                        let close = self.peek().cloned();
                        let end_line = match close {
                            Some(c) if c.tok == Tok::Punct("}") => self.close_block(&c),
                            _ => {
                                self.errors.push(Diagnostic::error(
                                    Pos { line: open_line, col: t.pos.col },
                                    "P004",
                                    "block `{` is never closed with `}`",
                                ));
                                open_line
                            }
                        };
                        if self.is_punct(";") {
                            self.i += 1;
                        }
                        let trailing = self.take_trailing(end_line);
                        out.push(Stmt { head, body: Some(children), leading, trailing, pos, end_line, blank_before, props: None, bare: false });
                        break;
                    }
                    Some(t) if t.tok == Tok::Punct("}") => {
                        self.errors.push(Diagnostic::error(t.pos, "P003", "fact without its closing `;` before `}`"));
                        out.push(Stmt { head, body: None, leading, trailing: None, pos, end_line: t.pos.line, blank_before, props: None, bare: false });
                        break;
                    }
                    Some(t) => {
                        head.push(t);
                        self.i += 1;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rule_needs_no_semicolons_and_names_may_have_several_words() {
        let src = "component x { owns \"App/\" owns not \"App/Gen/\" owns \"Lib/\" }\n\nrule \"Opens on top\" {\n  session: loggedIn\n  from: \"You\"  # the tab\n  back to: \"Account\"\n  expect: [\"A\", \"B\"]\n  open: \"x://y\"\n}\n";
        let f = parse(src);
        assert!(f.errors.is_empty(), "{:?}", f.errors);
        assert_eq!(f.stmts.len(), 2);
        let comp = &f.stmts[0];
        let heads: Vec<usize> = comp.body.as_ref().unwrap().iter().map(|s| s.head.len()).collect();
        assert_eq!(heads, [2, 3, 2]);
        let rule = &f.stmts[1];
        let items = rule.props.as_ref().unwrap();
        let names: Vec<&str> = items.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["session", "from", "back to", "expect", "open"]);
        assert_eq!(items[1].trailing.as_deref(), Some("the tab"));
        assert_eq!(items[3].value.len(), 5);
    }

    #[test]
    fn an_example_block_in_a_rule_is_refused_and_skipped() {
        let f = parse("component x;\n\nrule \"R\" {\n  when: \"w\"\n  example \"old\" {\n    input: \"x://y\"\n  }\n  then: \"t\"\n}\n");
        assert_eq!(f.errors.iter().map(|e| (e.code, e.pos.line)).collect::<Vec<_>>(), [("P110", 5)]);
        assert!(f.errors[0].message.contains("not blocks"));
        let names: Vec<&str> = f.stmts[1].props.as_ref().unwrap().iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["when", "then"]);
    }

    #[test]
    fn a_runner_declaration_may_carry_settings() {
        let f = parse("component x;\n\nrunner e2e \"tools/e2e\"\nrunner unit \"tools/unit\" {\n  test: [\"--config=testing\"]\n}\n");
        assert!(f.errors.is_empty(), "{:?}", f.errors);
        assert_eq!(f.stmts.len(), 3);
        assert!(f.stmts[1].props.is_none());
        assert_eq!(f.stmts[2].props.as_ref().unwrap()[0].name, "test");
    }

    // spec: language/authors-can-reuse-methods-across-files-and-find-naming-mistakes/report-errors-after-a-missing-colon [unit]
    #[test]
    fn a_property_without_a_colon_is_reported_and_skipped() {
        let f = parse("component x;\n\nrule \"R\" {\n  when \"no colon\"\n  then: \"ok\"\n}\n");
        assert_eq!(f.errors.iter().map(|e| (e.code, e.pos.line)).collect::<Vec<_>>(), [("P110", 4)]);
        assert_eq!(f.stmts[1].props.as_ref().unwrap().len(), 1);
    }
}
