//! Compiled expressions and their evaluation.

use std::sync::Arc;

use bevy::prelude::*;

use crate::lang::ast::{BinaryOp, UnaryOp};
use crate::value::Value;

/// A reference to a variable slot: the frame template it lives in and its
/// index within that frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct VarRef {
    /// The frame template.
    pub frame: u32,
    /// The slot index within the frame.
    pub slot: u16,
}

/// The frame of [`VarRef`]s to `target.<property>` in keyframes. The slot is
/// the property id.
pub(crate) const TARGET_FRAME: u32 = u32::MAX;

/// The frame of [`VarRef`]s to `current.<property>` in keyframes. The slot
/// is the property id.
pub(crate) const CURRENT_FRAME: u32 = u32::MAX - 1;

/// A node of a compiled expression tree.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ENode {
    /// A constant.
    Const(Value),
    /// A dependency, indexing into [`CExpr::refs`].
    Ref(u16),
    /// A list constructor.
    List(Vec<ENode>),
    /// A dict constructor.
    Dict(Vec<(Arc<str>, ENode)>),
    /// A prefix operator.
    Unary(UnaryOp, Box<ENode>),
    /// An infix operator.
    Binary(BinaryOp, Box<ENode>, Box<ENode>),
    /// `if a then b else c`
    IfElse(Box<ENode>, Box<ENode>, Box<ENode>),
    /// `a.name`
    Field(Box<ENode>, Arc<str>),
    /// `a[b]`
    Index(Box<ENode>, Box<ENode>),
    /// A builtin function call.
    Call(Builtin, Vec<ENode>),
}

/// A compiled, non-constant expression.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CExpr {
    /// The expression tree.
    pub root: ENode,
    /// The variables this expression reads, in [`ENode::Ref`] order.
    pub refs: Vec<VarRef>,
}

/// A possibly constant expression.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ExprSrc {
    /// A constant value, folded at compile time.
    Const(Value),
    /// A dynamic expression.
    Dyn(Arc<CExpr>),
}

/// An error raised while evaluating an expression.
pub(crate) type EvalResult = Result<Value, String>;

/// Evaluates an expression tree. `get` resolves dependency indices to
/// values.
pub(crate) fn eval(node: &ENode, get: &dyn Fn(u16) -> Value) -> EvalResult {
    Ok(match node {
        ENode::Const(v) => v.clone(),
        ENode::Ref(i) => get(*i),
        ENode::List(items) => {
            let mut out = Vec::with_capacity(items.len());
            for i in items {
                out.push(eval(i, get)?);
            }
            Value::List(Arc::new(out))
        }
        ENode::Dict(items) => {
            let mut out = Vec::with_capacity(items.len());
            for (k, v) in items {
                out.push((k.clone(), eval(v, get)?));
            }
            Value::Dict(Arc::new(out))
        }
        ENode::Unary(op, e) => unary(*op, eval(e, get)?)?,
        ENode::Binary(BinaryOp::And, a, b) => {
            Value::Bool(eval(a, get)?.truthy() && eval(b, get)?.truthy())
        }
        ENode::Binary(BinaryOp::Or, a, b) => {
            Value::Bool(eval(a, get)?.truthy() || eval(b, get)?.truthy())
        }
        ENode::Binary(op, a, b) => binary(*op, eval(a, get)?, eval(b, get)?)?,
        ENode::IfElse(c, a, b) => {
            if eval(c, get)?.truthy() {
                eval(a, get)?
            } else {
                eval(b, get)?
            }
        }
        ENode::Field(e, name) => match eval(e, get)? {
            Value::Null => Value::Null,
            Value::Dict(d) => d
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.clone())
                .unwrap_or_default(),
            v => return Err(format!("cannot read field `{name}` of a {}", v.type_name())),
        },
        ENode::Index(e, i) => index(eval(e, get)?, eval(i, get)?)?,
        ENode::Call(f, args) => {
            let mut vals = Vec::with_capacity(args.len());
            for a in args {
                vals.push(eval(a, get)?);
            }
            (f.func)(&vals)?
        }
    })
}

/// Folds constant sub-trees of an expression. Returns an error if a constant
/// sub-tree fails to evaluate.
pub(crate) fn fold(node: ENode) -> Result<ENode, String> {
    let is_const = |n: &ENode| matches!(n, ENode::Const(_));
    let folded = match node {
        ENode::Const(_) | ENode::Ref(_) => return Ok(node),
        ENode::List(items) => ENode::List(items.into_iter().map(fold).collect::<Result<_, _>>()?),
        ENode::Dict(items) => ENode::Dict(
            items
                .into_iter()
                .map(|(k, v)| fold(v).map(|v| (k, v)))
                .collect::<Result<_, _>>()?,
        ),
        ENode::Unary(op, e) => ENode::Unary(op, Box::new(fold(*e)?)),
        ENode::Binary(op, a, b) => {
            let a = fold(*a)?;
            // Short circuit constant conditions.
            if let ENode::Const(v) = &a {
                match op {
                    BinaryOp::And if !v.truthy() => return Ok(ENode::Const(Value::Bool(false))),
                    BinaryOp::Or if v.truthy() => return Ok(ENode::Const(Value::Bool(true))),
                    _ => {}
                }
            }
            ENode::Binary(op, Box::new(a), Box::new(fold(*b)?))
        }
        ENode::IfElse(c, a, b) => {
            let c = fold(*c)?;
            if let ENode::Const(v) = &c {
                return if v.truthy() { fold(*a) } else { fold(*b) };
            }
            ENode::IfElse(Box::new(c), Box::new(fold(*a)?), Box::new(fold(*b)?))
        }
        ENode::Field(e, name) => ENode::Field(Box::new(fold(*e)?), name),
        ENode::Index(e, i) => ENode::Index(Box::new(fold(*e)?), Box::new(fold(*i)?)),
        ENode::Call(f, args) => {
            ENode::Call(f, args.into_iter().map(fold).collect::<Result<_, _>>()?)
        }
    };

    let all_const = match &folded {
        ENode::List(items) => items.iter().all(is_const),
        ENode::Dict(items) => items.iter().all(|(_, v)| is_const(v)),
        ENode::Unary(_, e) => is_const(e),
        ENode::Binary(_, a, b) => is_const(a) && is_const(b),
        ENode::Field(e, _) => is_const(e),
        ENode::Index(e, i) => is_const(e) && is_const(i),
        ENode::Call(f, args) => f.pure && args.iter().all(is_const),
        _ => false,
    };
    if all_const {
        let v = eval(&folded, &|_| Value::Null)?;
        Ok(ENode::Const(v))
    } else {
        Ok(folded)
    }
}

/// Applies a prefix operator.
fn unary(op: UnaryOp, v: Value) -> EvalResult {
    Ok(match (op, v) {
        (UnaryOp::Not, v) => Value::Bool(!v.truthy()),
        (UnaryOp::Neg, Value::Number(n)) => Value::Number(-n),
        (UnaryOp::Neg, Value::Pixels(n)) => Value::Pixels(-n),
        (UnaryOp::Neg, Value::Percent(n)) => Value::Percent(-n),
        (UnaryOp::Plus, v @ (Value::Number(_) | Value::Pixels(_) | Value::Percent(_))) => v,
        (op, v) => {
            let sym = if op == UnaryOp::Neg { "-" } else { "+" };
            return Err(format!("cannot apply `{sym}` to a {}", v.type_name()));
        }
    })
}

/// Rebuilds a numeric value with the unit of `like`.
fn with_unit(like: &Value, n: f64) -> Value {
    match like {
        Value::Pixels(_) => Value::Pixels(n),
        Value::Percent(_) => Value::Percent(n),
        _ => Value::Number(n),
    }
}

/// Returns the symbol of an operator, for error messages.
fn op_symbol(op: BinaryOp) -> &'static str {
    match op {
        BinaryOp::Add => "+",
        BinaryOp::Sub => "-",
        BinaryOp::Mul => "*",
        BinaryOp::Div => "/",
        BinaryOp::Mod => "%",
        BinaryOp::Pow => "^",
        BinaryOp::Range => "..",
        BinaryOp::RangeInclusive => "..=",
        BinaryOp::Eq => "==",
        BinaryOp::Ne => "!=",
        BinaryOp::Lt => "<",
        BinaryOp::Le => "<=",
        BinaryOp::Gt => ">",
        BinaryOp::Ge => ">=",
        BinaryOp::And => "and",
        BinaryOp::Or => "or",
    }
}

/// The maximum number of items a range may produce.
const MAX_RANGE: f64 = 100_000.0;

/// Applies an infix operator.
fn binary(op: BinaryOp, a: Value, b: Value) -> EvalResult {
    use Value::*;
    let err = |a: &Value, b: &Value| {
        Err(format!(
            "cannot apply `{}` to a {} and a {}",
            op_symbol(op),
            a.type_name(),
            b.type_name()
        ))
    };

    match op {
        BinaryOp::Eq => return Ok(Bool(a == b)),
        BinaryOp::Ne => return Ok(Bool(a != b)),
        BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
            let ord = match (&a, &b) {
                (String(x), String(y)) => x.cmp(y),
                _ => match (a.as_f64(), b.as_f64()) {
                    (Some(x), Some(y))
                        if a.type_name() == b.type_name()
                            || matches!(a, Number(_))
                            || matches!(b, Number(_)) =>
                    {
                        x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal)
                    }
                    _ => return err(&a, &b),
                },
            };
            use std::cmp::Ordering::*;
            return Ok(Bool(match op {
                BinaryOp::Lt => ord == Less,
                BinaryOp::Le => ord != Greater,
                BinaryOp::Gt => ord == Greater,
                _ => ord != Less,
            }));
        }
        BinaryOp::Range | BinaryOp::RangeInclusive => {
            let (Some(x), Some(y)) = (a.as_f64(), b.as_f64()) else {
                return err(&a, &b);
            };
            let (x, mut y) = (x.floor(), y.floor());
            if op == BinaryOp::RangeInclusive {
                y += 1.0;
            }
            if y - x > MAX_RANGE {
                return Err(format!("range is too large ({} items)", y - x));
            }
            let mut out = Vec::new();
            let mut i = x;
            while i < y {
                out.push(Number(i));
                i += 1.0;
            }
            return Ok(List(Arc::new(out)));
        }
        _ => {}
    }

    // String concatenation.
    if op == BinaryOp::Add {
        match (&a, &b) {
            (String(x), y) => return Ok(Value::from(format!("{x}{}", y.to_display_string()))),
            (x, String(y)) => return Ok(Value::from(format!("{}{y}", x.to_display_string()))),
            (List(x), List(y)) => {
                let mut out = Vec::with_capacity(x.len() + y.len());
                out.extend(x.iter().cloned());
                out.extend(y.iter().cloned());
                return Ok(List(Arc::new(out)));
            }
            (Dict(_), Dict(y)) => {
                let mut out = a.clone();
                if let Dict(d) = &mut out {
                    let d = Arc::make_mut(d);
                    for (k, v) in y.iter() {
                        match d.iter_mut().find(|(key, _)| key == k) {
                            Some(e) => e.1 = v.clone(),
                            None => d.push((k.clone(), v.clone())),
                        }
                    }
                }
                return Ok(out);
            }
            _ => {}
        }
    }

    let (Some(x), Some(y)) = (a.as_f64(), b.as_f64()) else {
        return err(&a, &b);
    };

    let same_unit = std::mem::discriminant(&a) == std::mem::discriminant(&b);
    let a_unitless = matches!(a, Number(_));
    let b_unitless = matches!(b, Number(_));

    Ok(match op {
        BinaryOp::Add | BinaryOp::Sub => {
            let n = if op == BinaryOp::Add { x + y } else { x - y };
            if same_unit || b_unitless {
                with_unit(&a, n)
            } else if a_unitless {
                with_unit(&b, n)
            } else {
                return err(&a, &b);
            }
        }
        BinaryOp::Mul => {
            if a_unitless {
                with_unit(&b, x * y)
            } else if b_unitless {
                with_unit(&a, x * y)
            } else {
                return err(&a, &b);
            }
        }
        BinaryOp::Div => {
            if same_unit {
                Number(x / y)
            } else if b_unitless {
                with_unit(&a, x / y)
            } else {
                return err(&a, &b);
            }
        }
        BinaryOp::Mod => {
            if same_unit || b_unitless {
                with_unit(&a, x.rem_euclid(y))
            } else {
                return err(&a, &b);
            }
        }
        BinaryOp::Pow => {
            if b_unitless {
                with_unit(&a, x.powf(y))
            } else {
                return err(&a, &b);
            }
        }
        _ => unreachable!(),
    })
}

/// Applies `a[b]`.
fn index(a: Value, b: Value) -> EvalResult {
    Ok(match (&a, &b) {
        (Value::Null, _) => Value::Null,
        (Value::List(l), Value::Number(n)) => {
            let i = *n as i64;
            let i = if i < 0 { l.len() as i64 + i } else { i };
            if i < 0 {
                Value::Null
            } else {
                l.get(i as usize).cloned().unwrap_or_default()
            }
        }
        (Value::Dict(_), Value::String(k)) => a.get(k).cloned().unwrap_or_default(),
        (Value::String(s), Value::Number(n)) => s
            .chars()
            .nth(*n as usize)
            .map(|c| Value::from(c.to_string()))
            .unwrap_or_default(),
        _ => {
            return Err(format!(
                "cannot index a {} with a {}",
                a.type_name(),
                b.type_name()
            ));
        }
    })
}

/// A builtin function.
#[derive(Clone, Copy)]
pub(crate) struct Builtin {
    /// The name of the function.
    pub name: &'static str,
    /// The minimum number of arguments.
    pub min_args: usize,
    /// The maximum number of arguments.
    pub max_args: usize,
    /// Whether the function is pure, and may be constant folded.
    pub pure: bool,
    /// The implementation.
    pub func: fn(&[Value]) -> EvalResult,
}

impl std::fmt::Debug for Builtin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}()", self.name)
    }
}

impl PartialEq for Builtin {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
    }
}

/// Gets a number argument.
fn num(args: &[Value], i: usize, fname: &str) -> Result<f64, String> {
    args.get(i)
        .and_then(Value::as_f64)
        .ok_or_else(|| format!("{fname}() expects a number as argument {}", i + 1))
}

/// Gets a string argument, converting other values to their display form.
fn text(args: &[Value], i: usize) -> String {
    args.get(i)
        .map(Value::to_display_string)
        .unwrap_or_default()
}

/// Gets a color argument.
fn color(args: &[Value], i: usize, fname: &str) -> Result<Color, String> {
    args.get(i)
        .and_then(Value::as_color)
        .ok_or_else(|| format!("{fname}() expects a color as argument {}", i + 1))
}

/// Applies a function to each number in a numeric value, keeping its unit.
fn map_num(args: &[Value], fname: &str, f: fn(f64) -> f64) -> EvalResult {
    let n = num(args, 0, fname)?;
    Ok(with_unit(&args[0], f(n)))
}

/// Defines the builtin function table.
macro_rules! builtins {
    ($( $name:literal [$min:literal, $max:literal] => $f:expr ),* $(,)?) => {
        /// All builtin functions.
        pub(crate) const BUILTINS: &[Builtin] = &[
            $(Builtin { name: $name, min_args: $min, max_args: $max, pure: true, func: $f }),*
        ];
    };
}

builtins! {
    "len" [1, 1] => |a| Ok(Value::Number(match &a[0] {
        Value::String(s) => s.chars().count(),
        Value::List(l) => l.len(),
        Value::Dict(d) => d.len(),
        Value::Null => 0,
        v => return Err(format!("len() cannot be used on a {}", v.type_name())),
    } as f64)),
    "str" [1, 1] => |a| Ok(Value::from(a[0].to_display_string())),
    "num" [1, 1] => |a| Ok(match &a[0] {
        Value::String(s) => s.trim().parse().map(Value::Number).unwrap_or_default(),
        Value::Bool(b) => Value::Number(if *b { 1.0 } else { 0.0 }),
        v => v.as_f64().map(Value::Number).unwrap_or_default(),
    }),
    "type" [1, 1] => |a| Ok(Value::from(a[0].type_name())),
    "default" [2, 2] => |a| Ok(if a[0].is_null() { a[1].clone() } else { a[0].clone() }),
    "upper" [1, 1] => |a| Ok(Value::from(text(a, 0).to_uppercase())),
    "lower" [1, 1] => |a| Ok(Value::from(text(a, 0).to_lowercase())),
    "trim" [1, 1] => |a| Ok(Value::from(text(a, 0).trim())),
    "starts_with" [2, 2] => |a| Ok(Value::Bool(match &a[0] {
        Value::String(s) => s.starts_with(&text(a, 1)),
        _ => false,
    })),
    "ends_with" [2, 2] => |a| Ok(Value::Bool(match &a[0] {
        Value::String(s) => s.ends_with(&text(a, 1)),
        _ => false,
    })),
    "contains" [2, 2] => |a| Ok(Value::Bool(match &a[0] {
        Value::String(s) => s.contains(&text(a, 1)),
        Value::List(l) => l.contains(&a[1]),
        Value::Dict(_) => a[0].get(&text(a, 1)).is_some(),
        _ => false,
    })),
    "replace" [3, 3] => |a| Ok(Value::from(text(a, 0).replace(&text(a, 1), &text(a, 2)))),
    "split" [2, 2] => |a| Ok(Value::list(text(a, 0).split(&text(a, 1)).map(Value::from))),
    "join" [1, 2] => |a| {
        let sep = if a.len() > 1 { text(a, 1) } else { String::new() };
        match &a[0] {
            Value::List(l) => Ok(Value::from(
                l.iter().map(Value::to_display_string).collect::<Vec<_>>().join(&sep),
            )),
            v => Err(format!("join() expects a list, found a {}", v.type_name())),
        }
    },
    "slice" [2, 3] => |a| {
        let start = num(a, 1, "slice")?.max(0.0) as usize;
        match &a[0] {
            Value::List(l) => {
                let end = if a.len() > 2 { num(a, 2, "slice")? as usize } else { l.len() };
                let end = end.min(l.len());
                Ok(Value::list(l.get(start.min(end) .. end).unwrap_or_default().iter().cloned()))
            }
            Value::String(s) => {
                let count = s.chars().count();
                let end = if a.len() > 2 { num(a, 2, "slice")? as usize } else { count };
                Ok(Value::from(s.chars().skip(start).take(end.saturating_sub(start)).collect::<String>()))
            }
            v => Err(format!("slice() expects a list or string, found a {}", v.type_name())),
        }
    },
    "reverse" [1, 1] => |a| match &a[0] {
        Value::List(l) => Ok(Value::list(l.iter().rev().cloned())),
        Value::String(s) => Ok(Value::from(s.chars().rev().collect::<String>())),
        v => Err(format!("reverse() expects a list or string, found a {}", v.type_name())),
    },
    "keys" [1, 1] => |a| match &a[0] {
        Value::Dict(d) => Ok(Value::list(d.iter().map(|(k, _)| Value::String(k.clone())))),
        v => Err(format!("keys() expects a dict, found a {}", v.type_name())),
    },
    "values" [1, 1] => |a| match &a[0] {
        Value::Dict(d) => Ok(Value::list(d.iter().map(|(_, v)| v.clone()))),
        v => Err(format!("values() expects a dict, found a {}", v.type_name())),
    },
    "fixed" [2, 2] => |a| {
        let n = num(a, 0, "fixed")?;
        let d = num(a, 1, "fixed")?.clamp(0.0, 20.0) as usize;
        Ok(Value::from(format!("{n:.d$}")))
    },
    "min" [1, 16] => |a| {
        let mut best = a[0].clone();
        for (i, v) in a.iter().enumerate().skip(1) {
            if num(a, i, "min")? < num(std::slice::from_ref(&best), 0, "min")? { best = v.clone(); }
        }
        Ok(best)
    },
    "max" [1, 16] => |a| {
        let mut best = a[0].clone();
        for (i, v) in a.iter().enumerate().skip(1) {
            if num(a, i, "max")? > num(std::slice::from_ref(&best), 0, "max")? { best = v.clone(); }
        }
        Ok(best)
    },
    "clamp" [3, 3] => |a| {
        let (x, lo, hi) = (num(a, 0, "clamp")?, num(a, 1, "clamp")?, num(a, 2, "clamp")?);
        Ok(with_unit(&a[0], x.max(lo).min(hi)))
    },
    "abs" [1, 1] => |a| map_num(a, "abs", f64::abs),
    "floor" [1, 1] => |a| map_num(a, "floor", f64::floor),
    "ceil" [1, 1] => |a| map_num(a, "ceil", f64::ceil),
    "round" [1, 1] => |a| map_num(a, "round", f64::round),
    "sqrt" [1, 1] => |a| map_num(a, "sqrt", f64::sqrt),
    "sin" [1, 1] => |a| Ok(Value::Number(num(a, 0, "sin")?.to_radians().sin())),
    "cos" [1, 1] => |a| Ok(Value::Number(num(a, 0, "cos")?.to_radians().cos())),
    "lerp" [3, 3] => |a| {
        let (x, y, t) = (num(a, 0, "lerp")?, num(a, 1, "lerp")?, num(a, 2, "lerp")?);
        Ok(with_unit(&a[0], x + (y - x) * t))
    },
    "px" [1, 1] => |a| Ok(Value::Pixels(num(a, 0, "px")?)),
    "percent" [1, 1] => |a| Ok(Value::Percent(num(a, 0, "percent")?)),
    "rgb" [3, 3] => |a| Ok(Value::Color(Color::srgb_u8(
        num(a, 0, "rgb")?.clamp(0.0, 255.0) as u8,
        num(a, 1, "rgb")?.clamp(0.0, 255.0) as u8,
        num(a, 2, "rgb")?.clamp(0.0, 255.0) as u8,
    ))),
    "rgba" [4, 4] => |a| Ok(Value::Color(Color::srgba_u8(
        num(a, 0, "rgba")?.clamp(0.0, 255.0) as u8,
        num(a, 1, "rgba")?.clamp(0.0, 255.0) as u8,
        num(a, 2, "rgba")?.clamp(0.0, 255.0) as u8,
        (num(a, 3, "rgba")?.clamp(0.0, 1.0) * 255.0) as u8,
    ))),
    "hsl" [3, 3] => |a| Ok(Value::Color(Color::hsl(
        num(a, 0, "hsl")? as f32,
        num(a, 1, "hsl")? as f32,
        num(a, 2, "hsl")? as f32,
    ))),
    "hsla" [4, 4] => |a| Ok(Value::Color(Color::hsla(
        num(a, 0, "hsla")? as f32,
        num(a, 1, "hsla")? as f32,
        num(a, 2, "hsla")? as f32,
        num(a, 3, "hsla")? as f32,
    ))),
    "alpha" [2, 2] => |a| Ok(Value::Color(color(a, 0, "alpha")?.with_alpha(num(a, 1, "alpha")? as f32))),
    "mix" [3, 3] => |a| {
        let (x, y) = (color(a, 0, "mix")?, color(a, 1, "mix")?);
        Ok(Value::Color(mix_colors(x, y, num(a, 2, "mix")? as f32)))
    },
}

/// Linearly interpolates two colors in linear RGB space.
pub(crate) fn mix_colors(a: Color, b: Color, t: f32) -> Color {
    let (a, b) = (a.to_linear(), b.to_linear());
    Color::LinearRgba(LinearRgba::new(
        a.red + (b.red - a.red) * t,
        a.green + (b.green - a.green) * t,
        a.blue + (b.blue - a.blue) * t,
        a.alpha + (b.alpha - a.alpha) * t,
    ))
}

/// Looks up a builtin function by name.
pub(crate) fn find_builtin(name: &str) -> Option<Builtin> {
    BUILTINS.iter().find(|b| b.name == name).copied()
}

/// Interpolates two property values for animations.
pub(crate) fn interpolate(a: &Value, b: &Value, t: f32) -> Value {
    let td = t as f64;
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => Value::Number(x + (y - x) * td),
        (Value::Pixels(x), Value::Pixels(y)) => Value::Pixels(x + (y - x) * td),
        (Value::Percent(x), Value::Percent(y)) => Value::Percent(x + (y - x) * td),
        (Value::Number(x), Value::Pixels(y)) | (Value::Pixels(x), Value::Number(y)) => {
            Value::Pixels(x + (y - x) * td)
        }
        _ => match (a.as_color(), b.as_color()) {
            (Some(x), Some(y))
                if !matches!(a, Value::String(_)) || !matches!(b, Value::String(_)) =>
            {
                Value::Color(mix_colors(x, y, t))
            }
            _ => {
                if t < 1.0 {
                    a.clone()
                } else {
                    b.clone()
                }
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::parse_expr;

    /// Compiles and evaluates a constant expression via folding.
    fn ev(src: &str) -> Result<Value, String> {
        let e = parse_expr(src).unwrap();
        let node = super::super::compile_const_expr(&e).map_err(|e| e.message)?;
        Ok(node)
    }

    #[test]
    fn arithmetic() {
        assert_eq!(ev("1 + 2 * 3").unwrap(), Value::Number(7.0));
        assert_eq!(ev("12px * 2").unwrap(), Value::Pixels(24.0));
        assert_eq!(ev("2 * 12px").unwrap(), Value::Pixels(24.0));
        assert_eq!(ev("10px + 5").unwrap(), Value::Pixels(15.0));
        assert_eq!(ev("10px / 2px").unwrap(), Value::Number(5.0));
        assert_eq!(ev("50% - 10%").unwrap(), Value::Percent(40.0));
        assert_eq!(ev("-5px").unwrap(), Value::Pixels(-5.0));
        assert_eq!(ev("2 ^ 3").unwrap(), Value::Number(8.0));
        assert_eq!(ev("7 % 3").unwrap(), Value::Number(1.0));
        assert!(ev("10px + 5%").is_err());
    }

    #[test]
    fn strings_and_logic() {
        assert_eq!(ev("\"selected \" + 5").unwrap(), Value::from("selected 5"));
        assert_eq!(ev("not true").unwrap(), Value::Bool(false));
        assert_eq!(ev("1 < 2 and 3 >= 3").unwrap(), Value::Bool(true));
        assert_eq!(ev("\"a\" is \"a\"").unwrap(), Value::Bool(true));
        assert_eq!(
            ev("if 1 > 2 then \"x\" else \"y\"").unwrap(),
            Value::from("y")
        );
    }

    #[test]
    fn collections() {
        assert_eq!(ev("[1, 2, 3][1]").unwrap(), Value::Number(2.0));
        assert_eq!(ev("[1, 2, 3][-1]").unwrap(), Value::Number(3.0));
        assert_eq!(
            ev("{ name: \"Slime\" }.name").unwrap(),
            Value::from("Slime")
        );
        assert_eq!(ev("{ name: \"Slime\" }.missing").unwrap(), Value::Null);
        assert_eq!(ev("len(0..5)").unwrap(), Value::Number(5.0));
        assert_eq!(ev("len(1..=5)").unwrap(), Value::Number(5.0));
        assert_eq!(ev("[1] + [2]").unwrap(), Value::list([1, 2]));
    }

    #[test]
    fn functions() {
        assert_eq!(
            ev("starts_with(\"found it\", \"found\")").unwrap(),
            Value::Bool(true)
        );
        assert_eq!(ev("max(1, 5, 3)").unwrap(), Value::Number(5.0));
        assert_eq!(ev("clamp(15px, 0, 10)").unwrap(), Value::Pixels(10.0));
        assert_eq!(ev("fixed(3.14159, 2)").unwrap(), Value::from("3.14"));
        assert_eq!(ev("join([1, 2], \", \")").unwrap(), Value::from("1, 2"));
        assert_eq!(ev("default(null, 4)").unwrap(), Value::Number(4.0));
        assert!(ev("rgb(255, 0, 0)").is_ok());
    }
}
