//! A tiny, data-only s-expression reader and printer (DR-13).
//!
//! This is the "non-Steel reader": the canonical save must parse without
//! evaluating anything. The lexical forms it accepts are the whole spec:
//! `( ) ; "string" number symbol #:keyword`. No quote, no reader macros.

use std::fmt::{self, Write};

#[derive(Clone, Debug, PartialEq)]
pub enum Sexp {
    Num(f64),
    Sym(String),
    Str(String),
    List(Vec<Sexp>),
}

impl Sexp {
    pub fn sym(s: &str) -> Self {
        Sexp::Sym(s.to_owned())
    }
    pub fn list(items: Vec<Sexp>) -> Self {
        Sexp::List(items)
    }
    pub fn as_sym(&self) -> Option<&str> {
        match self {
            Sexp::Sym(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_num(&self) -> Option<f64> {
        match self {
            Sexp::Num(n) => Some(*n),
            _ => None,
        }
    }
    pub fn as_list(&self) -> Option<&[Sexp]> {
        match self {
            Sexp::List(l) => Some(l),
            _ => None,
        }
    }
    /// `(head ...)` → head symbol.
    pub fn head(&self) -> Option<&str> {
        self.as_list()?.first()?.as_sym()
    }
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum ReadError {
    #[error("unexpected end of input")]
    Eof,
    #[error("unexpected ')' at byte {0}")]
    Close(usize),
    #[error("unterminated string")]
    String,
}

pub fn read_all(src: &str) -> Result<Vec<Sexp>, ReadError> {
    let b = src.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    loop {
        skip_ws(b, &mut i);
        if i >= b.len() {
            return Ok(out);
        }
        out.push(read_one(src, &mut i)?);
    }
}

pub fn read(src: &str) -> Result<Sexp, ReadError> {
    let mut v = read_all(src)?;
    if v.is_empty() {
        return Err(ReadError::Eof);
    }
    Ok(v.swap_remove(0))
}

fn skip_ws(b: &[u8], i: &mut usize) {
    while *i < b.len() {
        match b[*i] {
            b' ' | b'\n' | b'\t' | b'\r' => *i += 1,
            b';' => {
                while *i < b.len() && b[*i] != b'\n' {
                    *i += 1;
                }
            }
            _ => break,
        }
    }
}

fn read_one(src: &str, i: &mut usize) -> Result<Sexp, ReadError> {
    let b = src.as_bytes();
    skip_ws(b, i);
    if *i >= b.len() {
        return Err(ReadError::Eof);
    }
    match b[*i] {
        b'(' => {
            *i += 1;
            let mut items = Vec::new();
            loop {
                skip_ws(b, i);
                if *i >= b.len() {
                    return Err(ReadError::Eof);
                }
                if b[*i] == b')' {
                    *i += 1;
                    return Ok(Sexp::List(items));
                }
                items.push(read_one(src, i)?);
            }
        }
        b')' => Err(ReadError::Close(*i)),
        b'"' => {
            *i += 1;
            let mut s = String::new();
            while *i < b.len() {
                match b[*i] {
                    b'"' => {
                        *i += 1;
                        return Ok(Sexp::Str(s));
                    }
                    b'\\' if *i + 1 < b.len() => {
                        s.push(b[*i + 1] as char);
                        *i += 2;
                    }
                    _ => {
                        let ch = src[*i..].chars().next().ok_or(ReadError::String)?;
                        s.push(ch);
                        *i += ch.len_utf8();
                    }
                }
            }
            Err(ReadError::String)
        }
        _ => {
            let start = *i;
            while *i < b.len() && !matches!(b[*i], b' ' | b'\n' | b'\t' | b'\r' | b'(' | b')' | b'"' | b';') {
                *i += 1;
            }
            let tok = &src[start..*i];
            // Numbers: anything that parses as f64 and starts like a number.
            let looks_num = tok.starts_with(|c: char| c.is_ascii_digit())
                || ((tok.starts_with('-') || tok.starts_with('+') || tok.starts_with('.')) && tok.len() > 1
                    && tok[1..].starts_with(|c: char| c.is_ascii_digit() || c == '.'));
            if looks_num && let Ok(n) = tok.parse::<f64>() {
                return Ok(Sexp::Num(n));
            }
            Ok(Sexp::Sym(tok.to_owned()))
        }
    }
}

/// Canonical number spelling: shortest round-trip f64, integers without `.0`.
pub fn fmt_num(n: f64) -> String {
    if n == n.trunc() && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

impl fmt::Display for Sexp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Sexp::Num(n) => f.write_str(&fmt_num(*n)),
            Sexp::Sym(s) => f.write_str(s),
            Sexp::Str(s) => {
                f.write_char('"')?;
                for c in s.chars() {
                    if c == '"' || c == '\\' {
                        f.write_char('\\')?;
                    }
                    f.write_char(c)?;
                }
                f.write_char('"')
            }
            Sexp::List(items) => {
                f.write_char('(')?;
                for (k, it) in items.iter().enumerate() {
                    if k > 0 {
                        f.write_char(' ')?;
                    }
                    write!(f, "{it}")?;
                }
                f.write_char(')')
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip() {
        let src = r#"(node 3 body #:layer (ref 2) (shape (box 0.4 0.05)) "a \"q\"" -1.5 1e-7)"#;
        let s = read(src).unwrap();
        let again = read(&s.to_string()).unwrap();
        assert_eq!(s, again);
    }
}
