//! Pointer and keyboard interaction for native interactive widgets.

use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use super::apply::NekoInteractive;
use super::navigation::NekoNavigation;
use crate::compile::props::{self, InteractionKind, NativeKind, native_class};
use crate::runtime::Runtime;
use crate::runtime::arena::Id;
use crate::tree::{NekoElement, NekoUITree};
use crate::value::Value;

/// The element that currently has keyboard focus.
#[derive(Resource, Debug, Default)]
pub struct NekoFocus {
    /// The focused element entity.
    pub entity: Option<Entity>,
}

/// Runs `f` on the runtime of an element entity.
pub(super) fn with_runtime(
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

/// Updates the shared focus and sends the corresponding widget interactions.
pub(super) fn change_focus(
    focus: &mut NekoFocus,
    target: Option<Entity>,
    elements: &Query<&NekoElement>,
    trees: &mut Query<&mut NekoUITree>,
) {
    if focus.entity == target {
        return;
    }
    if let Some(old) = focus.entity {
        set_focus(old, false, elements, trees);
    }
    focus.entity = target;
    if let Some(target) = target {
        set_focus(target, true, elements, trees);
    }
}

pub(super) fn toggle_checkbox(rt: &mut Runtime, id: Id) {
    let checked = rt.intrinsic(id).is_some_and(Value::truthy);
    rt.set_intrinsic(id, Value::Bool(!checked));
}

/// Returns whether an element has a native class.
fn has_class(rt: &Runtime, id: Id, class: &str) -> bool {
    let c = rt.program.native_class(class);
    rt.elems
        .get(id)
        .is_some_and(|e| e.native_classes.contains(&c))
}

/// Translates Bevy [`Interaction`] changes into native classes, emits and
/// widget behavior.
#[allow(clippy::type_complexity)]
pub(crate) fn interactions(
    changed: Query<(Entity, &Interaction), (Changed<Interaction>, With<NekoElement>)>,
    elements: Query<&NekoElement>,
    mut interactive: Query<&mut NekoInteractive>,
    mut trees: Query<&mut NekoUITree>,
    mut focus: ResMut<NekoFocus>,
    mouse: Option<Res<ButtonInput<MouseButton>>>,
    navigation: Option<Res<NekoNavigation>>,
) {
    let mut focus_target = None;
    for (entity, interaction) in &changed {
        let mut start_drag = false;
        let in_active_menu = navigation
            .as_ref()
            .is_some_and(|nav| elements.get(entity).is_ok_and(|el| el.tree == nav.tree));
        with_runtime(entity, &elements, &mut trees, |rt, id| {
            let Some(native) = rt.elems.get(id).map(|e| e.native) else {
                return;
            };
            if !rt.is_enabled(id) {
                return;
            }
            let was_down = has_class(rt, id, native_class::DOWN);
            let was_hover = has_class(rt, id, native_class::HOVER);

            match interaction {
                Interaction::Pressed => {
                    if !was_hover {
                        rt.set_native_class(id, native_class::HOVER, true);
                        rt.interact(id, InteractionKind::Hover);
                    }
                    rt.set_native_class(id, native_class::DOWN, true);
                    rt.interact(id, InteractionKind::Down);
                    start_drag = native == NativeKind::Slider;
                    if native == NativeKind::TextInput
                        || (in_active_menu && native.is_interactive())
                    {
                        focus_target = Some(entity);
                    }
                }
                Interaction::Hovered => {
                    if was_down {
                        rt.set_native_class(id, native_class::DOWN, false);
                        rt.interact(id, InteractionKind::Up);
                        rt.interact(id, InteractionKind::Click);
                        match native {
                            NativeKind::Button => rt.interact(id, InteractionKind::Submit),
                            NativeKind::Checkbox => toggle_checkbox(rt, id),
                            _ => {}
                        }
                    }
                    if !was_hover {
                        rt.set_native_class(id, native_class::HOVER, true);
                        rt.interact(id, InteractionKind::Hover);
                    }
                }
                Interaction::None => {
                    if was_down {
                        rt.set_native_class(id, native_class::DOWN, false);
                        rt.interact(id, InteractionKind::Up);
                    }
                    if was_hover {
                        rt.set_native_class(id, native_class::HOVER, false);
                        rt.interact(id, InteractionKind::Leave);
                    }
                }
            }
        });
        if start_drag && let Ok(mut i) = interactive.get_mut(entity) {
            i.dragging = true;
        }
    }

    // Focus changes. Clicking anywhere else removes focus.
    let clicked = mouse.is_some_and(|m| m.just_pressed(MouseButton::Left));
    if focus_target.is_some() || clicked {
        change_focus(&mut focus, focus_target, &elements, &mut trees);
    }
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

/// Types into the focused text input.
pub(crate) fn text_input(
    mut keys: MessageReader<KeyboardInput>,
    mut focus: ResMut<NekoFocus>,
    elements: Query<&NekoElement>,
    mut trees: Query<&mut NekoUITree>,
    navigation: Option<Res<NekoNavigation>>,
) {
    let Some(entity) = focus.entity else {
        keys.clear();
        return;
    };
    if navigation
        .as_ref()
        .is_some_and(|nav| trees.contains(nav.tree))
    {
        keys.clear();
        return;
    }
    let mut keys = keys
        .read()
        .filter(|key| key.state == ButtonState::Pressed)
        .peekable();
    if keys.peek().is_none() {
        return;
    }
    let mut blur = false;
    with_runtime(entity, &elements, &mut trees, |rt, id| {
        if rt.is_enabled(id) && rt.elems[id].native == NativeKind::TextInput {
            blur = edit_text(rt, id, keys);
        }
    });
    if blur {
        change_focus(&mut focus, None, &elements, &mut trees);
    }
}

/// Applies text input, returning whether the field should blur.
pub(super) fn edit_text<'a>(
    rt: &mut Runtime,
    id: Id,
    keys: impl IntoIterator<Item = &'a KeyboardInput>,
) -> bool {
    let mut text = rt
        .intrinsic(id)
        .map(Value::to_display_string)
        .unwrap_or_default();
    let max_len = rt
        .resolve(id, props::MAX_LENGTH)
        .and_then(Value::as_f64)
        .map_or(usize::MAX, |n| n as usize);
    let mut submit = false;
    let mut blur = false;
    for key in keys {
        match &key.logical_key {
            Key::Enter => submit |= !key.repeat,
            Key::Escape => blur = true,
            Key::Backspace => {
                text.pop();
            }
            _ => {
                if let Some(input) = &key.text {
                    let remaining = max_len.saturating_sub(text.chars().count());
                    text.extend(input.chars().filter(|c| !c.is_control()).take(remaining));
                }
            }
        }
    }
    rt.set_intrinsic(id, Value::from(text));
    if submit {
        rt.interact(id, InteractionKind::Submit);
    }
    blur
}
