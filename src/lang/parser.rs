//! A recursive descent parser for NekoMaid files.

use super::ast::*;
use super::lexer::{Tok, Token, tokenize};
use super::{NekoError, Span};
use crate::value::Value;

/// Parses NekoMaid source code into a [`Module`].
pub fn parse(src: &str) -> Result<Module, NekoError> {
    let tokens = tokenize(src)?;
    let mut p = Parser { tokens, pos: 0 };
    p.module()
}

/// Parses a single expression. Mostly useful for tests and tooling.
pub fn parse_expr(src: &str) -> Result<Expr, NekoError> {
    let tokens = tokenize(src)?;
    let mut p = Parser { tokens, pos: 0 };
    let e = p.expr()?;
    p.expect(&Tok::Eof)?;
    Ok(e)
}

/// The parser state.
struct Parser {
    /// The token stream.
    tokens: Vec<Token>,
    /// The index of the next token.
    pos: usize,
}

/// The result type used by the parser.
type PResult<T> = Result<T, NekoError>;

impl Parser {
    /// Returns the next token without consuming it.
    fn peek(&self) -> &Tok {
        &self.tokens[self.pos].tok
    }

    /// Returns the token after the next one.
    fn peek2(&self) -> &Tok {
        let i = (self.pos + 1).min(self.tokens.len() - 1);
        &self.tokens[i].tok
    }

    /// Returns the location of the next token.
    fn span(&self) -> Span {
        self.tokens[self.pos].span
    }

    /// Consumes the next token.
    fn next(&mut self) -> Token {
        let t = self.tokens[self.pos].clone();
        if self.pos < self.tokens.len() - 1 {
            self.pos += 1;
        }
        t
    }

    /// Creates an "expected X" error at the next token.
    fn error_expected(&self, what: &str) -> NekoError {
        NekoError::new(
            self.span(),
            format!("expected {what}, found {}", self.peek()),
        )
    }

    /// Consumes the given token, or returns an error.
    fn expect(&mut self, tok: &Tok) -> PResult<Span> {
        if self.peek() == tok {
            Ok(self.next().span)
        } else {
            Err(self.error_expected(&tok.to_string()))
        }
    }

    /// Consumes the given token if it is next.
    fn eat(&mut self, tok: &Tok) -> bool {
        if self.peek() == tok {
            self.next();
            true
        } else {
            false
        }
    }

    /// Consumes the given keyword if it is next.
    fn eat_word(&mut self, word: &str) -> bool {
        if self.peek().is_word(word) {
            self.next();
            true
        } else {
            false
        }
    }

    /// Consumes the given keyword, or returns an error.
    fn expect_word(&mut self, word: &str) -> PResult<Span> {
        if self.peek().is_word(word) {
            Ok(self.next().span)
        } else {
            Err(self.error_expected(&format!("`{word}`")))
        }
    }

    /// Consumes an identifier.
    fn ident(&mut self, what: &str) -> PResult<Ident> {
        match self.peek().clone() {
            Tok::Ident(name) => {
                let span = self.next().span;
                Ok(Ident { name, span })
            }
            _ => Err(self.error_expected(what)),
        }
    }

    /// Parses a module.
    fn module(&mut self) -> PResult<Module> {
        let mut items = Vec::new();
        loop {
            let span = self.span();
            match self.peek().clone() {
                Tok::Eof => break,
                Tok::Ident(word) => match word.as_str() {
                    "import" => {
                        self.next();
                        let path = match self.next().tok {
                            Tok::Str(s) => s,
                            _ => {
                                return Err(NekoError::new(
                                    span,
                                    "expected a string path after `import`",
                                ));
                            }
                        };
                        let condition = if self.eat_word("if") {
                            Some(self.expr()?)
                        } else {
                            None
                        };
                        self.expect(&Tok::Semi)?;
                        items.push(Item::Import(path, condition, span));
                    }
                    "arg" => {
                        self.next();
                        let name = self.ident("an arg name")?;
                        let values = if self.eat_word("of") {
                            Some(self.expr()?)
                        } else {
                            None
                        };
                        self.expect(&Tok::Semi)?;
                        items.push(Item::Arg(ArgDecl { name, values, span }));
                    }
                    "var" => {
                        self.next();
                        items.push(Item::Var(self.var_decl()?));
                    }
                    "style" => {
                        self.next();
                        items.push(Item::Style(self.style_block(span)?));
                    }
                    "layout" => {
                        self.next();
                        items.push(Item::Layout(self.layout_node(span)?));
                    }
                    "def" => {
                        self.next();
                        let name = self.ident("a widget name")?;
                        let condition = if self.eat_word("if") {
                            Some(self.expr()?)
                        } else {
                            None
                        };
                        let body = self.body()?;
                        items.push(Item::Def(WidgetDef {
                            name,
                            condition,
                            body,
                            span,
                        }));
                    }
                    "animation" => {
                        self.next();
                        items.push(Item::Animation(self.animation(span)?));
                    }
                    "local" => {
                        self.next();
                        items.push(Item::Local(self.var_decl()?));
                    }
                    "input" | "state" => {
                        return Err(NekoError::new(
                            span,
                            format!(
                                "`{word}` variables can only be declared at the top of a `def` block"
                            ),
                        ));
                    }
                    _ => {
                        return Err(self.error_expected(
                            "`var`, `local`, `layout`, `style`, `def`, `animation`, `arg` or `import`",
                        ));
                    }
                },
                _ => {
                    return Err(self.error_expected(
                        "`var`, `local`, `layout`, `style`, `def`, `animation` or `import`",
                    ));
                }
            }
        }
        Ok(Module { items })
    }

    /// Parses `name = expr;` after `var`, `local` or `input`.
    fn var_decl(&mut self) -> PResult<VarDecl> {
        let name = self.ident("a variable name")?;
        if matches!(self.peek(), Tok::Colon) {
            return Err(NekoError::new(
                self.span(),
                "variables are declared with `=`, not `:`",
            ));
        }
        self.expect(&Tok::Eq)?;
        let value = self.expr()?;
        self.expect(&Tok::Semi)?;
        Ok(VarDecl { name, value })
    }

    /// Parses a layout node after the `layout`/`with` keyword.
    fn layout_node(&mut self, span: Span) -> PResult<LayoutNode> {
        let widget = self.ident("a widget name")?;
        let mut node = LayoutNode {
            widget,
            output: None,
            for_each: None,
            condition: None,
            body: Vec::new(),
            span,
        };

        loop {
            let mspan = self.span();
            if self.eat_word("in") {
                if node.output.is_some() {
                    return Err(NekoError::new(mspan, "duplicate `in` modifier"));
                }
                node.output = Some(self.ident("an output name")?);
            } else if self.eat_word("for") {
                if node.for_each.is_some() {
                    return Err(NekoError::new(mspan, "duplicate `for` modifier"));
                }
                self.expect_word("local")?;
                let name = self.ident("a loop variable name")?;
                self.expect_word("of")?;
                let list = self.expr()?;
                node.for_each = Some((name, list));
            } else if self.eat_word("if") {
                if node.condition.is_some() {
                    return Err(NekoError::new(mspan, "duplicate `if` modifier"));
                }
                node.condition = Some(self.expr()?);
            } else {
                break;
            }
        }

        if !self.eat(&Tok::Semi) {
            node.body = self.body()?;
        }
        Ok(node)
    }

    /// Parses a `{ ... }` layout or widget body.
    fn body(&mut self) -> PResult<Vec<BodyItem>> {
        self.expect(&Tok::LBrace)?;
        let mut items = Vec::new();
        while !self.eat(&Tok::RBrace) {
            items.push(self.body_item()?);
        }
        Ok(items)
    }

    /// Parses a single body item.
    fn body_item(&mut self) -> PResult<BodyItem> {
        let span = self.span();
        let word = match self.peek() {
            Tok::Ident(w) => w.clone(),
            _ => {
                return Err(self
                    .error_expected("a property, `with`, `class`, `local`, `on`, `emit` or `}`"));
            }
        };

        if matches!(self.peek2(), Tok::Colon) {
            return Ok(BodyItem::Prop(self.prop_assign()?));
        }

        self.next();
        match word.as_str() {
            "with" | "layout" => Ok(BodyItem::Child(self.layout_node(span)?)),
            "local" => Ok(BodyItem::Local(self.var_decl()?)),
            "input" => Ok(BodyItem::Input(self.var_decl()?)),
            "state" => Ok(BodyItem::State(self.var_decl()?)),
            "var" => Ok(BodyItem::Var(self.var_decl()?)),
            "class" => {
                let name = self.ident("a class name")?;
                let condition = if self.eat_word("if") {
                    Some(self.expr()?)
                } else {
                    None
                };
                self.expect(&Tok::Semi)?;
                Ok(BodyItem::Class { name, condition })
            }
            "id" => {
                let name = self.ident("an element id")?;
                self.expect(&Tok::Semi)?;
                Ok(BodyItem::Id(name))
            }
            "output" => {
                let name = if matches!(self.peek(), Tok::Ident(_)) {
                    Some(self.ident("an output name")?)
                } else {
                    None
                };
                self.expect(&Tok::Semi)?;
                Ok(BodyItem::Output(name, span))
            }
            "on" => Ok(BodyItem::On(self.trigger(span)?)),
            "emit" => {
                let value = self.expr()?;
                self.expect_word("on")?;
                let on = Some(self.ident("an interaction name such as `down` or `changed`")?);
                let condition = if self.eat_word("if") {
                    Some(self.expr()?)
                } else {
                    None
                };
                self.expect(&Tok::Semi)?;
                Ok(BodyItem::Emit(EmitStmt {
                    value,
                    on,
                    condition,
                    span,
                }))
            }
            "style" => Ok(BodyItem::Style(self.style_block(span)?)),
            _ => Err(NekoError::new(
                span,
                format!(
                    "unexpected `{word}`; expected a property (`{word}: value;`), `with`, `class`, `local`, `on` or `emit`"
                ),
            )),
        }
    }

    /// Parses an `on` block after the `on` keyword.
    fn trigger(&mut self, span: Span) -> PResult<Trigger> {
        let kind = self.ident("a trigger such as `load`, `event` or `changed`")?;
        let arg = if self.eat(&Tok::LParen) {
            let e = self.expr()?;
            self.expect(&Tok::RParen)?;
            Some(e)
        } else {
            None
        };
        let local = if self.eat_word("local") {
            Some(self.ident("a variable name")?)
        } else {
            None
        };
        let condition = if self.eat_word("if") {
            Some(self.expr()?)
        } else {
            None
        };

        self.expect(&Tok::LBrace)?;
        let mut actions = Vec::new();
        while !self.eat(&Tok::RBrace) {
            let aspan = self.span();
            if matches!(self.peek2(), Tok::Colon) {
                actions.push(Action::Set(self.prop_assign()?));
            } else if self.eat_word("play") {
                let play = self.play()?;
                self.expect(&Tok::Semi)?;
                actions.push(Action::Play(play));
            } else if self.eat_word("emit") {
                let emit = self.emit_action(aspan)?;
                self.expect(&Tok::Semi)?;
                actions.push(Action::Emit(emit));
            } else if self.eat_word("set") {
                let name = self.ident("the name of a `state`")?;
                if matches!(self.peek(), Tok::Colon) {
                    return Err(NekoError::new(
                        self.span(),
                        "states are set with `=`, not `:`",
                    ));
                }
                self.expect(&Tok::Eq)?;
                let value = self.expr()?;
                self.expect(&Tok::Semi)?;
                actions.push(Action::SetState(name, value));
            } else {
                return Err(
                    self.error_expected("`play`, `emit`, `set`, a property assignment or `}`")
                );
            }
        }

        Ok(Trigger {
            kind,
            arg,
            local,
            condition,
            actions,
            span,
        })
    }

    /// Parses a play statement after the `play` keyword.
    fn play(&mut self) -> PResult<PlayStmt> {
        let animation = self.ident("an animation name or `none`")?;
        let (mut duration, mut speed, mut loops) = (None, None, None);
        let mut cont = false;
        loop {
            let span = self.span();
            if self.eat_word("for") {
                if duration.is_some() {
                    return Err(NekoError::new(span, "duplicate `for` in `play`"));
                }
                duration = Some(self.expr()?);
            } else if self.eat_word("at") {
                if speed.is_some() {
                    return Err(NekoError::new(span, "duplicate `at` in `play`"));
                }
                speed = Some(self.expr()?);
            } else if self.eat_word("loop") {
                if loops.is_some() {
                    return Err(NekoError::new(span, "duplicate `loop` in `play`"));
                }
                loops = Some(self.expr()?);
            } else if self.eat_word("continue") {
                if cont {
                    return Err(NekoError::new(span, "duplicate `continue` in `play`"));
                }
                cont = true;
            } else {
                break;
            }
        }
        // `then` waits for the last animation of an `and` group.
        let (and, then) = if self.eat_word("and") {
            self.expect_word("play")?;
            (Some(Box::new(self.play()?)), None)
        } else {
            (None, self.then()?)
        };
        Ok(PlayStmt {
            animation,
            duration,
            speed,
            loops,
            cont,
            and,
            then,
        })
    }

    /// Parses an optional `then play ...` or `then emit ...`.
    fn then(&mut self) -> PResult<Option<Box<Then>>> {
        if !self.eat_word("then") {
            return Ok(None);
        }
        let span = self.span();
        if self.eat_word("play") {
            Ok(Some(Box::new(Then::Play(self.play()?))))
        } else if self.eat_word("emit") {
            let emit = self.emit_action(span)?;
            let next = self.then()?;
            Ok(Some(Box::new(Then::Emit(emit, next))))
        } else {
            Err(self.error_expected("`play` or `emit` after `then`"))
        }
    }

    /// Parses `value [if cond]` after `emit` in `on` blocks, `then` and
    /// keyframes.
    fn emit_action(&mut self, span: Span) -> PResult<EmitStmt> {
        let value = self.expr()?;
        let condition = if self.eat_word("if") {
            Some(self.expr()?)
        } else {
            None
        };
        Ok(EmitStmt {
            value,
            on: None,
            condition,
            span,
        })
    }

    /// Parses `name: value [inherit] [target];`. The flags can be given in
    /// any order.
    fn prop_assign(&mut self) -> PResult<PropAssign> {
        let name = self.ident("a property name")?;
        self.expect(&Tok::Colon)?;
        let value = self.expr()?;
        let (mut inherit, mut target) = (false, false);
        loop {
            let span = self.span();
            let flag = if self.eat_word("inherit") {
                &mut inherit
            } else if self.eat_word("target") {
                &mut target
            } else {
                break;
            };
            if *flag {
                return Err(NekoError::new(span, "duplicate flag"));
            }
            *flag = true;
        }
        self.expect(&Tok::Semi)?;
        Ok(PropAssign {
            name,
            value,
            inherit,
            target,
        })
    }

    /// Parses a selector part, like `div +a !b`.
    fn selector(&mut self) -> PResult<SelectorPart> {
        let widget = if self.eat(&Tok::Star) {
            None
        } else {
            Some(self.ident("a widget name or `*`")?)
        };
        let mut part = SelectorPart {
            widget,
            with: Vec::new(),
            without: Vec::new(),
        };
        loop {
            if self.eat(&Tok::Plus) {
                part.with.push(self.ident("a class name")?);
            } else if self.eat(&Tok::Bang) {
                part.without.push(self.ident("a class name")?);
            } else {
                break;
            }
        }
        Ok(part)
    }

    /// Parses a style block after the `style`/`with` keyword.
    fn style_block(&mut self, span: Span) -> PResult<StyleBlock> {
        let selector = self.selector()?;
        let condition = if self.eat_word("if") {
            Some(self.expr()?)
        } else {
            None
        };
        self.expect(&Tok::LBrace)?;
        let mut body = Vec::new();
        while !self.eat(&Tok::RBrace) {
            let ispan = self.span();
            if matches!(self.peek2(), Tok::Colon) {
                body.push(StyleItem::Prop(self.prop_assign()?));
            } else if self.eat_word("with") {
                body.push(StyleItem::Nested(self.style_block(ispan)?));
            } else if self.eat_word("local") {
                body.push(StyleItem::Local(self.var_decl()?));
            } else if self.peek().is_word("class") {
                return Err(NekoError::new(
                    ispan,
                    "classes cannot be assigned in styles; use a selector such as `style div +my-class { }`",
                ));
            } else {
                return Err(self.error_expected("a property, `with`, `local` or `}`"));
            }
        }
        Ok(StyleBlock {
            selector,
            condition,
            body,
            span,
        })
    }

    /// Parses an animation after the `animation` keyword.
    fn animation(&mut self, span: Span) -> PResult<AnimationDef> {
        let name = self.ident("an animation name")?;
        let condition = if self.eat_word("if") {
            Some(self.expr()?)
        } else {
            None
        };
        let mut def = AnimationDef {
            name,
            condition,
            settings: Vec::new(),
            keyframes: Vec::new(),
            span,
        };
        self.expect(&Tok::LBrace)?;
        while !self.eat(&Tok::RBrace) {
            if matches!(self.peek2(), Tok::Colon) {
                let name = self.ident("a setting name")?;
                self.next();
                let value = self.expr()?;
                self.expect(&Tok::Semi)?;
                def.settings.push(PropAssign {
                    name,
                    value,
                    inherit: false,
                    target: false,
                });
            } else if self.eat_word("keyframes") {
                self.expect(&Tok::LBrace)?;
                while !self.eat(&Tok::RBrace) {
                    let kspan = self.span();
                    let pos = match self.next().tok {
                        Tok::Number(n) => KeyframePos::Number(n),
                        Tok::Percent(n) if (0.0..=100.0).contains(&n) => KeyframePos::Percent(n),
                        Tok::Percent(_) => {
                            return Err(NekoError::new(
                                kspan,
                                "keyframe percentages must be between 0% and 100%",
                            ));
                        }
                        _ => {
                            return Err(NekoError::new(
                                kspan,
                                "expected a keyframe position such as `0`, `0.5` or `50%`",
                            ));
                        }
                    };
                    self.expect(&Tok::LBrace)?;
                    let mut kf = Keyframe {
                        pos,
                        props: Vec::new(),
                        emits: Vec::new(),
                    };
                    while !self.eat(&Tok::RBrace) {
                        let espan = self.span();
                        if self.peek().is_word("emit") && !matches!(self.peek2(), Tok::Colon) {
                            self.next();
                            kf.emits.push(self.emit_action(espan)?);
                            self.expect(&Tok::Semi)?;
                        } else {
                            kf.props.push(self.prop_assign()?);
                        }
                    }
                    def.keyframes.push(kf);
                }
            } else {
                return Err(self.error_expected("`time`, `loop`, `ease`, `keyframes` or `}`"));
            }
        }
        Ok(def)
    }

    /// Parses an expression.
    pub(crate) fn expr(&mut self) -> PResult<Expr> {
        self.expr_bp(0)
    }

    /// Returns the infix operator at the cursor with its binding powers.
    fn infix_op(&self) -> Option<(BinaryOp, u8, u8)> {
        let op = match self.peek() {
            Tok::OrOr => BinaryOp::Or,
            Tok::AndAnd => BinaryOp::And,
            Tok::Ident(w) if w == "or" => BinaryOp::Or,
            Tok::Ident(w) if w == "and" => BinaryOp::And,
            Tok::Ident(w) if w == "is" => BinaryOp::Eq,
            Tok::EqEq => BinaryOp::Eq,
            Tok::NotEq => BinaryOp::Ne,
            Tok::Lt => BinaryOp::Lt,
            Tok::Le => BinaryOp::Le,
            Tok::Gt => BinaryOp::Gt,
            Tok::Ge => BinaryOp::Ge,
            Tok::DotDot => BinaryOp::Range,
            Tok::DotDotEq => BinaryOp::RangeInclusive,
            Tok::Plus => BinaryOp::Add,
            Tok::Minus => BinaryOp::Sub,
            Tok::Star => BinaryOp::Mul,
            Tok::Slash => BinaryOp::Div,
            Tok::Modulo => BinaryOp::Mod,
            Tok::Caret | Tok::StarStar => BinaryOp::Pow,
            _ => return None,
        };
        let (l, r) = match op {
            BinaryOp::Or => (1, 2),
            BinaryOp::And => (3, 4),
            BinaryOp::Eq
            | BinaryOp::Ne
            | BinaryOp::Lt
            | BinaryOp::Le
            | BinaryOp::Gt
            | BinaryOp::Ge => (7, 8),
            BinaryOp::Range | BinaryOp::RangeInclusive => (9, 10),
            BinaryOp::Add | BinaryOp::Sub => (11, 12),
            BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod => (13, 14),
            BinaryOp::Pow => (18, 17),
        };
        Some((op, l, r))
    }

    /// Pratt expression parser.
    fn expr_bp(&mut self, min_bp: u8) -> PResult<Expr> {
        let span = self.span();
        let mut lhs = match self.peek() {
            Tok::Ident(w) if w == "not" => {
                self.next();
                let e = self.expr_bp(5)?;
                Expr {
                    kind: ExprKind::Unary(UnaryOp::Not, Box::new(e)),
                    span,
                }
            }
            Tok::Bang => {
                self.next();
                let e = self.expr_bp(15)?;
                Expr {
                    kind: ExprKind::Unary(UnaryOp::Not, Box::new(e)),
                    span,
                }
            }
            Tok::Minus => {
                self.next();
                let e = self.expr_bp(15)?;
                Expr {
                    kind: ExprKind::Unary(UnaryOp::Neg, Box::new(e)),
                    span,
                }
            }
            Tok::Plus => {
                self.next();
                let e = self.expr_bp(15)?;
                Expr {
                    kind: ExprKind::Unary(UnaryOp::Plus, Box::new(e)),
                    span,
                }
            }
            _ => self.postfix()?,
        };

        while let Some((op, l, r)) = self.infix_op() {
            if l < min_bp {
                break;
            }
            let ospan = self.span();
            self.next();
            let rhs = self.expr_bp(r)?;
            lhs = Expr {
                kind: ExprKind::Binary(op, Box::new(lhs), Box::new(rhs)),
                span: ospan,
            };
        }
        Ok(lhs)
    }

    /// Parses a term followed by any field/index accesses.
    fn postfix(&mut self) -> PResult<Expr> {
        let mut e = self.term()?;
        loop {
            let span = self.span();
            if self.eat(&Tok::Dot) {
                let field = self.ident("a field name")?;
                e = Expr {
                    kind: ExprKind::Field(Box::new(e), field.name),
                    span,
                };
            } else if self.eat(&Tok::LBracket) {
                let idx = self.expr()?;
                self.expect(&Tok::RBracket)?;
                e = Expr {
                    kind: ExprKind::Index(Box::new(e), Box::new(idx)),
                    span,
                };
            } else {
                break;
            }
        }
        Ok(e)
    }

    /// Parses a single term.
    fn term(&mut self) -> PResult<Expr> {
        let span = self.span();
        let lit = |v: Value| Expr {
            kind: ExprKind::Lit(v),
            span,
        };
        let tok = self.peek().clone();
        let e = match tok {
            Tok::Number(n) | Tok::Seconds(n) => {
                self.next();
                lit(Value::Number(n))
            }
            Tok::Pixels(n) => {
                self.next();
                lit(Value::Pixels(n))
            }
            Tok::Percent(n) => {
                self.next();
                lit(Value::Percent(n))
            }
            Tok::Color(c) => {
                self.next();
                lit(Value::Color(c))
            }
            Tok::Str(s) => {
                self.next();
                lit(Value::from(s))
            }
            Tok::Var(name) => {
                self.next();
                Expr {
                    kind: ExprKind::Var(name),
                    span,
                }
            }
            Tok::Arg(name) => {
                self.next();
                Expr {
                    kind: ExprKind::Arg(name),
                    span,
                }
            }
            Tok::LParen => {
                self.next();
                let e = self.expr()?;
                self.expect(&Tok::RParen)?;
                e
            }
            Tok::LBracket => {
                self.next();
                let mut items = Vec::new();
                while !self.eat(&Tok::RBracket) {
                    items.push(self.expr()?);
                    if !self.eat(&Tok::Comma) {
                        self.expect(&Tok::RBracket)?;
                        break;
                    }
                }
                Expr {
                    kind: ExprKind::List(items),
                    span,
                }
            }
            Tok::LBrace => {
                self.next();
                let mut items = Vec::new();
                while !self.eat(&Tok::RBrace) {
                    let key = match self.next().tok {
                        Tok::Ident(s) | Tok::Str(s) => s,
                        _ => return Err(NekoError::new(span, "expected a dict key")),
                    };
                    self.expect(&Tok::Colon)?;
                    items.push((key, self.expr()?));
                    if !self.eat(&Tok::Comma) {
                        self.expect(&Tok::RBrace)?;
                        break;
                    }
                }
                Expr {
                    kind: ExprKind::Dict(items),
                    span,
                }
            }
            Tok::Ident(word) => {
                self.next();
                match word.as_str() {
                    "true" => lit(Value::Bool(true)),
                    "false" => lit(Value::Bool(false)),
                    "null" => lit(Value::Null),
                    "if" => {
                        let c = self.expr()?;
                        self.expect_word("then")?;
                        let a = self.expr()?;
                        self.expect_word("else")?;
                        let b = self.expr()?;
                        Expr {
                            kind: ExprKind::IfElse(Box::new(c), Box::new(a), Box::new(b)),
                            span,
                        }
                    }
                    "and" | "or" | "then" | "else" | "is" => {
                        return Err(NekoError::new(
                            span,
                            format!("unexpected keyword `{word}` in expression"),
                        ));
                    }
                    _ if matches!(self.peek(), Tok::LParen) => {
                        self.next();
                        let mut args = Vec::new();
                        while !self.eat(&Tok::RParen) {
                            args.push(self.expr()?);
                            if !self.eat(&Tok::Comma) {
                                self.expect(&Tok::RParen)?;
                                break;
                            }
                        }
                        Expr {
                            kind: ExprKind::Call(word, args),
                            span,
                        }
                    }
                    _ => lit(Value::from(word)),
                }
            }
            _ => return Err(self.error_expected("a value")),
        };
        Ok(e)
    }
}
