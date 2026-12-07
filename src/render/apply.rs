//! Spawns native widgets and applies resolved properties to Bevy components.

use bevy::ecs::query::QueryData;
use bevy::image::TRANSPARENT_IMAGE_HANDLE;
use bevy::prelude::*;
use bevy::text::{FontSmoothing, LineHeight};
use bevy::ui::RelativeCursorPosition;

use crate::compile::props::{self as p, NativeKind, PropId};
use crate::runtime::Runtime;
use crate::runtime::arena::Id;
use crate::tree::NekoElement;
use crate::value::Value;

/// Marks the thumb entity of a slider.
#[derive(Component, Debug)]
pub(crate) struct SliderThumb;

/// Marks the text entity of a text input.
#[derive(Component, Debug)]
pub(crate) struct InputText;

/// The interaction state of an interactive NekoMaid element.
#[derive(Component, Debug, Default)]
pub(crate) struct NekoInteractive {
    /// Whether a slider is being dragged.
    pub dragging: bool,
}

/// Spawns the entity for a native element. Returns the element entity and an
/// optional internal child.
pub(crate) fn spawn_native(
    commands: &mut Commands,
    native: NativeKind,
    marker: NekoElement,
) -> (Entity, Option<Entity>) {
    let mut e = commands.spawn((Node::default(), marker));
    match native {
        NativeKind::Div => {}
        NativeKind::P => {
            e.insert((
                Text::default(),
                TextFont::default(),
                TextColor::default(),
                TextLayout::default(),
            ));
        }
        NativeKind::Span => {
            e.insert((
                TextSpan::default(),
                TextFont::default(),
                TextColor::default(),
            ));
        }
        NativeKind::Img => {
            e.insert(ImageNode::default());
        }
        NativeKind::Button | NativeKind::Checkbox | NativeKind::TextInput => {
            e.insert(NekoInteractive::default());
        }
        NativeKind::Slider => {
            e.insert((
                NekoInteractive::default(),
                RelativeCursorPosition::default(),
            ));
        }
    }
    let id = e.id();

    let internal = match native {
        NativeKind::Slider => Some(
            commands
                .spawn((
                    SliderThumb,
                    Node {
                        position_type: PositionType::Absolute,
                        width: Val::Px(16.0),
                        height: Val::Px(16.0),
                        top: Val::Percent(50.0),
                        margin: UiRect {
                            top: Val::Px(-8.0),
                            left: Val::Px(-8.0),
                            ..default()
                        },
                        border_radius: BorderRadius::all(Val::Px(8.0)),
                        ..default()
                    },
                    BackgroundColor(Color::WHITE),
                    ChildOf(id),
                ))
                .id(),
        ),
        NativeKind::TextInput => Some(
            commands
                .spawn((
                    InputText,
                    Text::default(),
                    TextFont::default(),
                    TextColor::default(),
                    TextLayout::no_wrap(),
                    ChildOf(id),
                ))
                .id(),
        ),
        _ => None,
    };
    (id, internal)
}

/// The components of a NekoMaid element.
#[derive(QueryData)]
#[query_data(mutable)]
pub(crate) struct ElemComponents {
    /// The layout node.
    node: &'static mut Node,
    /// Background color.
    background: &'static mut BackgroundColor,
    /// Border color.
    border_color: &'static mut BorderColor,
    /// Transform.
    transform: &'static mut UiTransform,
    /// Z-index.
    z_index: &'static mut ZIndex,
    /// Visibility.
    visibility: &'static mut Visibility,
    /// Image.
    image: Option<&'static mut ImageNode>,
    /// Text.
    text: Option<&'static mut Text>,
    /// Text span.
    span: Option<&'static mut TextSpan>,
    /// Font.
    font: Option<&'static mut TextFont>,
    /// Line height.
    line_height: Option<&'static mut LineHeight>,
    /// Text color.
    text_color: Option<&'static mut TextColor>,
    /// Text layout.
    text_layout: Option<&'static mut TextLayout>,
}

/// Property groups, so that shorthand and longhand properties are applied
/// together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Group {
    Single(PropId),
    Overflow,
    Margin,
    Border,
    Gap,
    BorderColor,
    BorderRadius,
    Colors,
    Transform,
    ImageMode,
    Value,
    Thumb,
    TextWrap,
}

/// Returns the group of a property.
fn group(prop: PropId) -> Group {
    match prop {
        // The room for scrollbars is added to the padding, so these are
        // applied together.
        p::OVERFLOW | p::OVERFLOW_X | p::OVERFLOW_Y | p::SCROLLBAR_WIDTH => Group::Overflow,
        p::MARGIN | p::MARGIN_TOP | p::MARGIN_LEFT | p::MARGIN_RIGHT | p::MARGIN_BOTTOM => {
            Group::Margin
        }
        p::PADDING | p::PADDING_TOP | p::PADDING_LEFT | p::PADDING_RIGHT | p::PADDING_BOTTOM => {
            Group::Overflow
        }
        p::BORDER_THICKNESS
        | p::BORDER_THICKNESS_TOP
        | p::BORDER_THICKNESS_LEFT
        | p::BORDER_THICKNESS_RIGHT
        | p::BORDER_THICKNESS_BOTTOM => Group::Border,
        p::GAP | p::ROW_GAP | p::COLUMN_GAP => Group::Gap,
        p::BORDER_COLOR
        | p::BORDER_COLOR_TOP
        | p::BORDER_COLOR_LEFT
        | p::BORDER_COLOR_RIGHT
        | p::BORDER_COLOR_BOTTOM => Group::BorderColor,
        p::BORDER_RADIUS
        | p::BORDER_RADIUS_TOP_LEFT
        | p::BORDER_RADIUS_TOP_RIGHT
        | p::BORDER_RADIUS_BOTTOM_LEFT
        | p::BORDER_RADIUS_BOTTOM_RIGHT => Group::BorderRadius,
        p::BACKGROUND_COLOR | p::COLOR | p::TINT | p::OPACITY | p::PLACEHOLDER_COLOR => {
            Group::Colors
        }
        p::ROTATION | p::SCALE | p::SCALE_X | p::SCALE_Y | p::TRANSLATE_X | p::TRANSLATE_Y => {
            Group::Transform
        }
        p::MODE
        | p::SLICE_SIZE
        | p::SLICE_SIZE_TOP
        | p::SLICE_SIZE_LEFT
        | p::SLICE_SIZE_RIGHT
        | p::SLICE_SIZE_BOTTOM
        | p::CENTER_SCALE_MODE
        | p::CENTER_SCALE_STRETCH
        | p::SIDES_SCALE_MODE
        | p::SIDES_SCALE_STRETCH
        | p::MAX_CORNER_SCALE
        | p::TILE_X
        | p::TILE_Y
        | p::STRETCH_VALUE => Group::ImageMode,
        p::VALUE | p::MIN | p::MAX | p::PLACEHOLDER => Group::Value,
        p::THUMB_COLOR | p::THUMB_SIZE | p::THUMB_RADIUS => Group::Thumb,
        p::LINE_BREAK | p::MULTILINE => Group::TextWrap,
        other => Group::Single(other),
    }
}

/// Reads properties of an element.
struct Props<'a> {
    /// The runtime.
    rt: &'a Runtime,
    /// The element.
    elem: Id,
}

impl<'a> Props<'a> {
    /// Gets a property.
    fn get(&self, prop: PropId) -> Option<&'a Value> {
        self.rt.resolve(self.elem, prop)
    }

    /// Gets a string property.
    fn str(&self, prop: PropId) -> Option<&'a str> {
        self.get(prop).and_then(Value::as_str)
    }

    /// Gets a length property.
    fn val(&self, prop: PropId) -> Option<Val> {
        let v = self.get(prop)?;
        let out = v.as_val();
        if out.is_none() {
            warn_once!("NekoMaid: cannot use {v} as a length");
        }
        out
    }

    /// Gets a number property.
    fn f32(&self, prop: PropId) -> Option<f32> {
        self.get(prop).and_then(Value::as_f32)
    }

    /// Gets a boolean property.
    fn bool(&self, prop: PropId) -> Option<bool> {
        self.get(prop).map(Value::truthy)
    }

    /// Gets a color property.
    fn color(&self, prop: PropId) -> Option<Color> {
        let v = self.get(prop)?;
        let out = v.as_color();
        if out.is_none() {
            warn_once!("NekoMaid: cannot use {v} as a color");
        }
        out
    }

    /// Reads a side group, like `margin` and `margin-top`.
    fn sides(
        &self,
        all: PropId,
        top: PropId,
        left: PropId,
        right: PropId,
        bottom: PropId,
        def: Val,
    ) -> UiRect {
        let a = self.val(all).unwrap_or(def);
        UiRect {
            top: self.val(top).unwrap_or(a),
            left: self.val(left).unwrap_or(a),
            right: self.val(right).unwrap_or(a),
            bottom: self.val(bottom).unwrap_or(a),
        }
    }
}

/// Parses an enum-like string property, warning on unknown values.
fn parse_enum<T: Default + Copy>(v: Option<&str>, prop: &str, options: &[(&str, T)]) -> T {
    let Some(s) = v else {
        return T::default();
    };
    match options.iter().find(|(name, _)| *name == s) {
        Some((_, t)) => *t,
        None => {
            let names = options
                .iter()
                .map(|(n, _)| *n)
                .collect::<Vec<_>>()
                .join(", ");
            warn_once!("NekoMaid: unknown {prop} `{s}`; expected one of {names}");
            T::default()
        }
    }
}

/// Multiplies the alpha of a color.
fn fade(c: Color, opacity: f32) -> Color {
    if opacity >= 1.0 {
        c
    } else {
        c.with_alpha(c.alpha() * opacity)
    }
}

/// The components of the text entity of a text input.
pub(crate) type InputTextParts<'a> = (
    &'a mut Text,
    &'a mut TextFont,
    &'a mut LineHeight,
    &'a mut TextColor,
    &'a mut TextLayout,
    &'a mut Node,
);

/// Applies the dirty properties of an element to its components.
#[allow(clippy::too_many_arguments)]
pub(crate) fn apply(
    rt: &Runtime,
    elem: Id,
    dirty: &[PropId],
    c: &mut ElemComponentsItem,
    asset_server: &AssetServer,
    input_text: Option<InputTextParts>,
    thumb: Option<(&mut Node, &mut BackgroundColor)>,
) {
    let props = Props { rt, elem };
    let native = rt.elems[elem].native;
    let mut done: smallvec::SmallVec<[Group; 8]> = smallvec::SmallVec::new();
    let (mut input_text, mut thumb) = (input_text, thumb);
    // Changes are made to a copy of the node, which is written back only if
    // it differs, so that Bevy redoes the layout only when it has to, and not
    // when, say, only a color changed.
    let mut new_node = c.node.clone();
    let node = &mut new_node;

    for &prop in dirty {
        let g = group(prop);
        if done.contains(&g) {
            continue;
        }
        done.push(g);

        match g {
            Group::Overflow => apply_overflow(&props, native, node),
            Group::Margin => {
                node.margin = props.sides(
                    p::MARGIN,
                    p::MARGIN_TOP,
                    p::MARGIN_LEFT,
                    p::MARGIN_RIGHT,
                    p::MARGIN_BOTTOM,
                    Val::Px(0.0),
                );
            }
            Group::Border => {
                node.border = props.sides(
                    p::BORDER_THICKNESS,
                    p::BORDER_THICKNESS_TOP,
                    p::BORDER_THICKNESS_LEFT,
                    p::BORDER_THICKNESS_RIGHT,
                    p::BORDER_THICKNESS_BOTTOM,
                    Val::Px(0.0),
                );
            }
            Group::Gap => {
                let gap = props.val(p::GAP).unwrap_or(Val::Px(0.0));
                node.row_gap = props.val(p::ROW_GAP).unwrap_or(gap);
                node.column_gap = props.val(p::COLUMN_GAP).unwrap_or(gap);
            }
            Group::BorderColor => {
                let opacity = props.f32(p::OPACITY).unwrap_or(1.0);
                let all = props.color(p::BORDER_COLOR).unwrap_or(Color::NONE);
                let get = |q| fade(props.color(q).unwrap_or(all), opacity);
                *c.border_color = BorderColor {
                    top: get(p::BORDER_COLOR_TOP),
                    left: get(p::BORDER_COLOR_LEFT),
                    right: get(p::BORDER_COLOR_RIGHT),
                    bottom: get(p::BORDER_COLOR_BOTTOM),
                };
            }
            Group::BorderRadius => {
                let all = props.val(p::BORDER_RADIUS).unwrap_or(Val::Px(0.0));
                let get = |q| props.val(q).unwrap_or(all).into();
                node.border_radius = BorderRadius {
                    top_left: get(p::BORDER_RADIUS_TOP_LEFT),
                    top_right: get(p::BORDER_RADIUS_TOP_RIGHT),
                    bottom_left: get(p::BORDER_RADIUS_BOTTOM_LEFT),
                    bottom_right: get(p::BORDER_RADIUS_BOTTOM_RIGHT),
                };
            }
            Group::Colors => {
                let opacity = props.f32(p::OPACITY).unwrap_or(1.0).clamp(0.0, 1.0);
                c.background.0 = fade(
                    props.color(p::BACKGROUND_COLOR).unwrap_or(Color::NONE),
                    opacity,
                );
                let text_color = fade(props.color(p::COLOR).unwrap_or(Color::WHITE), opacity);
                if let Some(tc) = &mut c.text_color {
                    tc.0 = text_color;
                }
                if let Some(img) = &mut c.image {
                    img.color = fade(props.color(p::TINT).unwrap_or(Color::WHITE), opacity);
                }
                if let Some((_, _, _, tc, _, _)) = &mut input_text {
                    tc.0 = text_color;
                }
                // The opacity also applies to the border.
                if prop == p::OPACITY && !done.contains(&Group::BorderColor) {
                    let all = props.color(p::BORDER_COLOR).unwrap_or(Color::NONE);
                    let get = |q| fade(props.color(q).unwrap_or(all), opacity);
                    *c.border_color = BorderColor {
                        top: get(p::BORDER_COLOR_TOP),
                        left: get(p::BORDER_COLOR_LEFT),
                        right: get(p::BORDER_COLOR_RIGHT),
                        bottom: get(p::BORDER_COLOR_BOTTOM),
                    };
                }
                if native == NativeKind::TextInput {
                    apply_input_text(
                        &props,
                        rt,
                        elem,
                        input_text
                            .as_mut()
                            .map(|(t, _, _, c, _, _)| (&mut **t, &mut **c)),
                    );
                }
            }
            Group::Transform => {
                let scale = props.f32(p::SCALE).unwrap_or(1.0);
                *c.transform = UiTransform {
                    translation: Val2 {
                        x: props.val(p::TRANSLATE_X).unwrap_or(Val::Px(0.0)),
                        y: props.val(p::TRANSLATE_Y).unwrap_or(Val::Px(0.0)),
                    },
                    scale: Vec2::new(
                        props.f32(p::SCALE_X).unwrap_or(scale),
                        props.f32(p::SCALE_Y).unwrap_or(scale),
                    ),
                    rotation: Rot2::degrees(props.f32(p::ROTATION).unwrap_or(0.0)),
                };
            }
            Group::ImageMode => {
                if let Some(img) = &mut c.image {
                    img.image_mode = image_mode(&props);
                }
            }
            Group::Value => match native {
                NativeKind::Slider => {
                    if let Some((node, _)) = &mut thumb {
                        let (t, size) = slider_pos(&props, rt, elem);
                        node.left = Val::Percent(t * 100.0);
                        node.margin.left = Val::Px(-size / 2.0);
                    }
                }
                NativeKind::TextInput => {
                    apply_input_text(
                        &props,
                        rt,
                        elem,
                        input_text
                            .as_mut()
                            .map(|(t, _, _, c, _, _)| (&mut **t, &mut **c)),
                    );
                }
                _ => {}
            },
            Group::Thumb => {
                if let Some((node, bg)) = &mut thumb {
                    let (t, size) = slider_pos(&props, rt, elem);
                    node.width = Val::Px(size);
                    node.height = Val::Px(size);
                    node.top = Val::Percent(50.0);
                    node.margin.top = Val::Px(-size / 2.0);
                    node.left = Val::Percent(t * 100.0);
                    node.margin.left = Val::Px(-size / 2.0);
                    bg.0 = props.color(p::THUMB_COLOR).unwrap_or(Color::WHITE);
                    node.border_radius = BorderRadius::all(
                        props.val(p::THUMB_RADIUS).unwrap_or(Val::Px(size / 2.0)),
                    );
                }
            }
            Group::TextWrap => {
                // Unset means word wrapping, which is `LineBreak`'s default.
                let line_break = || {
                    parse_enum(
                        props.str(p::LINE_BREAK),
                        "line-break",
                        &[
                            ("word", LineBreak::WordBoundary),
                            ("char", LineBreak::AnyCharacter),
                            ("word-or-char", LineBreak::WordOrCharacter),
                            ("nowrap", LineBreak::NoWrap),
                        ],
                    )
                };
                if let Some(l) = &mut c.text_layout {
                    l.linebreak = line_break();
                }
                if let Some((_, _, _, _, layout, text_node)) = &mut input_text {
                    if props.bool(p::MULTILINE).unwrap_or(false) {
                        layout.linebreak = line_break();
                        text_node.max_width = Val::Percent(100.0);
                        // As tall as its lines, so that the input can scroll
                        // through them, instead of the input's height.
                        text_node.align_self = AlignSelf::FlexStart;
                    } else {
                        layout.linebreak = LineBreak::NoWrap;
                        text_node.max_width = Val::Auto;
                        text_node.align_self = AlignSelf::Auto;
                    }
                }
                if native == NativeKind::TextInput {
                    apply_overflow(&props, native, node);
                }
            }
            Group::Single(prop) => {
                apply_single(
                    &props,
                    prop,
                    node,
                    c,
                    asset_server,
                    input_text
                        .as_mut()
                        .map(|(_, f, lh, _, _, _)| (&mut **f, &mut **lh)),
                    native,
                );
            }
        }
    }
    c.node.set_if_neq(new_node);
}

/// Applies `overflow`, the padding, and the room for scrollbars, which is
/// added to the padding.
fn apply_overflow(props: &Props, native: NativeKind, node: &mut Node) {
    let options = [
        ("visible", OverflowAxis::Visible),
        ("clip", OverflowAxis::Clip),
        ("hidden", OverflowAxis::Hidden),
        ("scroll", OverflowAxis::Scroll),
    ];
    let all = parse_enum(props.str(p::OVERFLOW), "overflow", &options);
    let unset = [p::OVERFLOW, p::OVERFLOW_X, p::OVERFLOW_Y]
        .iter()
        .all(|q| props.get(*q).is_none());
    node.overflow.x = match props.str(p::OVERFLOW_X) {
        Some(s) => parse_enum(Some(s), "overflow", &options),
        None => all,
    };
    node.overflow.y = match props.str(p::OVERFLOW_Y) {
        Some(s) => parse_enum(Some(s), "overflow", &options),
        None => all,
    };
    // A text area scrolls up and down unless told otherwise, so that its
    // text stays inside of it.
    if unset && native == NativeKind::TextInput && props.bool(p::MULTILINE).unwrap_or(false) {
        node.overflow = Overflow {
            x: OverflowAxis::Clip,
            y: OverflowAxis::Scroll,
        };
    }
    // Scrollbars are drawn in extra padding along the edges that
    // scroll. Bevy's own `scrollbar_width` gutter is not used, as
    // Bevy clips children out of it, scrollbars included.
    let mut padding = props.sides(
        p::PADDING,
        p::PADDING_TOP,
        p::PADDING_LEFT,
        p::PADDING_RIGHT,
        p::PADDING_BOTTOM,
        Val::Px(0.0),
    );
    let bar = scrollbar_width(props);
    let grow = |v: &mut Val| {
        if let Val::Px(px) = v {
            *px += bar;
        }
    };
    if node.overflow.y == OverflowAxis::Scroll {
        grow(&mut padding.right);
    }
    if node.overflow.x == OverflowAxis::Scroll {
        grow(&mut padding.bottom);
    }
    node.padding = padding;
    node.scrollbar_width = 0.0;
}

/// The width of an element's scrollbars, in logical pixels.
fn scrollbar_width(props: &Props) -> f32 {
    props.rt.scrollbar_width(props.elem)
}

/// Returns the thumb position (0..1) and size of a slider.
fn slider_pos(props: &Props, rt: &Runtime, elem: Id) -> (f32, f32) {
    let min = props.f32(p::MIN).unwrap_or(0.0);
    let max = props.f32(p::MAX).unwrap_or(1.0);
    let v = rt.intrinsic(elem).and_then(Value::as_f32).unwrap_or(min);
    let t = if max > min {
        ((v - min) / (max - min)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (t, props.f32(p::THUMB_SIZE).unwrap_or(16.0))
}

/// Updates the displayed text of a text input.
fn apply_input_text(
    props: &Props,
    rt: &Runtime,
    elem: Id,
    target: Option<(&mut Text, &mut TextColor)>,
) {
    let Some((text, color)) = target else {
        return;
    };
    let value = rt
        .intrinsic(elem)
        .map(Value::to_display_string)
        .unwrap_or_default();
    let focused = rt.elems[elem]
        .native_classes
        .contains(&rt.program.native_class(p::native_class::FOCUSED));
    let opacity = props.f32(p::OPACITY).unwrap_or(1.0).clamp(0.0, 1.0);
    if value.is_empty() && !focused {
        text.0 = props.str(p::PLACEHOLDER).unwrap_or_default().to_string();
        color.0 = fade(
            props
                .color(p::PLACEHOLDER_COLOR)
                .unwrap_or(Color::srgba(1.0, 1.0, 1.0, 0.5)),
            opacity,
        );
    } else {
        text.0 = if focused { format!("{value}|") } else { value };
        color.0 = fade(props.color(p::COLOR).unwrap_or(Color::WHITE), opacity);
    }
}

/// Computes the image mode of an `img`.
fn image_mode(props: &Props) -> NodeImageMode {
    let scale_mode = |mode: PropId, stretch: PropId| match props.str(mode) {
        Some("tile") => SliceScaleMode::Tile {
            stretch_value: props.f32(stretch).unwrap_or(1.0),
        },
        _ => SliceScaleMode::Stretch,
    };
    match props.str(p::MODE) {
        None | Some("auto") => NodeImageMode::Auto,
        Some("stretch") => NodeImageMode::Stretch,
        Some("sliced") => {
            let all = props.f32(p::SLICE_SIZE).unwrap_or(0.0);
            NodeImageMode::Sliced(TextureSlicer {
                border: BorderRect {
                    min_inset: Vec2::new(
                        props.f32(p::SLICE_SIZE_LEFT).unwrap_or(all),
                        props.f32(p::SLICE_SIZE_TOP).unwrap_or(all),
                    ),
                    max_inset: Vec2::new(
                        props.f32(p::SLICE_SIZE_RIGHT).unwrap_or(all),
                        props.f32(p::SLICE_SIZE_BOTTOM).unwrap_or(all),
                    ),
                },
                center_scale_mode: scale_mode(p::CENTER_SCALE_MODE, p::CENTER_SCALE_STRETCH),
                sides_scale_mode: scale_mode(p::SIDES_SCALE_MODE, p::SIDES_SCALE_STRETCH),
                max_corner_scale: props.f32(p::MAX_CORNER_SCALE).unwrap_or(1.0),
            })
        }
        Some("tiled") => NodeImageMode::Tiled {
            tile_x: props.bool(p::TILE_X).unwrap_or(true),
            tile_y: props.bool(p::TILE_Y).unwrap_or(true),
            stretch_value: props.f32(p::STRETCH_VALUE).unwrap_or(1.0),
        },
        Some(other) => {
            warn_once!(
                "NekoMaid: unknown image mode `{other}`; expected auto, stretch, sliced or tiled"
            );
            NodeImageMode::Auto
        }
    }
}

/// Applies a property that maps to a single component field.
fn apply_single(
    props: &Props,
    prop: PropId,
    node: &mut Node,
    c: &mut ElemComponentsItem,
    asset_server: &AssetServer,
    input_font: Option<(&mut TextFont, &mut LineHeight)>,
    native: NativeKind,
) {
    let val = |q| props.val(q).unwrap_or(Val::Auto);
    match prop {
        p::DISPLAY => {
            node.display = parse_enum(
                props.str(prop),
                "display",
                &[
                    ("flex", Display::Flex),
                    ("grid", Display::Grid),
                    ("block", Display::Block),
                    ("none", Display::None),
                ],
            )
        }
        p::BOX_SIZING => {
            node.box_sizing = parse_enum(
                props.str(prop),
                "box-sizing",
                &[
                    ("border-box", BoxSizing::BorderBox),
                    ("content-box", BoxSizing::ContentBox),
                ],
            )
        }
        p::POSITION_TYPE => {
            node.position_type = parse_enum(
                props.str(prop),
                "position-type",
                &[
                    ("relative", PositionType::Relative),
                    ("absolute", PositionType::Absolute),
                ],
            )
        }
        p::OVERFLOW_CLIP_MARGIN_BOX => {
            node.overflow_clip_margin.visual_box = parse_enum(
                props.str(prop),
                "overflow-clip-margin-box",
                &[
                    ("content-box", VisualBox::ContentBox),
                    ("padding-box", VisualBox::PaddingBox),
                    ("border-box", VisualBox::BorderBox),
                ],
            )
        }
        p::OVERFLOW_CLIP_MARGIN => {
            node.overflow_clip_margin.margin = props.f32(prop).unwrap_or(0.0)
        }
        p::LEFT => node.left = val(prop),
        p::TOP => node.top = val(prop),
        p::RIGHT => node.right = val(prop),
        p::BOTTOM => node.bottom = val(prop),
        p::WIDTH => node.width = val(prop),
        p::HEIGHT => node.height = val(prop),
        p::MIN_WIDTH => node.min_width = val(prop),
        p::MIN_HEIGHT => node.min_height = val(prop),
        p::MAX_WIDTH => node.max_width = val(prop),
        p::MAX_HEIGHT => node.max_height = val(prop),
        p::ASPECT_RATIO => node.aspect_ratio = props.f32(prop),
        p::ALIGN_ITEMS => {
            node.align_items = parse_enum(
                props.str(prop),
                "align-items",
                &[
                    ("default", AlignItems::Default),
                    ("start", AlignItems::Start),
                    ("end", AlignItems::End),
                    ("flex-start", AlignItems::FlexStart),
                    ("flex-end", AlignItems::FlexEnd),
                    ("center", AlignItems::Center),
                    ("baseline", AlignItems::Baseline),
                    ("stretch", AlignItems::Stretch),
                ],
            )
        }
        p::JUSTIFY_ITEMS => {
            node.justify_items = parse_enum(
                props.str(prop),
                "justify-items",
                &[
                    ("default", JustifyItems::Default),
                    ("start", JustifyItems::Start),
                    ("end", JustifyItems::End),
                    ("center", JustifyItems::Center),
                    ("baseline", JustifyItems::Baseline),
                    ("stretch", JustifyItems::Stretch),
                ],
            )
        }
        p::ALIGN_SELF => {
            node.align_self = parse_enum(
                props.str(prop),
                "align-self",
                &[
                    ("auto", AlignSelf::Auto),
                    ("start", AlignSelf::Start),
                    ("end", AlignSelf::End),
                    ("flex-start", AlignSelf::FlexStart),
                    ("flex-end", AlignSelf::FlexEnd),
                    ("center", AlignSelf::Center),
                    ("baseline", AlignSelf::Baseline),
                    ("stretch", AlignSelf::Stretch),
                ],
            )
        }
        p::JUSTIFY_SELF => {
            node.justify_self = parse_enum(
                props.str(prop),
                "justify-self",
                &[
                    ("auto", JustifySelf::Auto),
                    ("start", JustifySelf::Start),
                    ("end", JustifySelf::End),
                    ("center", JustifySelf::Center),
                    ("baseline", JustifySelf::Baseline),
                    ("stretch", JustifySelf::Stretch),
                ],
            )
        }
        p::ALIGN_CONTENT => {
            node.align_content = parse_enum(
                props.str(prop),
                "align-content",
                &[
                    ("default", AlignContent::Default),
                    ("start", AlignContent::Start),
                    ("end", AlignContent::End),
                    ("flex-start", AlignContent::FlexStart),
                    ("flex-end", AlignContent::FlexEnd),
                    ("center", AlignContent::Center),
                    ("stretch", AlignContent::Stretch),
                    ("space-between", AlignContent::SpaceBetween),
                    ("space-around", AlignContent::SpaceAround),
                    ("space-evenly", AlignContent::SpaceEvenly),
                ],
            )
        }
        p::JUSTIFY_CONTENT => {
            node.justify_content = parse_enum(
                props.str(prop),
                "justify-content",
                &[
                    ("default", JustifyContent::Default),
                    ("start", JustifyContent::Start),
                    ("end", JustifyContent::End),
                    ("flex-start", JustifyContent::FlexStart),
                    ("flex-end", JustifyContent::FlexEnd),
                    ("center", JustifyContent::Center),
                    ("stretch", JustifyContent::Stretch),
                    ("space-between", JustifyContent::SpaceBetween),
                    ("space-around", JustifyContent::SpaceAround),
                    ("space-evenly", JustifyContent::SpaceEvenly),
                ],
            )
        }
        p::FLEX_DIRECTION => {
            node.flex_direction = parse_enum(
                props.str(prop),
                "flex-direction",
                &[
                    ("row", FlexDirection::Row),
                    ("column", FlexDirection::Column),
                    ("row-reverse", FlexDirection::RowReverse),
                    ("column-reverse", FlexDirection::ColumnReverse),
                ],
            )
        }
        p::FLEX_WRAP => {
            node.flex_wrap = parse_enum(
                props.str(prop),
                "flex-wrap",
                &[
                    ("nowrap", FlexWrap::NoWrap),
                    ("wrap", FlexWrap::Wrap),
                    ("wrap-reverse", FlexWrap::WrapReverse),
                ],
            )
        }
        p::FLEX_GROW => node.flex_grow = props.f32(prop).unwrap_or(0.0),
        p::FLEX_SHRINK => node.flex_shrink = props.f32(prop).unwrap_or(1.0),
        p::FLEX_BASIS => node.flex_basis = val(prop),
        p::GRID_AUTO_FLOW => {
            node.grid_auto_flow = parse_enum(
                props.str(prop),
                "grid-auto-flow",
                &[
                    ("row", GridAutoFlow::Row),
                    ("column", GridAutoFlow::Column),
                    ("row-dense", GridAutoFlow::RowDense),
                    ("column-dense", GridAutoFlow::ColumnDense),
                ],
            )
        }
        p::Z_INDEX => *c.z_index = ZIndex(props.f32(prop).unwrap_or(0.0) as i32),
        p::VISIBILITY => {
            *c.visibility = parse_enum(
                props.str(prop),
                "visibility",
                &[
                    ("inherited", Visibility::Inherited),
                    ("visible", Visibility::Visible),
                    ("hidden", Visibility::Hidden),
                ],
            )
        }
        p::SRC => {
            if let Some(img) = &mut c.image {
                img.image = match props.get(prop) {
                    Some(Value::Image(handle)) => handle.clone(),
                    Some(Value::String(src)) if !src.is_empty() => {
                        asset_server.load(src.to_string())
                    }
                    _ => TRANSPARENT_IMAGE_HANDLE,
                };
            }
        }
        p::FLIP_X => {
            if let Some(img) = &mut c.image {
                img.flip_x = props.bool(prop).unwrap_or(false);
            }
        }
        p::FLIP_Y => {
            if let Some(img) = &mut c.image {
                img.flip_y = props.bool(prop).unwrap_or(false);
            }
        }
        p::TEXT => {
            let s = props
                .get(prop)
                .map(Value::to_display_string)
                .unwrap_or_default();
            if let Some(t) = &mut c.text {
                t.0 = s;
            } else if let Some(t) = &mut c.span {
                t.0 = s;
            }
        }
        p::FONT | p::FONT_SIZE | p::LINE_HEIGHT | p::FONT_SMOOTHING => {
            let font = match (&mut c.font, &mut c.line_height, native) {
                (Some(f), Some(lh), _) => Some((&mut **f, &mut **lh)),
                (None, _, NativeKind::TextInput) => input_font,
                _ => None,
            };
            let Some((font, line_height)) = font else {
                return;
            };
            match prop {
                p::FONT => {
                    font.font = match props.str(prop) {
                        None | Some("auto") | Some("") => Handle::default(),
                        Some(path) => asset_server.load::<Font>(path.to_string()),
                    }
                    .into()
                }
                p::FONT_SIZE => font.font_size = FontSize::Px(props.f32(prop).unwrap_or(20.0)),
                p::LINE_HEIGHT => {
                    *line_height = match props.get(prop) {
                        Some(Value::Percent(n)) => LineHeight::RelativeToFont(*n as f32 / 100.0),
                        Some(v) => v.as_f32().map(LineHeight::Px).unwrap_or_default(),
                        None => LineHeight::default(),
                    }
                }
                _ => {
                    font.font_smoothing = parse_enum(
                        props.str(prop),
                        "font-smoothing",
                        &[
                            ("none", FontSmoothing::None),
                            ("antialiased", FontSmoothing::AntiAliased),
                        ],
                    )
                }
            }
        }
        p::JUSTIFY => {
            if let Some(l) = &mut c.text_layout {
                l.justify = parse_enum(
                    props.str(prop),
                    "justify",
                    &[
                        ("left", Justify::Left),
                        ("right", Justify::Right),
                        ("center", Justify::Center),
                        ("justified", Justify::Justified),
                        ("justify", Justify::Justified),
                    ],
                )
            }
        }
        _ => {}
    }
}
