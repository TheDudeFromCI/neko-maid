//! The dynamic value type used by NekoMaid expressions, variables and
//! properties.

use std::fmt;
use std::sync::Arc;

use bevy::color::palettes::css;
use bevy::prelude::*;

/// A dynamically typed NekoMaid value.
///
/// Values are cheap to clone: strings, lists and dicts are reference counted.
#[derive(Debug, Clone, Default)]
pub enum Value {
    /// The absence of a value.
    #[default]
    Null,

    /// A boolean.
    Bool(bool),

    /// A unitless number.
    Number(f64),

    /// A length in logical pixels. (`12px`)
    Pixels(f64),

    /// A percentage. (`50%`)
    Percent(f64),

    /// A color. (`#ff00aa`)
    Color(Color),

    /// A string. (`"Hello"`)
    String(Arc<str>),

    /// An image handle supplied by the engine, usable as an `img` source.
    Image(Handle<Image>),

    /// An ordered list of values. (`[1, 2, 3]`)
    List(Arc<Vec<Value>>),

    /// An ordered set of key/value pairs. (`{ name: "Slime", hp: 10 }`)
    Dict(Arc<Vec<(Arc<str>, Value)>>),
}

impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Value::Null, Value::Null) => true,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Number(a), Value::Number(b)) => a == b,
            (Value::Pixels(a), Value::Pixels(b)) => a == b,
            (Value::Percent(a), Value::Percent(b)) => a == b,
            (Value::Color(a), Value::Color(b)) => a == b,
            (Value::String(a), Value::String(b)) => a == b,
            (Value::Image(a), Value::Image(b)) => a == b,
            (Value::List(a), Value::List(b)) => Arc::ptr_eq(a, b) || a == b,
            (Value::Dict(a), Value::Dict(b)) => Arc::ptr_eq(a, b) || a == b,
            _ => false,
        }
    }
}

impl Value {
    /// Creates a pixel value.
    pub fn px(value: impl Into<f64>) -> Self {
        Value::Pixels(value.into())
    }

    /// Creates a percentage value.
    pub fn percent(value: impl Into<f64>) -> Self {
        Value::Percent(value.into())
    }

    /// Creates a string value.
    pub fn string(value: impl AsRef<str>) -> Self {
        Value::String(Arc::from(value.as_ref()))
    }

    /// Creates a list value from an iterator of values.
    pub fn list<T: Into<Value>>(items: impl IntoIterator<Item = T>) -> Self {
        Value::List(Arc::new(items.into_iter().map(Into::into).collect()))
    }

    /// Creates a dict value from an iterator of key/value pairs.
    ///
    /// ```
    /// # use neko_maid::value::Value;
    /// let enemy = Value::dict([("name", Value::from("Slime")), ("hp", Value::from(10))]);
    /// assert_eq!(enemy.get("name"), Some(&Value::from("Slime")));
    /// ```
    pub fn dict<K: AsRef<str>, V: Into<Value>>(items: impl IntoIterator<Item = (K, V)>) -> Self {
        let mut out: Vec<(Arc<str>, Value)> = Vec::new();
        for (k, v) in items {
            let k = k.as_ref();
            let v = v.into();
            match out.iter_mut().find(|(key, _)| &**key == k) {
                Some(entry) => entry.1 = v,
                None => out.push((Arc::from(k), v)),
            }
        }
        Value::Dict(Arc::new(out))
    }

    /// Returns the name of this value's type.
    pub fn type_name(&self) -> &'static str {
        match self {
            Value::Null => "null",
            Value::Bool(_) => "boolean",
            Value::Number(_) => "number",
            Value::Pixels(_) => "pixels",
            Value::Percent(_) => "percent",
            Value::Color(_) => "color",
            Value::String(_) => "string",
            Value::Image(_) => "image",
            Value::List(_) => "list",
            Value::Dict(_) => "dict",
        }
    }

    /// Returns whether this value is considered "true" in a condition.
    ///
    /// `null`, `false`, `0`, `""`, `[]` and `{}` are falsy. Everything else is
    /// truthy.
    pub fn truthy(&self) -> bool {
        match self {
            Value::Null => false,
            Value::Bool(b) => *b,
            Value::Number(n) | Value::Pixels(n) | Value::Percent(n) => *n != 0.0,
            Value::Color(_) | Value::Image(_) => true,
            Value::String(s) => !s.is_empty(),
            Value::List(l) => !l.is_empty(),
            Value::Dict(d) => !d.is_empty(),
        }
    }

    /// Returns whether this value is `null`.
    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }

    /// Gets a field of a dict value.
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Dict(d) => d.iter().find(|(k, _)| &**k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// Gets an item of a list value.
    pub fn index(&self, index: usize) -> Option<&Value> {
        match self {
            Value::List(l) => l.get(index),
            _ => None,
        }
    }

    /// Returns the value as a string slice, if it is a string.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(s) => Some(s),
            _ => None,
        }
    }

    /// Returns the value as a list slice, if it is a list.
    pub fn as_list(&self) -> Option<&[Value]> {
        match self {
            Value::List(l) => Some(l),
            _ => None,
        }
    }

    /// Returns the numeric component of number, pixel and percent values.
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Number(n) | Value::Pixels(n) | Value::Percent(n) => Some(*n),
            _ => None,
        }
    }

    /// Returns the numeric component as an `f32`.
    pub fn as_f32(&self) -> Option<f32> {
        self.as_f64().map(|n| n as f32)
    }

    /// Returns the value as a bool, if it is a boolean.
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// Converts this value into a color. Strings are interpreted as CSS color
    /// names (`red`, `transparent`, ...) or hex codes.
    pub fn as_color(&self) -> Option<Color> {
        match self {
            Value::Color(c) => Some(*c),
            Value::String(s) => named_color(s).or_else(|| Srgba::hex(s).ok().map(Color::from)),
            _ => None,
        }
    }

    /// Converts this value into a Bevy UI [`Val`].
    ///
    /// Unitless numbers are treated as pixels and the string `auto` maps to
    /// [`Val::Auto`].
    pub fn as_val(&self) -> Option<Val> {
        match self {
            Value::Pixels(n) | Value::Number(n) => Some(Val::Px(*n as f32)),
            Value::Percent(n) => Some(Val::Percent(*n as f32)),
            Value::String(s) => match &**s {
                "auto" => Some(Val::Auto),
                s if s.ends_with("vw") => s[..s.len() - 2].parse().ok().map(Val::Vw),
                s if s.ends_with("vh") => s[..s.len() - 2].parse().ok().map(Val::Vh),
                _ => None,
            },
            _ => None,
        }
    }

    /// Writes the value the way it would be shown in a text element. Strings
    /// are not quoted.
    pub fn to_display_string(&self) -> String {
        match self {
            Value::String(s) => s.to_string(),
            v => v.to_string(),
        }
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Null => write!(f, "null"),
            Value::Bool(b) => write!(f, "{b}"),
            Value::Number(n) => write!(f, "{n}"),
            Value::Pixels(n) => write!(f, "{n}px"),
            Value::Percent(n) => write!(f, "{n}%"),
            Value::Color(c) => write!(f, "{}", c.to_srgba().to_hex()),
            Value::String(s) => write!(f, "{s:?}"),
            Value::Image(_) => f.write_str("<image>"),
            Value::List(l) => {
                write!(f, "[")?;
                for (i, v) in l.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{v}")?;
                }
                write!(f, "]")
            }
            Value::Dict(d) => {
                write!(f, "{{")?;
                for (i, (k, v)) in d.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{k}: {v}")?;
                }
                write!(f, "}}")
            }
        }
    }
}

macro_rules! impl_from_number {
    ($($t:ty),*) => {
        $(impl From<$t> for Value {
            fn from(value: $t) -> Self {
                Value::Number(value as f64)
            }
        })*
    };
}
impl_from_number!(f32, f64, i8, i16, i32, i64, u8, u16, u32, u64, usize, isize);

impl From<bool> for Value {
    fn from(value: bool) -> Self {
        Value::Bool(value)
    }
}

impl From<&str> for Value {
    fn from(value: &str) -> Self {
        Value::String(Arc::from(value))
    }
}

impl From<String> for Value {
    fn from(value: String) -> Self {
        Value::String(Arc::from(value))
    }
}

impl From<&String> for Value {
    fn from(value: &String) -> Self {
        Value::String(Arc::from(value.as_str()))
    }
}

impl From<Arc<str>> for Value {
    fn from(value: Arc<str>) -> Self {
        Value::String(value)
    }
}

impl From<Color> for Value {
    fn from(value: Color) -> Self {
        Value::Color(value)
    }
}

impl From<Handle<Image>> for Value {
    fn from(value: Handle<Image>) -> Self {
        Value::Image(value)
    }
}

impl From<Srgba> for Value {
    fn from(value: Srgba) -> Self {
        Value::Color(value.into())
    }
}

impl From<Val> for Value {
    fn from(value: Val) -> Self {
        match value {
            Val::Px(n) => Value::Pixels(n as f64),
            Val::Percent(n) => Value::Percent(n as f64),
            Val::Auto => Value::from("auto"),
            Val::Vw(n) => Value::String(Arc::from(format!("{n}vw"))),
            Val::Vh(n) => Value::String(Arc::from(format!("{n}vh"))),
            _ => Value::Null,
        }
    }
}

impl<T: Into<Value>> From<Vec<T>> for Value {
    fn from(value: Vec<T>) -> Self {
        Value::list(value)
    }
}

impl<T: Into<Value>> From<Option<T>> for Value {
    fn from(value: Option<T>) -> Self {
        value.map(Into::into).unwrap_or(Value::Null)
    }
}

/// Looks up a CSS named color.
pub fn named_color(name: &str) -> Option<Color> {
    let c = match name {
        "transparent" | "none" => return Some(Color::NONE),
        "black" => css::BLACK,
        "white" => css::WHITE,
        "red" => css::RED,
        "green" => css::GREEN,
        "lime" => css::LIME,
        "blue" => css::BLUE,
        "yellow" => css::YELLOW,
        "cyan" | "aqua" => css::AQUA,
        "magenta" | "fuchsia" => css::FUCHSIA,
        "gray" | "grey" => css::GRAY,
        "silver" => css::SILVER,
        "maroon" => css::MAROON,
        "olive" => css::OLIVE,
        "navy" => css::NAVY,
        "purple" => css::PURPLE,
        "teal" => css::TEAL,
        "orange" => css::ORANGE,
        "pink" => css::PINK,
        "brown" => css::BROWN,
        "gold" => css::GOLD,
        "indigo" => css::INDIGO,
        "violet" => css::VIOLET,
        "crimson" => css::CRIMSON,
        "coral" => css::CORAL,
        "salmon" => css::SALMON,
        "tomato" => css::TOMATO,
        "khaki" => css::KHAKI,
        "beige" => css::BEIGE,
        "ivory" => css::IVORY,
        "lavender" => css::LAVENDER,
        "turquoise" => css::TURQUOISE,
        "tan" => css::TAN,
        "chocolate" => css::CHOCOLATE,
        "orchid" => css::ORCHID,
        "plum" => css::PLUM,
        "skyblue" => css::SKY_BLUE,
        "steelblue" => css::STEEL_BLUE,
        "royalblue" => css::ROYAL_BLUE,
        "slategray" | "slategrey" => css::SLATE_GRAY,
        "darkgray" | "darkgrey" => css::DARK_GRAY,
        "lightgray" | "lightgrey" => css::LIGHT_GRAY,
        "dimgray" | "dimgrey" => css::DIM_GRAY,
        "whitesmoke" => css::WHITE_SMOKE,
        "darkred" => css::DARK_RED,
        "darkgreen" => css::DARK_GREEN,
        "darkblue" => css::DARK_BLUE,
        "lightblue" => css::LIGHT_BLUE,
        "lightgreen" => css::LIGHT_GREEN,
        "forestgreen" => css::FOREST_GREEN,
        "seagreen" => css::SEA_GREEN,
        "firebrick" => css::FIRE_BRICK,
        "goldenrod" => css::GOLDENROD,
        "hotpink" => css::HOT_PINK,
        "deeppink" => css::DEEP_PINK,
        "midnightblue" => css::MIDNIGHT_BLUE,
        "rebeccapurple" => css::REBECCA_PURPLE,
        _ => return None,
    };
    Some(c.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truthiness() {
        assert!(!Value::Null.truthy());
        assert!(!Value::from(0).truthy());
        assert!(Value::from(1).truthy());
        assert!(!Value::from("").truthy());
        assert!(Value::from("a").truthy());
        assert!(!Value::list(Vec::<Value>::new()).truthy());
    }

    #[test]
    fn colors_and_vals() {
        assert_eq!(Value::from("red").as_color(), Some(css::RED.into()));
        assert_eq!(Value::px(5).as_val(), Some(Val::Px(5.0)));
        assert_eq!(Value::from("auto").as_val(), Some(Val::Auto));
        assert_eq!(Value::percent(50).as_val(), Some(Val::Percent(50.0)));
    }

    #[test]
    fn dict_access() {
        let d = Value::dict([("a", 1), ("b", 2)]);
        assert_eq!(d.get("b"), Some(&Value::from(2)));
        assert_eq!(d.get("c"), None);
    }
}
