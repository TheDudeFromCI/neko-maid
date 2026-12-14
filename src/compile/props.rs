//! Interned property ids. Built-in properties have fixed ids so the renderer
//! can match on them without string comparisons.

/// An interned property (or widget input) name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PropId(pub u16);

/// Defines the list of built-in properties.
macro_rules! known_props {
    ($( $id:ident = $name:literal ),* $(,)?) => {
        /// The names of all built-in properties, indexed by [`PropId`].
        pub(crate) const KNOWN_PROPS: &[&str] = &[$($name),*];

        #[allow(non_camel_case_types, clippy::upper_case_acronyms)]
        #[repr(u16)]
        enum KnownIndex { $($id),* }

        $(
            #[doc = concat!("The `", $name, "` property.")]
            pub(crate) const $id: PropId = PropId(KnownIndex::$id as u16);
        )*
    };
}

known_props! {
    // layout
    DISPLAY = "display",
    BOX_SIZING = "box-sizing",
    POSITION_TYPE = "position-type",
    OVERFLOW = "overflow",
    OVERFLOW_X = "overflow-x",
    OVERFLOW_Y = "overflow-y",
    SCROLLBAR_WIDTH = "scrollbar-width",
    OVERFLOW_CLIP_MARGIN_BOX = "overflow-clip-margin-box",
    OVERFLOW_CLIP_MARGIN = "overflow-clip-margin",
    LEFT = "left",
    TOP = "top",
    RIGHT = "right",
    BOTTOM = "bottom",
    WIDTH = "width",
    HEIGHT = "height",
    MIN_WIDTH = "min-width",
    MIN_HEIGHT = "min-height",
    MAX_WIDTH = "max-width",
    MAX_HEIGHT = "max-height",
    ASPECT_RATIO = "aspect-ratio",
    ALIGN_ITEMS = "align-items",
    JUSTIFY_ITEMS = "justify-items",
    ALIGN_SELF = "align-self",
    JUSTIFY_SELF = "justify-self",
    ALIGN_CONTENT = "align-content",
    JUSTIFY_CONTENT = "justify-content",
    MARGIN = "margin",
    MARGIN_TOP = "margin-top",
    MARGIN_LEFT = "margin-left",
    MARGIN_RIGHT = "margin-right",
    MARGIN_BOTTOM = "margin-bottom",
    PADDING = "padding",
    PADDING_TOP = "padding-top",
    PADDING_LEFT = "padding-left",
    PADDING_RIGHT = "padding-right",
    PADDING_BOTTOM = "padding-bottom",
    BORDER_THICKNESS = "border-thickness",
    BORDER_THICKNESS_TOP = "border-thickness-top",
    BORDER_THICKNESS_LEFT = "border-thickness-left",
    BORDER_THICKNESS_RIGHT = "border-thickness-right",
    BORDER_THICKNESS_BOTTOM = "border-thickness-bottom",
    FLEX_DIRECTION = "flex-direction",
    FLEX_WRAP = "flex-wrap",
    FLEX_GROW = "flex-grow",
    FLEX_SHRINK = "flex-shrink",
    FLEX_BASIS = "flex-basis",
    GAP = "gap",
    ROW_GAP = "row-gap",
    COLUMN_GAP = "column-gap",
    GRID_AUTO_FLOW = "grid-auto-flow",
    // colors and borders
    BORDER_COLOR = "border-color",
    BORDER_COLOR_TOP = "border-color-top",
    BORDER_COLOR_LEFT = "border-color-left",
    BORDER_COLOR_RIGHT = "border-color-right",
    BORDER_COLOR_BOTTOM = "border-color-bottom",
    BORDER_RADIUS = "border-radius",
    BORDER_RADIUS_TOP_LEFT = "border-radius-top-left",
    BORDER_RADIUS_TOP_RIGHT = "border-radius-top-right",
    BORDER_RADIUS_BOTTOM_LEFT = "border-radius-bottom-left",
    BORDER_RADIUS_BOTTOM_RIGHT = "border-radius-bottom-right",
    BACKGROUND_COLOR = "background-color",
    OPACITY = "opacity",
    // transform and visibility
    ROTATION = "rotation",
    SCALE = "scale",
    SCALE_X = "scale-x",
    SCALE_Y = "scale-y",
    TRANSLATE_X = "translate-x",
    TRANSLATE_Y = "translate-y",
    Z_INDEX = "z-index",
    GLOBAL_Z_INDEX = "global-z-index",
    VISIBILITY = "visibility",
    POINTER_EVENTS = "pointer-events",
    // images
    SRC = "src",
    TINT = "tint",
    FLIP_X = "flip-x",
    FLIP_Y = "flip-y",
    MODE = "mode",
    SLICE_SIZE = "slice-size",
    SLICE_SIZE_TOP = "slice-size-top",
    SLICE_SIZE_LEFT = "slice-size-left",
    SLICE_SIZE_RIGHT = "slice-size-right",
    SLICE_SIZE_BOTTOM = "slice-size-bottom",
    CENTER_SCALE_MODE = "center-scale-mode",
    CENTER_SCALE_STRETCH = "center-scale-stretch",
    SIDES_SCALE_MODE = "sides-scale-mode",
    SIDES_SCALE_STRETCH = "sides-scale-stretch",
    MAX_CORNER_SCALE = "max-corner-scale",
    TILE_X = "tile-x",
    TILE_Y = "tile-y",
    STRETCH_VALUE = "stretch-value",
    // text
    TEXT = "text",
    FONT = "font",
    FONT_SIZE = "font-size",
    LINE_HEIGHT = "line-height",
    FONT_SMOOTHING = "font-smoothing",
    JUSTIFY = "justify",
    LINE_BREAK = "line-break",
    COLOR = "color",
    // interactive widgets
    DISABLED = "disabled",
    VALUE = "value",
    MIN = "min",
    MAX = "max",
    STEP = "step",
    PLACEHOLDER = "placeholder",
    PLACEHOLDER_COLOR = "placeholder-color",
    MAX_LENGTH = "max-length",
    MULTILINE = "multiline",
    THUMB_COLOR = "thumb-color",
    THUMB_SIZE = "thumb-size",
    THUMB_RADIUS = "thumb-radius",
    // scrolling
    DRAG_SCROLL = "drag-scroll",
    SCROLLBAR_COLOR = "scrollbar-color",
    SCROLLBAR_THUMB_COLOR = "scrollbar-thumb-color",
    SCROLL_FOLLOW = "scroll-follow",
    SCROLL_LOCK = "scroll-lock",
}

/// Native widget kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NativeKind {
    /// A container.
    Div,
    /// A text block.
    P,
    /// A text span, which must be the child of a `p`.
    Span,
    /// An image.
    Img,
    /// A clickable container.
    Button,
    /// A horizontal slider. Exposes `$value`.
    Slider,
    /// A text field, single line unless `multiline` is set. Exposes `$value`.
    TextInput,
    /// A toggle. Exposes `$value`.
    Checkbox,
}

impl NativeKind {
    /// All native widgets.
    pub(crate) const ALL: &[NativeKind] = &[
        NativeKind::Div,
        NativeKind::P,
        NativeKind::Span,
        NativeKind::Img,
        NativeKind::Button,
        NativeKind::Slider,
        NativeKind::TextInput,
        NativeKind::Checkbox,
    ];

    /// The name of the widget in NekoMaid files.
    pub fn name(self) -> &'static str {
        match self {
            NativeKind::Div => "div",
            NativeKind::P => "p",
            NativeKind::Span => "span",
            NativeKind::Img => "img",
            NativeKind::Button => "button",
            NativeKind::Slider => "slider",
            NativeKind::TextInput => "text-input",
            NativeKind::Checkbox => "checkbox",
        }
    }

    /// Whether the widget reacts to the mouse and receives the `hover` and
    /// `down` classes.
    pub fn is_interactive(self) -> bool {
        matches!(
            self,
            NativeKind::Button | NativeKind::Slider | NativeKind::TextInput | NativeKind::Checkbox
        )
    }

    /// Whether the widget exposes a `$value` variable.
    pub fn has_value(self) -> bool {
        matches!(
            self,
            NativeKind::Slider | NativeKind::TextInput | NativeKind::Checkbox
        )
    }

    /// The initial `$value` of the widget.
    pub(crate) fn default_value(self) -> crate::value::Value {
        use crate::value::Value;
        match self {
            NativeKind::Slider => Value::Number(0.0),
            NativeKind::TextInput => Value::from(""),
            NativeKind::Checkbox => Value::Bool(false),
            _ => Value::Null,
        }
    }
}

/// Interaction names usable with `emit ... on <interaction>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InteractionKind {
    /// The pointer was pressed on the element.
    Down,
    /// The pointer was released after pressing the element.
    Up,
    /// The pointer was pressed and released over the element.
    Click,
    /// The pointer entered the element.
    Hover,
    /// The pointer left the element.
    Leave,
    /// The `$value` of the element was changed by the user.
    Changed,
    /// Enter was pressed in a text input.
    Submit,
    /// The element gained focus.
    Focus,
    /// The element lost focus.
    Blur,
}

impl InteractionKind {
    /// Whether the interaction can happen on a native widget.
    pub(crate) fn works_on(self, native: NativeKind) -> bool {
        match self {
            Self::Down | Self::Up | Self::Click | Self::Hover | Self::Leave => true,
            Self::Changed => native.has_value(),
            Self::Submit | Self::Focus | Self::Blur => native == NativeKind::TextInput,
        }
    }

    /// Where the interaction can happen, for error messages.
    pub(crate) fn works_on_hint(self) -> &'static str {
        match self {
            Self::Changed => "it fires on slider, text-input and checkbox elements",
            _ => "it fires on text-input elements",
        }
    }

    /// Parses an interaction name.
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "down" | "press" => Self::Down,
            "up" | "release" => Self::Up,
            "click" => Self::Click,
            "hover" | "enter" => Self::Hover,
            "leave" => Self::Leave,
            "changed" | "change" => Self::Changed,
            "submit" => Self::Submit,
            "focus" => Self::Focus,
            "blur" => Self::Blur,
            _ => return None,
        })
    }
}

/// Native class names, which are added and removed automatically.
pub(crate) mod native_class {
    /// The pointer is over the element.
    pub const HOVER: &str = "hover";
    /// The pointer is pressed on the element.
    pub const DOWN: &str = "down";
    /// The element has keyboard focus.
    pub const FOCUSED: &str = "focused";
    /// The element is disabled.
    pub const DISABLED: &str = "disabled";
}

/// CSS property names and the NekoMaid properties they stand for.
pub(crate) const CSS_ALIASES: &[(&str, &str)] = &[
    ("position", "position-type"),
    ("text-align", "justify"),
    ("background", "background-color"),
    ("border-width", "border-thickness"),
    ("border-top-width", "border-thickness-top"),
    ("border-left-width", "border-thickness-left"),
    ("border-right-width", "border-thickness-right"),
    ("border-bottom-width", "border-thickness-bottom"),
    ("border-top-color", "border-color-top"),
    ("border-left-color", "border-color-left"),
    ("border-right-color", "border-color-right"),
    ("border-bottom-color", "border-color-bottom"),
    ("border-top-left-radius", "border-radius-top-left"),
    ("border-top-right-radius", "border-radius-top-right"),
    ("border-bottom-left-radius", "border-radius-bottom-left"),
    ("border-bottom-right-radius", "border-radius-bottom-right"),
];

/// Maps a CSS property name to its NekoMaid name. Other names are returned
/// unchanged.
pub(crate) fn canonical_name(name: &str) -> &str {
    CSS_ALIASES
        .iter()
        .find(|(css, _)| *css == name)
        .map_or(name, |(_, neko)| neko)
}

/// Returns whether a property is a metadata property (`meta-*`). They are
/// stored, animated and inherited like any other property, but never drawn.
/// No built-in property will ever start with `meta-`.
pub fn is_meta(name: &str) -> bool {
    name.starts_with("meta-")
}
