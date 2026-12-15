// implements: language
//! Canonical spelling of tokens, shared by the model and the formatter.

use crate::lexer::{Tok, Token};

pub fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

pub fn tok(t: &Tok) -> String {
    match t {
        Tok::Word(w) => w.clone(),
        Tok::Str(s) => quote(s),
        Tok::Raw(s) => format!("\"\"\"{s}\"\"\""),
        Tok::Punct(p) => p.to_string(),
    }
}

/// Joins tokens with the canonical spacing: no space before `; , : ]`, none after `[`.
pub fn join(tokens: &[Token]) -> String {
    let mut out = String::new();
    let mut prev: Option<&Tok> = None;
    for t in tokens {
        let tight = matches!(t.tok, Tok::Punct(";" | "," | ":" | "]")) || matches!(prev, Some(Tok::Punct("[")));
        if prev.is_some() && !tight {
            out.push(' ');
        }
        out.push_str(&tok(&t.tok));
        prev = Some(&t.tok);
    }
    out
}
