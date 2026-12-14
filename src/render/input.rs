//! Pointer and keyboard interaction for native interactive widgets.

use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::platform::collections::HashSet;
use bevy::prelude::*;
use bevy::ui::{ComputedStackIndex, RelativeCursorPosition};

use super::apply::NekoInteractive;
use super::scroll::ScrollDragState;
use crate::compile::props::{self, InteractionKind, NativeKind, native_class};
use crate::runtime::Runtime;
use crate::runtime::arena::Id;
use crate::tree::{NekoElement, NekoPointerTransparent, NekoUITree};
use crate::value::Value;

/// The element that currently has keyboard focus.
#[derive(Resource, Debug, Default)]
pub struct NekoFocus {
    /// The focused element entity.
    pub entity: Option<Entity>,
}

/// Runs `f` on the runtime of an element entity.
fn with_runtime(
    entity: Entity,
    elements: &Query<&NekoElement>,
    trees: &mut Query<&mut NekoUITree>,
    f: impl FnOnce(&mut Runtime, Id),
) {
    let Ok(el) = elements.get(entity) else {
        return;
    };
    let Ok(mut tree) = trees.get_mut(el.tree) else {
        return;
    };
    if let Some(rt) = tree.runtime.as_mut() {
        f(rt, el.id);
    }
}

/// Updates the rendered focus state. Rebuilds use this without emitting a
/// focus event because the same logical element still has focus.
pub(super) fn set_focus_state(rt: &mut Runtime, id: Id, on: bool) {
    rt.set_native_class(id, native_class::FOCUSED, on);
    rt.mark_prop_dirty(id, props::VALUE);
}

/// Sets or clears the focus of an element and emits its interaction.
fn set_focus(
    entity: Entity,
    on: bool,
    elements: &Query<&NekoElement>,
    trees: &mut Query<&mut NekoUITree>,
) {
    with_runtime(entity, elements, trees, |rt, id| {
        set_focus_state(rt, id, on);
        rt.interact(
            id,
            if on {
                InteractionKind::Focus
            } else {
                InteractionKind::Blur
            },
        );
    });
}

/// Updates sliders while they are dragged.
pub(crate) fn slider_drag(
    mouse: Option<Res<ButtonInput<MouseButton>>>,
    mut sliders: Query<(&NekoElement, &mut NekoInteractive, &RelativeCursorPosition)>,
    mut trees: Query<&mut NekoUITree>,
) {
    let pressed = mouse.is_some_and(|m| m.pressed(MouseButton::Left));
    for (el, mut state, cursor) in &mut sliders {
        if !state.dragging {
            continue;
        }
        if !pressed {
            state.dragging = false;
            continue;
        }
        let Some(pos) = cursor.normalized else {
            continue;
        };
        let Ok(mut tree) = trees.get_mut(el.tree) else {
            continue;
        };
        let Some(rt) = tree.runtime.as_mut() else {
            continue;
        };
        if !rt.is_enabled(el.id) {
            state.dragging = false;
            continue;
        }
        let num = |p| rt.resolve(el.id, p).and_then(Value::as_f64);
        let min = num(props::MIN).unwrap_or(0.0);
        let max = num(props::MAX).unwrap_or(1.0);
        let step = num(props::STEP).unwrap_or(0.0);
        let t = (pos.x as f64 + 0.5).clamp(0.0, 1.0);
        let mut v = min + t * (max - min);
        if step > 0.0 {
            v = (min + ((v - min) / step).round() * step).clamp(min.min(max), max.max(min));
            // Avoid values like 0.30000000000000004.
            v = (v * 1e9).round() / 1e9;
        }
        rt.set_intrinsic(el.id, Value::Number(v));
    }
}

/// Types into the focused text input. Enter submits, except in multiline
/// inputs, where it starts a new line and Ctrl+Enter submits.
pub(crate) fn text_input(
    mut keys: MessageReader<KeyboardInput>,
    held: Option<Res<ButtonInput<KeyCode>>>,
    mut focus: ResMut<NekoFocus>,
    elements: Query<&NekoElement>,
    mut trees: Query<&mut NekoUITree>,
) {
    let Some(entity) = focus.entity else {
        keys.clear();
        return;
    };
    let events: Vec<_> = keys
        .read()
        .filter(|k| k.state == ButtonState::Pressed)
        .cloned()
        .collect();
    if events.is_empty() {
        return;
    }
    let mut blur = false;
    with_runtime(entity, &elements, &mut trees, |rt, id| {
        if !rt.is_enabled(id) {
            return;
        }
        let mut text = rt
            .intrinsic(id)
            .map(Value::to_display_string)
            .unwrap_or_default();
        let max_len = rt
            .resolve(id, props::MAX_LENGTH)
            .and_then(Value::as_f64)
            .map(|n| n as usize);
        let multiline = rt.resolve(id, props::MULTILINE).is_some_and(Value::truthy);
        let ctrl = held.as_ref().is_some_and(|k| {
            k.any_pressed([
                KeyCode::ControlLeft,
                KeyCode::ControlRight,
                KeyCode::SuperLeft,
                KeyCode::SuperRight,
            ])
        });
        let fits = |text: &str| max_len.is_none_or(|m| text.chars().count() < m);
        let mut submit = false;
        for ev in events {
            match &ev.logical_key {
                Key::Backspace => {
                    text.pop();
                }
                Key::Enter if multiline && !ctrl => {
                    if fits(&text) {
                        text.push('\n');
                    }
                }
                Key::Enter => submit = true,
                Key::Escape => blur = true,
                _ => {
                    if let Some(t) = &ev.text {
                        for c in t.chars().filter(|c| !c.is_control()) {
                            if fits(&text) {
                                text.push(c);
                            }
                        }
                    }
                }
            }
        }
        rt.set_intrinsic(id, Value::from(text));
        if submit {
            rt.interact(id, InteractionKind::Submit);
        }
    });
    if blur {
        focus.entity = None;
        set_focus(entity, false, &elements, &mut trees);
    }
}

/// The pointer state of an element that reacts to the pointer: interactive
/// widgets, and other elements with a `hover` or `down` style or an
/// interaction trigger.
#[derive(Component, Debug, Default)]
pub(crate) struct NekoPointer {
    /// Whether the pointer is over the element.
    hover: bool,
    /// Whether the pointer was pressed on the element and not released yet.
    down: bool,
}

/// The NekoMaid elements under the pointer this frame: the topmost element
/// under it, and all of that element's ancestors.
///
/// Elements with `pointer-events: none` (see [`NekoPointerTransparent`]) and
/// transparent containers are never the topmost element, so the set is empty
/// while the pointer is over the world or over UI that lets it through. Updated
/// in [`NekoMaidSystems`](crate::NekoMaidSystems).
#[derive(Resource, Debug, Default)]
pub struct UnderPointer(pub(crate) HashSet<Entity>);

impl UnderPointer {
    /// Whether the element is under the pointer.
    pub fn contains(&self, entity: Entity) -> bool {
        self.0.contains(&entity)
    }

    /// Whether no element is under the pointer.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The elements under the pointer, in no particular order.
    pub fn iter(&self) -> impl Iterator<Item = Entity> + '_ {
        self.0.iter().copied()
    }
}

/// The own `pointer-events` value of an element: `true` for `auto`, `false`
/// for `none`. Elements without it take the value of their parent.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PointerEvents(pub bool);

/// Parses a `pointer-events` value. `None` means unset.
pub(crate) fn pointer_events(value: Option<&str>) -> Option<bool> {
    match value? {
        "auto" => Some(true),
        "none" => Some(false),
        other => {
            warn_once!("NekoMaid: unknown pointer-events `{other}`; expected one of auto, none");
            None
        }
    }
}

/// Marks the entities of trees that the pointer passes through with
/// [`NekoPointerTransparent`], from their own `pointer-events` value or the
/// one of their nearest ancestor that sets it. Marked elements lose their
/// `RelativeCursorPosition` and, with the `picking` feature, are not
/// pickable. The internal entities of widgets, such as scrollbars, follow
/// their element.
#[allow(clippy::type_complexity)]
pub(crate) fn pointer_transparency(
    changed: Query<(), Or<(Added<NekoElement>, Changed<PointerEvents>, Changed<ChildOf>)>>,
    mut removed: RemovedComponents<PointerEvents>,
    roots: Query<&Children, With<NekoUITree>>,
    nodes: Query<(
        Option<&Children>,
        Option<&PointerEvents>,
        Has<NekoPointerTransparent>,
        Has<NekoElement>,
        Has<NekoUITree>,
    )>,
    mut commands: Commands,
) {
    let removed = removed.read().count() > 0;
    if !removed && changed.is_empty() {
        return;
    }
    let mut stack: Vec<(Entity, bool)> = roots
        .iter()
        .flat_map(|children| children.iter().map(|c| (c, true)))
        .collect();
    while let Some((entity, inherited)) = stack.pop() {
        let Ok((children, own, marked, is_element, is_tree)) = nodes.get(entity) else {
            continue;
        };
        if is_tree {
            // Another tree, handled from its own root.
            continue;
        }
        let on = own.map_or(inherited, |p| p.0);
        if on == marked {
            let mut e = commands.entity(entity);
            if on {
                e.remove::<NekoPointerTransparent>();
                #[cfg(feature = "picking")]
                e.remove::<bevy::picking::Pickable>();
                if is_element {
                    e.insert(RelativeCursorPosition::default());
                }
            } else {
                e.insert(NekoPointerTransparent);
                #[cfg(feature = "picking")]
                e.insert(bevy::picking::Pickable::IGNORE);
                if is_element {
                    e.remove::<RelativeCursorPosition>();
                }
            }
        }
        if let Some(children) = children {
            stack.extend(children.iter().map(|c| (c, on)));
        }
    }
}

/// The elements of a query that can be under the pointer.
type PointerTargets<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static RelativeCursorPosition,
        &'static ComputedNode,
        Option<&'static InheritedVisibility>,
        Has<NekoPointer>,
        Option<&'static BackgroundColor>,
        Has<ImageNode>,
        Has<Text>,
        &'static Node,
    ),
    (With<NekoElement>, Without<NekoPointerTransparent>),
>;

/// Finds the elements under the pointer: the topmost element under it, and
/// all of that element's ancestors, as in HTML. Elements drawn over others
/// hide them from the pointer, but an element never hides its ancestors, so
/// a `div` stays under the pointer while it is over a `button` inside of it.
/// Descendants drawn outside of their parent's bounds still count as inside.
///
/// Only elements that draw something (a background, an image or text),
/// react to the pointer, or scroll can be hit, and never elements with
/// `pointer-events: none`. Transparent containers, such
/// as a full screen layout, let the pointer through to what is below them.
fn under_pointer(
    targets: &PointerTargets,
    stack: &Query<&ComputedStackIndex>,
    parents: &Query<&ChildOf>,
) -> HashSet<Entity> {
    let top = targets
        .iter()
        .filter(
            |(_, cursor, _, visible, reacts, background, image, text, node)| {
                cursor.cursor_over
                    && visible.is_none_or(|v| v.get())
                    && (*reacts
                        || *image
                        || *text
                        || background.is_some_and(|b| b.0.alpha() > 0.0)
                        || node.overflow.x == OverflowAxis::Scroll
                        || node.overflow.y == OverflowAxis::Scroll)
            },
        )
        .max_by_key(|(entity, ..)| stack.get(*entity).map_or(0, |s| s.0))
        .map(|(e, ..)| e);
    let mut out = HashSet::new();
    let mut e = top;
    while let Some(entity) = e {
        out.insert(entity);
        e = parents.get(entity).ok().map(ChildOf::parent);
    }
    out
}

/// Updates the `hover` and `down` classes, runs interaction triggers and the
/// behavior of interactive widgets, moves keyboard focus, and runs
/// `down-outside` triggers.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub(crate) fn pointer(
    mouse: Option<Res<ButtonInput<MouseButton>>>,
    drag: Res<ScrollDragState>,
    mut focus: ResMut<NekoFocus>,
    mut tracked: Query<(Entity, &NekoElement, &mut NekoPointer)>,
    mut interactive: Query<&mut NekoInteractive>,
    targets: PointerTargets,
    stack: Query<&ComputedStackIndex>,
    parents: Query<&ChildOf>,
    elements: Query<&NekoElement>,
    mut trees: Query<&mut NekoUITree>,
    mut under_res: ResMut<UnderPointer>,
) {
    let pressed = mouse
        .as_ref()
        .is_some_and(|m| m.just_pressed(MouseButton::Left));
    let released = mouse
        .as_ref()
        .is_some_and(|m| m.just_released(MouseButton::Left));
    under_res.0 = under_pointer(&targets, &stack, &parents);
    let under = &under_res.0;

    let mut focus_target = None;
    for (entity, el, mut state) in &mut tracked {
        let over = under.contains(&entity);
        if over == state.hover && !(over && pressed) && !(state.down && released) {
            continue;
        }
        let Ok(mut tree) = trees.get_mut(el.tree) else {
            continue;
        };
        let Some(rt) = tree.runtime.as_mut() else {
            continue;
        };
        let id = el.id;
        let Some(native) = rt.elems.get(id).map(|e| e.native) else {
            continue;
        };
        if !rt.is_enabled(id) {
            // Disabled elements do not react, and lose their pointer state.
            rt.set_native_class(id, native_class::HOVER, false);
            rt.set_native_class(id, native_class::DOWN, false);
            *state = NekoPointer::default();
            continue;
        }
        if over && !state.hover {
            state.hover = true;
            rt.set_native_class(id, native_class::HOVER, true);
            rt.interact(id, InteractionKind::Hover);
        }
        if over && pressed {
            state.down = true;
            rt.set_native_class(id, native_class::DOWN, true);
            rt.interact(id, InteractionKind::Down);
            match native {
                NativeKind::Slider => {
                    if let Ok(mut i) = interactive.get_mut(entity) {
                        i.dragging = true;
                    }
                }
                NativeKind::TextInput => focus_target = Some(entity),
                _ => {}
            }
        }
        if state.down && (released || !over) {
            state.down = false;
            rt.set_native_class(id, native_class::DOWN, false);
            rt.interact(id, InteractionKind::Up);
            // A press that dragged a scroll pane is not a click.
            if released && over && !drag.moving() {
                rt.interact(id, InteractionKind::Click);
                if native == NativeKind::Checkbox {
                    let v = rt.intrinsic(id).is_some_and(Value::truthy);
                    rt.set_intrinsic(id, Value::Bool(!v));
                }
            }
        }
        if !over && state.hover {
            state.hover = false;
            rt.set_native_class(id, native_class::HOVER, false);
            rt.interact(id, InteractionKind::Leave);
        }
    }

    // Focus changes. Pressing anywhere else removes focus.
    if let Some(target) = focus_target {
        if focus.entity != Some(target) {
            if let Some(old) = focus.entity.replace(target) {
                set_focus(old, false, &elements, &mut trees);
            }
            set_focus(target, true, &elements, &mut trees);
        }
    } else if pressed && let Some(old) = focus.entity.take() {
        set_focus(old, false, &elements, &mut trees);
    }
    if let Some(f) = focus.entity
        && elements.get(f).is_err()
    {
        focus.entity = None;
    }

    if pressed {
        for mut tree in &mut trees {
            if let Some(rt) = tree.runtime.as_mut()
                && !rt.outside_handlers.is_empty()
            {
                rt.down_outside(|e| under.contains(&e));
            }
        }
    }
}

/// Remembers the scroll position of named elements, so that they keep it
/// when they are created again.
pub(crate) fn save_scroll(
    changed: Query<(&NekoElement, &ScrollPosition), Changed<ScrollPosition>>,
    mut trees: Query<&mut NekoUITree>,
) {
    for (el, scroll) in &changed {
        let Ok(mut tree) = trees.get_mut(el.tree) else {
            continue;
        };
        if let Some(e) = tree
            .runtime
            .as_mut()
            .and_then(|rt| rt.elems.get_mut(el.id))
            .filter(|e| e.id.is_some())
        {
            e.scroll = Some(scroll.0);
        }
    }
}
