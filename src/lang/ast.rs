//! The abstract syntax tree of a NekoMaid module.

use super::Span;
use crate::value::Value;

/// An identifier with its location.
#[derive(Debug, Clone, PartialEq)]
pub struct Ident {
    /// The name.
    pub name: String,
    /// The location.
    pub span: Span,
}

/// A parsed NekoMaid file.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Module {
    /// Top level items, in source order.
    pub items: Vec<Item>,
}

/// A top level item.
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    /// `import "path" [if cond];`
    Import(String, Option<Expr>, Span),
    /// `arg name [of [values...]];` A compile-time arg.
    Arg(ArgDecl),
    /// Items that only exist when a compile-time condition holds. Created when
    /// resolving `import "path" if cond;`.
    Block(Option<Expr>, Vec<Item>),
    /// `var name = expr;`
    Var(VarDecl),
    /// `local name = expr;` A global that the engine cannot change.
    Local(VarDecl),
    /// `style selector { ... }`
    Style(StyleBlock),
    /// `layout widget { ... }`
    Layout(LayoutNode),
    /// `def name { ... }`
    Def(WidgetDef),
    /// `animation name { ... }`
    Animation(AnimationDef),
}

/// A compile-time arg declaration.
#[derive(Debug, Clone, PartialEq)]
pub struct ArgDecl {
    /// The arg name.
    pub name: Ident,
    /// The allowed values. `None` for `arg name;`, which means `[false, true]`.
    pub values: Option<Expr>,
    /// The location.
    pub span: Span,
}

/// A variable declaration: `var`, `local` or `input`.
#[derive(Debug, Clone, PartialEq)]
pub struct VarDecl {
    /// The variable name.
    pub name: Ident,
    /// The value (or default value) expression.
    pub value: Expr,
}

/// A layout element, used for `layout` and `with`.
#[derive(Debug, Clone, PartialEq)]
pub struct LayoutNode {
    /// The widget name.
    pub widget: Ident,
    /// `in <output>`
    pub output: Option<Ident>,
    /// `for local <name> of <expr>`
    pub for_each: Option<(Ident, Expr)>,
    /// `if <expr>`
    pub condition: Option<Expr>,
    /// The body.
    pub body: Vec<BodyItem>,
    /// Location of the node.
    pub span: Span,
}

/// An item within a `layout`, `with`, `def`, or `style` body.
#[derive(Debug, Clone, PartialEq)]
pub enum BodyItem {
    /// `name: expr;`
    Prop(PropAssign),
    /// `local name = expr;`
    Local(VarDecl),
    /// `input name = expr;`
    Input(VarDecl),
    /// `state name = expr;` A variable of a widget instance that `set` can
    /// change. (Only valid at the top of a `def`.)
    State(VarDecl),
    /// `var name = expr;` (Only valid at the top level.)
    Var(VarDecl),
    /// `class name [if expr];`
    Class {
        /// The class name.
        name: Ident,
        /// An optional condition.
        condition: Option<Expr>,
    },
    /// `with widget ... { }` or `layout widget ... { }`
    Child(LayoutNode),
    /// `output [name];`
    Output(Option<Ident>, Span),
    /// `id name;` A unique name, under which the element's state is kept.
    Id(Ident),
    /// `on trigger ... { }`
    On(Trigger),
    /// `emit expr on interaction [if expr];`
    Emit(EmitStmt),
    /// A nested `style` (Not valid inside layouts or widgets.)
    Style(StyleBlock),
}

/// A property assignment.
#[derive(Debug, Clone, PartialEq)]
pub struct PropAssign {
    /// The property name.
    pub name: Ident,
    /// The value.
    pub value: Expr,
    /// Whether the value is passed down to descendants that do not set the
    /// property themselves. (`name: value inherit;`)
    pub inherit: bool,
    /// Whether the value only sets the property's target, leaving the shown
    /// value for animations to move. (`name: value target;`)
    pub target: bool,
}

/// An `emit` statement.
#[derive(Debug, Clone, PartialEq)]
pub struct EmitStmt {
    /// The emitted value.
    pub value: Expr,
    /// The interaction that triggers the emit. `None` inside of `on` blocks.
    pub on: Option<Ident>,
    /// An optional condition.
    pub condition: Option<Expr>,
    /// The location.
    pub span: Span,
}

/// An `on` block.
#[derive(Debug, Clone, PartialEq)]
pub struct Trigger {
    /// The trigger kind. (`load`, `event`, `changed`, ...)
    pub kind: Ident,
    /// The trigger argument, such as the class name or variable.
    pub arg: Option<Expr>,
    /// `local <name>` binding the trigger's value.
    pub local: Option<Ident>,
    /// `if <expr>`
    pub condition: Option<Expr>,
    /// The actions to run.
    pub actions: Vec<Action>,
    /// The location.
    pub span: Span,
}

/// An action inside an `on` block.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// `play anim [for duration] [at speed] [loop count] [then play ...];`
    Play(PlayStmt),
    /// `name: expr;`
    Set(PropAssign),
    /// `emit expr;`
    Emit(EmitStmt),
    /// `set name = expr;` Changes a `state` of the enclosing widget.
    SetState(Ident, Expr),
}

/// A `play` statement.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayStmt {
    /// The animation to play, or `none`.
    pub animation: Ident,
    /// How long to play the animation for before running `then`.
    pub duration: Option<Expr>,
    /// The speed multiplier. (`at 1.5`)
    pub speed: Option<Expr>,
    /// The number of cycles to play. (`loop 2`)
    pub loops: Option<Expr>,
    /// Whether to leave the animation alone if it is already running.
    /// (`continue`)
    pub cont: bool,
    /// A play statement started at the same time. (`and play ...`) When
    /// present, `then` belongs to it instead.
    pub and: Option<Box<PlayStmt>>,
    /// What to do afterwards.
    pub then: Option<Box<Then>>,
}

/// A step after `then` in a `play` statement.
#[derive(Debug, Clone, PartialEq)]
pub enum Then {
    /// `then play ...`
    Play(PlayStmt),
    /// `then emit value [if cond] [then ...]`
    Emit(EmitStmt, Option<Box<Then>>),
}

/// A selector part, such as `div +header !hidden`.
#[derive(Debug, Clone, PartialEq)]
pub struct SelectorPart {
    /// The widget name, or `None` for `*`.
    pub widget: Option<Ident>,
    /// Required classes.
    pub with: Vec<Ident>,
    /// Forbidden classes.
    pub without: Vec<Ident>,
}

/// A `style` block.
#[derive(Debug, Clone, PartialEq)]
pub struct StyleBlock {
    /// The selector.
    pub selector: SelectorPart,
    /// An optional condition.
    pub condition: Option<Expr>,
    /// The body. (Properties, locals and nested `with` styles.)
    pub body: Vec<StyleItem>,
    /// The location.
    pub span: Span,
}

/// An item within a style block.
#[derive(Debug, Clone, PartialEq)]
pub enum StyleItem {
    /// `name: expr;`
    Prop(PropAssign),
    /// `local name = expr;`
    Local(VarDecl),
    /// `with selector { }`
    Nested(StyleBlock),
}

/// A widget definition.
#[derive(Debug, Clone, PartialEq)]
pub struct WidgetDef {
    /// The widget name.
    pub name: Ident,
    /// Only define the widget when this compile-time condition holds.
    pub condition: Option<Expr>,
    /// The body.
    pub body: Vec<BodyItem>,
    /// The location.
    pub span: Span,
}

/// An animation definition.
#[derive(Debug, Clone, PartialEq)]
pub struct AnimationDef {
    /// The animation name.
    pub name: Ident,
    /// Only define the animation when this compile-time condition holds.
    pub condition: Option<Expr>,
    /// Settings such as `time`, `loop` and `ease`.
    pub settings: Vec<PropAssign>,
    /// The keyframes, in source order.
    pub keyframes: Vec<Keyframe>,
    /// The location.
    pub span: Span,
}

/// A keyframe of an animation.
#[derive(Debug, Clone, PartialEq)]
pub struct Keyframe {
    /// The position.
    pub pos: KeyframePos,
    /// The animated properties.
    pub props: Vec<PropAssign>,
    /// Events emitted when the animation reaches the keyframe.
    pub emits: Vec<EmitStmt>,
}

/// An expression with its location.
#[derive(Debug, Clone, PartialEq)]
pub struct Expr {
    /// The expression.
    pub kind: ExprKind,
    /// The location.
    pub span: Span,
}

/// The kinds of expressions.
#[derive(Debug, Clone, PartialEq)]
pub enum ExprKind {
    /// A constant.
    Lit(Value),
    /// `$name`
    Var(String),
    /// `@name`, a compile-time arg.
    Arg(String),
    /// `[a, b, c]`
    List(Vec<Expr>),
    /// `{ key: value }`
    Dict(Vec<(String, Expr)>),
    /// A prefix operator.
    Unary(UnaryOp, Box<Expr>),
    /// An infix operator.
    Binary(BinaryOp, Box<Expr>, Box<Expr>),
    /// `if a then b else c`
    IfElse(Box<Expr>, Box<Expr>, Box<Expr>),
    /// `a.name`
    Field(Box<Expr>, String),
    /// `a[b]`
    Index(Box<Expr>, Box<Expr>),
    /// `name(args...)`
    Call(String, Vec<Expr>),
}

/// Prefix operators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    /// `not` / `!`
    Not,
    /// `-`
    Neg,
    /// `+`
    Plus,
}

/// Infix operators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    /// `+`
    Add,
    /// `-`
    Sub,
    /// `*`
    Mul,
    /// `/`
    Div,
    /// `%`
    Mod,
    /// `^` / `**`
    Pow,
    /// `..`
    Range,
    /// `..=`
    RangeInclusive,
    /// `==` / `is`
    Eq,
    /// `!=`
    Ne,
    /// `<`
    Lt,
    /// `<=`
    Le,
    /// `>`
    Gt,
    /// `>=`
    Ge,
    /// `and` / `&&`
    And,
    /// `or` / `||`
    Or,
}

/// The position of a keyframe.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum KeyframePos {
    /// A plain number, normalized against the other plain numbers.
    Number(f64),
    /// A percentage of the animation, from 0% to 100%.
    Percent(f64),
}
