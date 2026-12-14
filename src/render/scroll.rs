//! Scrolling of elements with `overflow: scroll`, by mouse wheel and, when
//! `drag-scroll` is set, by dragging.

use bevy::input::mouse::{MouseScrollUnit, MouseWheel};
use bevy::prelude::*;
use bevy::ui::{ComputedStackIndex, RelativeCursorPosition};

use super::input::UnderPointer;

use super::apply::NekoInteractive;
use crate::compile::props;
use crate::tree::{NekoElement, NekoPointerTransparent, NekoUITree};
use crate::value::Value;

/// How far one line of the mouse wheel scrolls, in logical pixels.
const LINE_HEIGHT: f32 = 24.0;

/// How far the pointer must move, in logical pixels, before a press turns
/// into a drag.
const DRAG_THRESHOLD: f32 = 4.0;

/// The scroll containers of NekoMaid trees.
type ScrollQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static NekoElement,
        &'static Node,
        &'static ComputedNode,
        &'static RelativeCursorPosition,
        &'static mut ScrollPosition,
    ),
    Without<NekoPointerTransparent>,
>;

/// Whether a node scrolls along each axis.
fn scroll_axes(node: &Node) -> BVec2 {
    BVec2::new(
        node.overflow.x == OverflowAxis::Scroll,
        node.overflow.y == OverflowAxis::Scroll,
    )
}

/// The largest scroll position of a node, in logical pixels.
fn max_scroll(computed: &ComputedNode) -> Vec2 {
    (computed.content_size - computed.size + computed.scrollbar_size).max(Vec2::ZERO)
        * computed.inverse_scale_factor
}

/// Scrolls the innermost scroll container under the pointer that can still
/// move in the wheel's direction. Holding Shift scrolls sideways.
pub(crate) fn wheel_scroll(
    mut wheel: MessageReader<MouseWheel>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    under: Res<UnderPointer>,
    stack: Query<&ComputedStackIndex>,
    mut nodes: ScrollQuery,
) {
    let mut delta = Vec2::ZERO;
    for ev in wheel.read() {
        let scale = match ev.unit {
            MouseScrollUnit::Line => LINE_HEIGHT,
            MouseScrollUnit::Pixel => 1.0,
        };
        delta += Vec2::new(ev.x, ev.y) * scale;
    }
    if delta == Vec2::ZERO {
        return;
    }
    // Wheels report up as positive, but scrolling down moves the content up.
    delta = -delta;
    if keys.is_some_and(|k| k.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight])) {
        delta = Vec2::new(delta.y, delta.x);
    }

    let mut hovered: Vec<_> = nodes
        .iter()
        .filter(|(e, _, node, _, _, _)| under.0.contains(e) && scroll_axes(node).any())
        .map(|(entity, ..)| (stack.get(entity).map_or(0, |s| s.0), entity))
        .collect();
    // Innermost first.
    hovered.sort_unstable_by_key(|h| std::cmp::Reverse(h.0));

    for (_, entity) in hovered {
        let Ok((_, _, node, computed, _, mut scroll)) = nodes.get_mut(entity) else {
            continue;
        };
        let axes = scroll_axes(node);
        let mut d = delta;
        // A plain wheel scrolls sideways in containers that only scroll
        // sideways.
        if axes == BVec2::new(true, false) && d.x == 0.0 {
            d = Vec2::new(d.y, 0.0);
        }
        let d = Vec2::select(axes, d, Vec2::ZERO);
        let max = max_scroll(computed);
        let new = (scroll.0 + d).clamp(Vec2::ZERO, max);
        if new != scroll.0 {
            scroll.0 = new;
            return;
        }
    }
}

/// The drag of a scroll container, if one is going on.
#[derive(Resource, Debug, Default)]
pub(crate) struct ScrollDragState {
    /// The ongoing drag.
    drag: Option<ScrollDrag>,
    /// Whether the current press started on a scrollbar, which then does
    /// not drag the container.
    on_scrollbar: bool,
}

impl ScrollDragState {
    /// Whether the pointer is dragging a container far enough to scroll it.
    /// The press that started it then does not count as a click.
    pub fn moving(&self) -> bool {
        self.drag.as_ref().is_some_and(|d| d.moving)
    }
}

/// An ongoing drag of a scroll container.
#[derive(Debug)]
struct ScrollDrag {
    /// The container.
    entity: Entity,
    /// The pointer position in the container when the drag started, from
    /// -0.5 to 0.5.
    start: Vec2,
    /// The scroll position when the drag started.
    start_scroll: Vec2,
    /// Whether the pointer moved far enough to scroll.
    moving: bool,
}

/// Scrolls containers with `drag-scroll: true` while the pointer drags them.
pub(crate) fn drag_scroll(
    mouse: Option<Res<ButtonInput<MouseButton>>>,
    mut state: ResMut<ScrollDragState>,
    under: Res<UnderPointer>,
    trees: Query<&NekoUITree>,
    widgets: Query<&NekoInteractive>,
    stack: Query<&ComputedStackIndex>,
    mut nodes: ScrollQuery,
) {
    let Some(mouse) = mouse else {
        return;
    };
    let on_scrollbar = state.on_scrollbar;
    let drag = &mut state.drag;
    if !mouse.pressed(MouseButton::Left) {
        *drag = None;
        return;
    }

    if mouse.just_pressed(MouseButton::Left) {
        // Dragging a slider moves the slider, not its container, and so does
        // dragging a scrollbar.
        if widgets.iter().any(|w| w.dragging) || on_scrollbar {
            return;
        }
        let enabled = |el: &NekoElement| {
            trees
                .get(el.tree)
                .ok()
                .and_then(|t| t.runtime.as_ref())
                .and_then(|rt| rt.resolve(el.id, props::DRAG_SCROLL))
                .is_some_and(Value::truthy)
        };
        *drag = nodes
            .iter()
            .filter(|(e, el, node, _, _, _)| {
                under.0.contains(e) && scroll_axes(node).any() && enabled(el)
            })
            .max_by_key(|(entity, ..)| stack.get(*entity).map_or(0, |s| s.0))
            .and_then(|(entity, _, _, _, cursor, scroll)| {
                Some(ScrollDrag {
                    entity,
                    start: cursor.normalized?,
                    start_scroll: scroll.0,
                    moving: false,
                })
            });
        return;
    }

    let Some(d) = drag.as_mut() else {
        return;
    };
    let Ok((_, _, node, computed, cursor, mut scroll)) = nodes.get_mut(d.entity) else {
        *drag = None;
        return;
    };
    let Some(pos) = cursor.normalized else {
        return;
    };
    let moved = (pos - d.start) * computed.size * computed.inverse_scale_factor;
    if !d.moving && moved.length() < DRAG_THRESHOLD {
        return;
    }
    d.moving = true;
    let moved = Vec2::select(scroll_axes(node), moved, Vec2::ZERO);
    let new = (d.start_scroll - moved).clamp(Vec2::ZERO, max_scroll(computed));
    if new != scroll.0 {
        scroll.0 = new;
    }
}

/// The scrollbars of a scroll container, drawn in the padding that
/// `scrollbar-width` adds along the edges that scroll.
#[derive(Component, Debug, Default)]
pub(crate) struct NekoScrollbars {
    /// The track of each axis, `[x, y]`. The thumb is the track's child.
    pub tracks: [Option<(Entity, Entity)>; 2],
    /// The width of the scrollbars, in logical pixels.
    pub width: f32,
}

impl NekoScrollbars {
    /// Which axes have a scrollbar.
    fn axes(&self) -> [bool; 2] {
        [self.tracks[0].is_some(), self.tracks[1].is_some()]
    }
}

/// A track or thumb of a scrollbar.
#[derive(Component, Debug)]
pub(crate) struct ScrollbarPart;

/// The geometry of a scrollbar along one axis, in logical pixels.
#[derive(Debug, Clone, Copy)]
struct BarGeometry {
    /// The length of the track.
    track: f32,
    /// The length of the thumb.
    thumb: f32,
    /// Where the thumb starts on the track.
    offset: f32,
    /// The largest scroll position.
    max: f32,
}

/// Computes the scrollbar of one axis of a scroll container. `bars` says
/// which axes have one: a track is shortened by the other axis' bar, which
/// takes the corner.
fn bar_geometry(
    computed: &ComputedNode,
    scroll: Vec2,
    axis: usize,
    width: f32,
    bars: [bool; 2],
) -> BarGeometry {
    let s = computed.inverse_scale_factor;
    let border = computed.border;
    let borders = (border.min_inset + border.max_inset) * s;
    // The padding box, which is what shows the content.
    let view = computed.size * s - borders;
    let other = if bars[1 - axis] { width } else { 0.0 };
    let track = (view[axis] - other).max(0.0);
    let max = max_scroll(computed)[axis];
    let ratio = view[axis] / (view[axis] + max).max(1.0);
    let thumb = (track * ratio).max((width * 2.0).min(track));
    let offset = if max > 0.0 {
        (track - thumb) * (scroll[axis] / max).clamp(0.0, 1.0)
    } else {
        0.0
    };
    BarGeometry {
        track,
        thumb,
        offset,
        max,
    }
}

/// Creates, places and colors the scrollbars of scroll containers with a
/// `scrollbar-width`. They are children of the container, moved along with
/// its scroll position so that they stay in place.
#[allow(clippy::type_complexity)]
pub(crate) fn scrollbars(
    mut commands: Commands,
    panes: Query<(
        Entity,
        &NekoElement,
        &Node,
        &ComputedNode,
        &ScrollPosition,
        Option<&NekoScrollbars>,
    )>,
    mut parts: Query<
        (&mut Node, &mut BackgroundColor),
        (With<ScrollbarPart>, Without<NekoElement>),
    >,
    trees: Query<&NekoUITree>,
) {
    for (entity, el, node, computed, scroll, bars) in &panes {
        let runtime = trees.get(el.tree).ok().and_then(|t| t.runtime.as_ref());
        let width = runtime.map_or(0.0, |rt| rt.scrollbar_width(el.id));
        let axes = scroll_axes(node);
        let want = [axes.x && width > 0.0, axes.y && width > 0.0];
        if !want[0] && !want[1] {
            if let Some(bars) = bars {
                for (track, _) in bars.tracks.iter().flatten() {
                    commands.entity(*track).try_despawn();
                }
                commands.entity(entity).remove::<NekoScrollbars>();
            }
            continue;
        }
        let Some(bars) = bars else {
            let mut tracks = [None, None];
            for (axis, t) in tracks.iter_mut().enumerate() {
                if !want[axis] {
                    continue;
                }
                let track = commands
                    .spawn((
                        ScrollbarPart,
                        Node {
                            position_type: PositionType::Absolute,
                            ..default()
                        },
                        RelativeCursorPosition::default(),
                        ChildOf(entity),
                    ))
                    .id();
                let thumb = commands
                    .spawn((
                        ScrollbarPart,
                        Node {
                            position_type: PositionType::Absolute,
                            ..default()
                        },
                        RelativeCursorPosition::default(),
                        ChildOf(track),
                    ))
                    .id();
                *t = Some((track, thumb));
            }
            // Placed on the next frame, once the parts exist.
            commands
                .entity(entity)
                .insert(NekoScrollbars { tracks, width });
            continue;
        };
        // Bars added or removed, such as by changing `overflow`.
        if bars.axes() != want {
            for (track, _) in bars.tracks.iter().flatten() {
                commands.entity(*track).try_despawn();
            }
            commands.entity(entity).remove::<NekoScrollbars>();
            continue;
        }
        if bars.width != width {
            commands.entity(entity).insert(NekoScrollbars {
                tracks: bars.tracks,
                width,
            });
        }

        let resolve = |p| {
            runtime
                .and_then(|rt| rt.resolve(el.id, p))
                .and_then(Value::as_color)
        };
        let track_color = resolve(props::SCROLLBAR_COLOR).unwrap_or(Color::NONE);
        let thumb_color =
            resolve(props::SCROLLBAR_THUMB_COLOR).unwrap_or(Color::srgba(1.0, 1.0, 1.0, 0.4));
        let s = computed.inverse_scale_factor;
        let size = computed.size * s;
        let border = computed.border;
        let inner = size - (border.min_inset + border.max_inset) * s;

        for axis in 0..2 {
            let Some((track, thumb)) = bars.tracks[axis] else {
                continue;
            };
            let g = bar_geometry(computed, scroll.0, axis, width, want);
            let radius = BorderRadius::all(Val::Px(width / 2.0));
            if let Ok((mut n, mut bg)) = parts.get_mut(track) {
                // Children move with the scroll position, so the track is
                // moved back by it.
                let (left, top, w, h) = if axis == 1 {
                    (scroll.x + inner.x - width, scroll.y, width, g.track)
                } else {
                    (scroll.x, scroll.y + inner.y - width, g.track, width)
                };
                let display = if g.max > 0.0 {
                    Display::Flex
                } else {
                    Display::None
                };
                n.set_if_neq(Node {
                    position_type: PositionType::Absolute,
                    display,
                    left: Val::Px(left),
                    top: Val::Px(top),
                    width: Val::Px(w),
                    height: Val::Px(h),
                    border_radius: radius,
                    ..default()
                });
                bg.set_if_neq(BackgroundColor(track_color));
            }
            if let Ok((mut n, mut bg)) = parts.get_mut(thumb) {
                let (left, top, w, h) = if axis == 1 {
                    (0.0, g.offset, width, g.thumb)
                } else {
                    (g.offset, 0.0, g.thumb, width)
                };
                n.set_if_neq(Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(left),
                    top: Val::Px(top),
                    width: Val::Px(w),
                    height: Val::Px(h),
                    border_radius: radius,
                    ..default()
                });
                bg.set_if_neq(BackgroundColor(thumb_color));
            }
        }
    }
}

/// An ongoing drag of a scrollbar's thumb.
#[derive(Debug)]
pub(crate) struct ThumbDrag {
    /// The scroll container.
    pane: Entity,
    /// The axis, 0 for x and 1 for y.
    axis: usize,
    /// The pointer position on the track when the drag started, from -0.5
    /// to 0.5.
    start: f32,
    /// The scroll position when the drag started.
    start_scroll: f32,
}

/// Scrolls by dragging a scrollbar's thumb, or pressing its track.
pub(crate) fn scrollbar_drag(
    mouse: Option<Res<ButtonInput<MouseButton>>>,
    mut drag: Local<Option<ThumbDrag>>,
    mut panes: Query<(&ComputedNode, &NekoScrollbars, &mut ScrollPosition)>,
    cursors: Query<&RelativeCursorPosition, With<ScrollbarPart>>,
    mut state: ResMut<ScrollDragState>,
    under: Res<UnderPointer>,
    pane_entities: Query<(Entity, &NekoScrollbars), Without<NekoPointerTransparent>>,
) {
    let Some(mouse) = mouse else {
        return;
    };
    if !mouse.pressed(MouseButton::Left) {
        *drag = None;
        return;
    }
    let along = |c: &RelativeCursorPosition, axis: usize| c.normalized.map(|n| n[axis]);

    if mouse.just_pressed(MouseButton::Left) {
        *drag = None;
        for (pane, bars) in &pane_entities {
            // The scrollbars are inside their pane, which is under the
            // pointer unless something is drawn over the scrollbar.
            if !under.0.contains(&pane) {
                continue;
            }
            for (axis, t) in bars.tracks.iter().enumerate() {
                let Some((track, thumb)) = *t else { continue };
                let Ok(cursor) = cursors.get(track) else {
                    continue;
                };
                if !cursor.cursor_over {
                    continue;
                }
                let Some(pos) = along(cursor, axis) else {
                    continue;
                };
                let Ok((computed, bars, mut scroll)) = panes.get_mut(pane) else {
                    continue;
                };
                let on_thumb = cursors.get(thumb).is_ok_and(|c| c.cursor_over);
                if !on_thumb {
                    // Pressing the track moves the thumb's center there.
                    let g = bar_geometry(computed, scroll.0, axis, bars.width, bars.axes());
                    let free = g.track - g.thumb;
                    if free > 0.0 {
                        let t = ((pos + 0.5) * g.track - g.thumb / 2.0) / free;
                        scroll.0[axis] = (t * g.max).clamp(0.0, g.max);
                    }
                }
                *drag = Some(ThumbDrag {
                    pane,
                    axis,
                    start: pos,
                    start_scroll: scroll.0[axis],
                });
                // Not a click or a drag of the container.
                state.drag = None;
                state.on_scrollbar = true;
                return;
            }
        }
        state.on_scrollbar = false;
        return;
    }

    let Some(d) = drag.as_ref() else {
        return;
    };
    let Ok((computed, bars, mut scroll)) = panes.get_mut(d.pane) else {
        *drag = None;
        return;
    };
    let Some((track, _)) = bars.tracks[d.axis] else {
        return;
    };
    let Some(pos) = cursors.get(track).ok().and_then(|c| along(c, d.axis)) else {
        return;
    };
    let g = bar_geometry(computed, scroll.0, d.axis, bars.width, bars.axes());
    let free = g.track - g.thumb;
    if free <= 0.0 {
        return;
    }
    let moved = (pos - d.start) * g.track / free * g.max;
    let new = (d.start_scroll + moved).clamp(0.0, g.max);
    if scroll.0[d.axis] != new {
        scroll.0[d.axis] = new;
    }
}

/// How close to an edge, in logical pixels, the view must be for
/// `scroll-lock` to keep it there.
const LOCK_DISTANCE: f32 = 8.0;

/// What a scroll container with `scroll-follow` or `scroll-lock` had last
/// frame.
#[derive(Component, Debug, Default)]
pub(crate) struct ScrollFollow {
    /// The content size, in logical pixels.
    content: Vec2,
    /// The largest scroll position, in logical pixels.
    max: Vec2,
}

/// Reads `scroll-follow` or `scroll-lock`: `None` when unset, `Some(None)`
/// when turned off with `none` or `false`, and the edge otherwise.
fn edge_property(value: Option<&Value>, name: &str) -> Option<Option<(usize, bool)>> {
    let v = value?;
    if *v == Value::Bool(false) {
        return Some(None);
    }
    let edge = match v.as_str() {
        Some("none") => None,
        Some("top") => Some((1, false)),
        Some("bottom") => Some((1, true)),
        Some("left") => Some((0, false)),
        Some("right") => Some((0, true)),
        _ => {
            warn_once!(
                "NekoMaid: cannot use {v} as {name}; expected top, bottom, left, right, none or false"
            );
            None
        }
    };
    Some(edge)
}

/// Keeps elements at an edge when their content grows, such as when a line
/// is added to a log: always with `scroll-follow`, and with `scroll-lock`
/// only while the view is already at that edge.
#[allow(clippy::type_complexity)]
pub(crate) fn follow_content(
    mut commands: Commands,
    mut panes: Query<(
        Entity,
        &NekoElement,
        &Node,
        &ComputedNode,
        &mut ScrollPosition,
        Option<&mut ScrollFollow>,
    )>,
    trees: Query<&NekoUITree>,
) {
    for (entity, el, node, computed, mut scroll, follow) in &mut panes {
        if !scroll_axes(node).any() {
            continue;
        }
        let runtime = trees.get(el.tree).ok().and_then(|t| t.runtime.as_ref());
        let get = |p| runtime.and_then(|rt| rt.resolve(el.id, p));
        let lock = edge_property(get(props::SCROLL_LOCK), "scroll-lock");
        let always = edge_property(get(props::SCROLL_FOLLOW), "scroll-follow");
        // A text area keeps the end of its text, where the cursor is, in
        // view, unless told otherwise.
        let text_area = runtime.is_some_and(|rt| {
            rt.elems
                .get(el.id)
                .is_some_and(|e| e.native == crate::compile::props::NativeKind::TextInput)
                && get(props::MULTILINE).is_some_and(Value::truthy)
        });
        let rule = match (lock, always) {
            (Some(Some(edge)), _) => Some((edge, true)),
            (_, Some(Some(edge))) => Some((edge, false)),
            (None, None) if text_area => Some(((1, true), false)),
            _ => None,
        };
        let Some(((axis, to_end), locked)) = rule else {
            if follow.is_some() {
                commands.entity(entity).remove::<ScrollFollow>();
            }
            continue;
        };
        let content = computed.content_size * computed.inverse_scale_factor;
        let max = max_scroll(computed);
        let Some(mut follow) = follow else {
            // Starts at the edge, as if all of the content was just added.
            commands.entity(entity).insert(ScrollFollow::default());
            continue;
        };
        if content[axis] > follow.content[axis] {
            // Where the view was before the content grew.
            let at_edge = if to_end {
                follow.max[axis] - scroll.0[axis] <= LOCK_DISTANCE
            } else {
                scroll.0[axis] <= LOCK_DISTANCE
            };
            let target = if to_end { max[axis] } else { 0.0 };
            if (!locked || at_edge) && scroll.0[axis] != target {
                scroll.0[axis] = target;
            }
        }
        if follow.content != content || follow.max != max {
            follow.content = content;
            follow.max = max;
        }
    }
}
