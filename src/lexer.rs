// implements: language
//! Tokens of a `.probata` file. Whitespace and newlines carry no meaning.

use crate::diag::{Diagnostic, Pos};

#[derive(Debug, Clone, PartialEq)]
pub enum Tok {
    /// An identifier, keyword, literal with unit, path or glob.
    Word(String),
    /// A quoted string, unescaped.
    Str(String),
    /// Literal ADR body between triple quotes, including any line breaks.
    Raw(String),
    /// One of `; { } [ ] , : | = ->`.
    Punct(&'static str),
}

#[derive(Debug, Clone)]
pub struct Token {
    pub tok: Tok,
    pub pos: Pos,
}

#[derive(Debug, Clone)]
pub struct Comment {
    /// Text after `#`, trimmed.
    pub text: String,
    pub pos: Pos,
    /// True when nothing but whitespace precedes it on its line.
    pub own_line: bool,
}

pub struct Lexed {
    pub tokens: Vec<Token>,
    pub comments: Vec<Comment>,
    pub errors: Vec<Diagnostic>,
}

const PUNCT: &[&str] = &[";", "{", "}", "[", "]", ",", ":", "|", "="];

fn is_delim(c: char) -> bool {
    c.is_whitespace() || matches!(c, ';' | '{' | '}' | '[' | ']' | ',' | ':' | '|' | '=' | '"' | '#')
}

pub fn lex(src: &str) -> Lexed {
    let chars: Vec<char> = src.chars().collect();
    let mut tokens = Vec::new();
    let mut comments = Vec::new();
    let mut errors = Vec::new();
    let (mut i, mut line, mut col) = (0usize, 1u32, 1u32);
    let mut line_has_token = false;

    macro_rules! bump {
        () => {{
            if chars[i] == '\n' {
                line += 1;
                col = 1;
            } else {
                col += 1;
            }
            i += 1;
        }};
    }

    while i < chars.len() {
        let c = chars[i];
        let pos = Pos { line, col };
        if c.is_whitespace() {
            if c == '\n' {
                line_has_token = false;
            }
            bump!();
            continue;
        }
        if c == '#' {
            let own_line = !line_has_token;
            let mut text = String::new();
            bump!();
            while i < chars.len() && chars[i] != '\n' {
                text.push(chars[i]);
                bump!();
            }
            comments.push(Comment { text: text.trim().to_string(), pos, own_line });
            continue;
        }
        line_has_token = true;
        if c == '"' && chars[i..].starts_with(&['"'; 3]) {
            for _ in 0..3 {
                bump!();
            }
            let start = i;
            while i < chars.len() && !chars[i..].starts_with(&['"'; 3]) {
                bump!();
            }
            let text = chars[start..i].iter().collect();
            if i == chars.len() {
                errors.push(Diagnostic::error(pos, "P001", "unterminated ADR body: close it with three double quotes"));
            } else {
                for _ in 0..3 {
                    bump!();
                }
            }
            tokens.push(Token { tok: Tok::Raw(text), pos });
            continue;
        }
        if c == '"' {
            bump!();
            let mut s = String::new();
            let mut closed = false;
            while i < chars.len() {
                match chars[i] {
                    '"' => {
                        bump!();
                        closed = true;
                        break;
                    }
                    '\\' if i + 1 < chars.len() && matches!(chars[i + 1], '"' | '\\') => {
                        bump!();
                        s.push(chars[i]);
                        bump!();
                    }
                    '\n' => break,
                    ch => {
                        s.push(ch);
                        bump!();
                    }
                }
            }
            if !closed {
                errors.push(Diagnostic::error(pos, "P001", "unterminated string: a string ends with `\"` on the same line"));
            }
            tokens.push(Token { tok: Tok::Str(s), pos });
            continue;
        }
        if c == '-' && chars.get(i + 1) == Some(&'>') {
            bump!();
            bump!();
            tokens.push(Token { tok: Tok::Punct("->"), pos });
            continue;
        }
        if let Some(p) = PUNCT.iter().find(|p| p.starts_with(c)) {
            bump!();
            tokens.push(Token { tok: Tok::Punct(p), pos });
            continue;
        }
        let mut w = String::new();
        while i < chars.len() {
            let ch = chars[i];
            if ch == '-' && chars.get(i + 1) == Some(&'>') {
                break;
            }
            // A time literal like 09:58 keeps its colon.
            if ch == ':'
                && !w.is_empty()
                && w.chars().all(|d| d.is_ascii_digit())
                && chars.get(i + 1).is_some_and(|d| d.is_ascii_digit())
            {
                w.push(ch);
                bump!();
                continue;
            }
            if is_delim(ch) {
                break;
            }
            w.push(ch);
            bump!();
        }
        tokens.push(Token { tok: Tok::Word(w), pos });
    }
    Lexed { tokens, comments, errors }
}
