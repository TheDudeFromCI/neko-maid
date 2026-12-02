//! Scrolling of elements with `overflow: scroll`, by mouse wheel and, when
//! `drag-scroll` is set, by dragging.

use bevy::input::mouse::{MouseScrollUnit, MouseWheel};
use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use super::input::UnderPointer;

use super::apply::NekoInteractive;
use crate::compile::props;
use crate::tree::{NekoElement, NekoUITree};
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
        .map(|(entity, _, _, computed, _, _)| (computed.stack_index, entity))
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
    mut nodes: ScrollQuery,
) {
    let Some(mouse) = mouse else {
        return;
    };
    let drag = &mut state.drag;
    if !mouse.pressed(MouseButton::Left) {
        *drag = None;
        return;
    }

    if mouse.just_pressed(MouseButton::Left) {
        // Dragging a slider moves the slider, not its container.
        if widgets.iter().any(|w| w.dragging) {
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
            .max_by_key(|(_, _, _, computed, _, _)| computed.stack_index)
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
