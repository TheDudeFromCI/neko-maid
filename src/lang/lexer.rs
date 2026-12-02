//! Converts NekoMaid source text into a stream of tokens.

use std::fmt;

use bevy::prelude::*;

use super::{NekoError, Span};

/// The type of a token.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Tok {
    /// An identifier. May contain dashes after the first character.
    Ident(String),
    /// A variable reference. (`$name`)
    Var(String),
    /// A compile-time arg reference. (`@name`)
    Arg(String),
    /// A string literal.
    Str(String),
    /// A unitless number literal.
    Number(f64),
    /// A pixel literal. (`5px`)
    Pixels(f64),
    /// A percent literal. (`5%`)
    Percent(f64),
    /// A duration literal, stored in seconds. (`1.5s`, `250ms`)
    Seconds(f64),
    /// A hex color literal.
    Color(Color),
    LBrace,
    RBrace,
    LParen,
    RParen,
    LBracket,
    RBracket,
    Semi,
    Colon,
    Comma,
    Dot,
    DotDot,
    DotDotEq,
    Plus,
    Minus,
    Star,
    StarStar,
    Slash,
    Modulo,
    Caret,
    Eq,
    EqEq,
    NotEq,
    Lt,
    Le,
    Gt,
    Ge,
    Bang,
    AndAnd,
    OrOr,
    /// End of input.
    Eof,
}

impl Tok {
    /// Returns whether this token is the identifier `word`.
    pub(crate) fn is_word(&self, word: &str) -> bool {
        matches!(self, Tok::Ident(s) if s == word)
    }
}

impl fmt::Display for Tok {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Tok::Ident(s) => write!(f, "`{s}`"),
            Tok::Var(s) => write!(f, "`${s}`"),
            Tok::Arg(s) => write!(f, "`@{s}`"),
            Tok::Str(s) => write!(f, "string {s:?}"),
            Tok::Number(n) => write!(f, "number `{n}`"),
            Tok::Pixels(n) => write!(f, "`{n}px`"),
            Tok::Percent(n) => write!(f, "`{n}%`"),
            Tok::Seconds(n) => write!(f, "`{n}s`"),
            Tok::Color(c) => write!(f, "color `{}`", c.to_srgba().to_hex()),
            Tok::LBrace => write!(f, "`{{`"),
            Tok::RBrace => write!(f, "`}}`"),
            Tok::LParen => write!(f, "`(`"),
            Tok::RParen => write!(f, "`)`"),
            Tok::LBracket => write!(f, "`[`"),
            Tok::RBracket => write!(f, "`]`"),
            Tok::Semi => write!(f, "`;`"),
            Tok::Colon => write!(f, "`:`"),
            Tok::Comma => write!(f, "`,`"),
            Tok::Dot => write!(f, "`.`"),
            Tok::DotDot => write!(f, "`..`"),
            Tok::DotDotEq => write!(f, "`..=`"),
            Tok::Plus => write!(f, "`+`"),
            Tok::Minus => write!(f, "`-`"),
            Tok::Star => write!(f, "`*`"),
            Tok::StarStar => write!(f, "`**`"),
            Tok::Slash => write!(f, "`/`"),
            Tok::Modulo => write!(f, "`%`"),
            Tok::Caret => write!(f, "`^`"),
            Tok::Eq => write!(f, "`=`"),
            Tok::EqEq => write!(f, "`==`"),
            Tok::NotEq => write!(f, "`!=`"),
            Tok::Lt => write!(f, "`<`"),
            Tok::Le => write!(f, "`<=`"),
            Tok::Gt => write!(f, "`>`"),
            Tok::Ge => write!(f, "`>=`"),
            Tok::Bang => write!(f, "`!`"),
            Tok::AndAnd => write!(f, "`&&`"),
            Tok::OrOr => write!(f, "`||`"),
            Tok::Eof => write!(f, "end of file"),
        }
    }
}

/// A token and its location.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Token {
    /// The token.
    pub tok: Tok,
    /// Where the token starts.
    pub span: Span,
}

/// Returns whether `c` may start an identifier.
fn ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

/// Returns whether `c` may continue an identifier.
fn ident_continue(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

/// Splits the source text into tokens.
pub(crate) fn tokenize(src: &str) -> Result<Vec<Token>, NekoError> {
    let chars: Vec<char> = src.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0;
    let mut line = 1u32;
    let mut col = 1u32;

    macro_rules! bump {
        () => {{
            let c = chars[i];
            i += 1;
            if c == '\n' {
                line += 1;
                col = 1;
            } else {
                col += 1;
            }
            c
        }};
    }

    let peek = |i: usize, o: usize| chars.get(i + o).copied().unwrap_or('\0');

    while i < chars.len() {
        let c = chars[i];
        let span = Span { line, col };

        // Whitespace
        if c.is_whitespace() {
            bump!();
            continue;
        }

        // Comments
        if c == '/' && peek(i, 1) == '/' {
            while i < chars.len() && chars[i] != '\n' {
                bump!();
            }
            continue;
        }
        if c == '/' && peek(i, 1) == '*' {
            bump!();
            bump!();
            loop {
                if i >= chars.len() {
                    return Err(NekoError::new(span, "unterminated block comment"));
                }
                if chars[i] == '*' && peek(i, 1) == '/' {
                    bump!();
                    bump!();
                    break;
                }
                bump!();
            }
            continue;
        }

        // Identifiers
        if ident_start(c) {
            let mut s = String::new();
            while i < chars.len() && ident_continue(chars[i]) {
                s.push(bump!());
            }
            tokens.push(Token {
                tok: Tok::Ident(s),
                span,
            });
            continue;
        }

        // Variables
        if c == '$' {
            bump!();
            if !ident_start(peek(i, 0)) {
                return Err(NekoError::new(span, "expected a variable name after `$`"));
            }
            let mut s = String::new();
            while i < chars.len() && ident_continue(chars[i]) {
                s.push(bump!());
            }
            tokens.push(Token {
                tok: Tok::Var(s),
                span,
            });
            continue;
        }

        // Compile-time args
        if c == '@' {
            bump!();
            if !ident_start(peek(i, 0)) {
                return Err(NekoError::new(span, "expected an arg name after `@`"));
            }
            let mut s = String::new();
            while i < chars.len() && ident_continue(chars[i]) {
                s.push(bump!());
            }
            tokens.push(Token {
                tok: Tok::Arg(s),
                span,
            });
            continue;
        }

        // Numbers
        if c.is_ascii_digit() {
            let mut s = String::new();
            while i < chars.len() && chars[i].is_ascii_digit() {
                s.push(bump!());
            }
            if peek(i, 0) == '.' && peek(i, 1).is_ascii_digit() {
                s.push(bump!());
                while i < chars.len() && chars[i].is_ascii_digit() {
                    s.push(bump!());
                }
            }
            let n: f64 = s
                .parse()
                .map_err(|_| NekoError::new(span, format!("invalid number `{s}`")))?;

            let mut suffix = String::new();
            if peek(i, 0) == '%' {
                bump!();
                suffix.push('%');
            } else {
                while i < chars.len() && chars[i].is_ascii_alphabetic() {
                    suffix.push(bump!());
                }
            }
            let tok = match suffix.as_str() {
                "" => Tok::Number(n),
                "px" => Tok::Pixels(n),
                "%" => Tok::Percent(n),
                "s" => Tok::Seconds(n),
                "ms" => Tok::Seconds(n / 1000.0),
                "deg" => Tok::Number(n),
                _ => {
                    return Err(NekoError::new(
                        span,
                        format!(
                            "unknown number suffix `{suffix}` (expected `px`, `%`, `s`, `ms` or `deg`)"
                        ),
                    ));
                }
            };
            tokens.push(Token { tok, span });
            continue;
        }

        // Colors
        if c == '#' {
            bump!();
            let mut s = String::new();
            while i < chars.len() && chars[i].is_ascii_alphanumeric() {
                s.push(bump!());
            }
            let valid =
                matches!(s.len(), 3 | 4 | 6 | 8) && s.chars().all(|c| c.is_ascii_hexdigit());
            let color = if valid { Srgba::hex(&s).ok() } else { None };
            let Some(color) = color else {
                return Err(NekoError::new(
                    span,
                    format!("invalid color `#{s}` (expected 3, 4, 6 or 8 hex digits)"),
                ));
            };
            tokens.push(Token {
                tok: Tok::Color(color.into()),
                span,
            });
            continue;
        }

        // Strings
        if c == '"' || c == '\'' || c == '`' {
            let quote = bump!();
            let mut s = String::new();
            loop {
                if i >= chars.len() {
                    return Err(NekoError::new(span, "unterminated string literal"));
                }
                let c = bump!();
                if c == quote {
                    break;
                }
                if c == '\\' {
                    if i >= chars.len() {
                        return Err(NekoError::new(span, "unterminated string literal"));
                    }
                    let e = bump!();
                    s.push(match e {
                        'n' => '\n',
                        't' => '\t',
                        'r' => '\r',
                        '0' => '\0',
                        other => other,
                    });
                } else {
                    s.push(c);
                }
            }
            tokens.push(Token {
                tok: Tok::Str(s),
                span,
            });
            continue;
        }

        // Punctuation
        let two = (c, peek(i, 1));
        let (tok, len) = match two {
            ('.', '.') if peek(i, 2) == '=' => (Tok::DotDotEq, 3),
            ('.', '.') => (Tok::DotDot, 2),
            ('*', '*') => (Tok::StarStar, 2),
            ('=', '=') => (Tok::EqEq, 2),
            ('!', '=') => (Tok::NotEq, 2),
            ('<', '=') => (Tok::Le, 2),
            ('>', '=') => (Tok::Ge, 2),
            ('&', '&') => (Tok::AndAnd, 2),
            ('|', '|') => (Tok::OrOr, 2),
            ('{', _) => (Tok::LBrace, 1),
            ('}', _) => (Tok::RBrace, 1),
            ('(', _) => (Tok::LParen, 1),
            (')', _) => (Tok::RParen, 1),
            ('[', _) => (Tok::LBracket, 1),
            (']', _) => (Tok::RBracket, 1),
            (';', _) => (Tok::Semi, 1),
            (':', _) => (Tok::Colon, 1),
            (',', _) => (Tok::Comma, 1),
            ('.', _) => (Tok::Dot, 1),
            ('+', _) => (Tok::Plus, 1),
            ('-', _) => (Tok::Minus, 1),
            ('*', _) => (Tok::Star, 1),
            ('/', _) => (Tok::Slash, 1),
            ('%', _) => (Tok::Modulo, 1),
            ('^', _) => (Tok::Caret, 1),
            ('=', _) => (Tok::Eq, 1),
            ('<', _) => (Tok::Lt, 1),
            ('>', _) => (Tok::Gt, 1),
            ('!', _) => (Tok::Bang, 1),
            _ => {
                return Err(NekoError::new(span, format!("unexpected character `{c}`")));
            }
        };
        for _ in 0..len {
            bump!();
        }
        tokens.push(Token { tok, span });
    }

    tokens.push(Token {
        tok: Tok::Eof,
        span: Span { line, col },
    });
    Ok(tokens)
}
