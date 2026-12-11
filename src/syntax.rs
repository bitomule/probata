//! Generic syntax tree: every fact is `head… ;` and every block is `head… { children }`.
//! It keeps comments so the formatter can reprint the file.

use crate::diag::{Diagnostic, Pos};
use crate::lexer::{Comment, Tok, Token, lex};

/// Marks a blank line among a statement's leading comments.
pub const BLANK: &str = "\u{1}blank";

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
                self.ci += 1;
                Some(c.text.clone())
            }
            _ => None,
        }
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
                        out.push(Stmt { head, body: None, leading, trailing, pos, end_line: t.pos.line, blank_before });
                        break;
                    }
                    Some(t) if t.tok == Tok::Punct("{") => {
                        self.i += 1;
                        let open_line = t.pos.line;
                        let children = self.stmts(true, open_line);
                        let close = self.peek().cloned();
                        let end_line = match close {
                            Some(c) if c.tok == Tok::Punct("}") => {
                                // Comments left inside the block before `}`.
                                let inner = self.take_leading(c.pos);
                                if !inner.is_empty() {
                                    self.dangling.push((c.pos.line, inner));
                                }
                                self.i += 1;
                                c.pos.line
                            }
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
                        out.push(Stmt { head, body: Some(children), leading, trailing, pos, end_line, blank_before });
                        break;
                    }
                    Some(t) if t.tok == Tok::Punct("}") => {
                        self.errors.push(Diagnostic::error(t.pos, "P003", "fact without its closing `;` before `}`"));
                        out.push(Stmt { head, body: None, leading, trailing: None, pos, end_line: t.pos.line, blank_before });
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
