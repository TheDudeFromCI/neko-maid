//! Opt-in keyboard and gamepad navigation for an active NekoMaid UI tree.

use bevy::ecs::entity::EntityHashSet;
use bevy::input::ButtonState;
use bevy::input::gamepad::GamepadButtonStateChangedEvent;
use bevy::input::keyboard::{Key, KeyboardFocusLost, KeyboardInput};
use bevy::input_focus::InputFocus;
use bevy::input_focus::directional_navigation::DirectionalNavigationMap;
use bevy::input_focus::tab_navigation::{NavAction, TabGroup, TabIndex, TabNavigation};
use bevy::math::CompassOctant;
use bevy::prelude::*;
use bevy::ui::{ComputedNode, UiGlobalTransform};

use super::input::{NekoFocus, change_focus, edit_text, toggle_checkbox, with_runtime};
use super::sync_tree;
use crate::compile::props::{self, InteractionKind, NativeKind};
use crate::runtime::{Runtime, arena::Id};
use crate::tree::{NekoElement, NekoEvent, NekoUITree};
use crate::value::Value;

/// Enables keyboard and gamepad navigation for one active UI tree.
///
/// Insert this resource to opt in. Change its tree when opening another
/// menu, or remove it to stop handling navigation input.
#[derive(Resource, Debug)]
pub struct NekoNavigation {
    /// The entity containing the active [`NekoUITree`].
    pub tree: Entity,
}

#[derive(Resource, Default)]
pub(crate) struct NavigationState {
    tree: Option<Entity>,
    order: Vec<Entity>,
    focused_slot: Option<usize>,
    /// Whether the active tree's `TabGroup` was inserted by navigation.
    owns_group: bool,
}

fn collect_controls(
    entity: Entity,
    parent_visible: bool,
    rt: &Runtime,
    hierarchy: &Query<(Option<&Children>, Option<&NekoElement>)>,
    order: &mut Vec<Entity>,
) {
    let Ok((children, element)) = hierarchy.get(entity) else {
        return;
    };
    let mut visible = parent_visible;
    if let Some(element) = element {
        let id = element.id;
        let Some(widget) = rt.elems.get(id).filter(|e| e.entity == Some(entity)) else {
            return;
        };
        if rt.resolve(id, props::DISPLAY).and_then(Value::as_str) == Some("none") {
            return;
        }
        visible = match rt.resolve(id, props::VISIBILITY).and_then(Value::as_str) {
            Some("hidden") => false,
            Some("visible") => true,
            _ => parent_visible,
        };
        if visible && rt.is_enabled(id) && widget.native.is_interactive() {
            order.push(entity);
        }
    }
    if let Some(children) = children {
        for child in children.iter() {
            collect_controls(child, visible, rt, hierarchy, order);
        }
    }
}

/// Synchronizes Bevy tab metadata and repairs focus after UI changes.
#[allow(clippy::too_many_arguments)]
pub(crate) fn prepare(
    active: Option<Res<NekoNavigation>>,
    mut state: ResMut<NavigationState>,
    mut focus: ResMut<NekoFocus>,
    elements: Query<&NekoElement>,
    hierarchy: Query<(Option<&Children>, Option<&NekoElement>)>,
    mut trees: Query<&mut NekoUITree>,
    groups: Query<(), With<TabGroup>>,
    mut commands: Commands,
    mut outgoing: MessageWriter<NekoEvent>,
) {
    let tree = active
        .as_ref()
        .map(|nav| nav.tree)
        .filter(|&tree| trees.contains(tree));
    let mut order = Vec::new();
    if let Some(tree) = tree
        && let Ok(ui) = trees.get(tree)
        && let Some(rt) = ui.runtime.as_ref()
    {
        collect_controls(tree, true, rt, &hierarchy, &mut order);
    }

    if state.tree != tree {
        if let Some(previous) = state.tree
            && state.owns_group
            && let Ok(mut entity) = commands.get_entity(previous)
        {
            entity.remove::<TabGroup>();
        }
        // A modal group confines Bevy's helper to this tree once it has
        // focus. Initial focus is selected from our eligible list. A group
        // the user already placed on the tree is left untouched.
        state.owns_group = tree.is_some_and(|tree| !groups.contains(tree));
        if let Some(tree) = tree
            && state.owns_group
        {
            commands.entity(tree).insert(TabGroup::modal());
        }
    }
    if state.order != order {
        let old: EntityHashSet = state.order.iter().copied().collect();
        let current: EntityHashSet = order.iter().copied().collect();
        for entity in old.difference(&current) {
            if let Ok(mut entity) = commands.get_entity(*entity) {
                entity.remove::<TabIndex>();
            }
        }
        for entity in current.difference(&old) {
            commands.entity(*entity).insert(TabIndex(0));
        }
    }

    if let Some(focused) = focus.entity {
        let owner = elements.get(focused).ok().map(|el| el.tree);
        let switched_away = owner.is_some() && owner == state.tree && state.tree != tree;
        let stale = owner.is_none() || (owner == tree && !order.contains(&focused));
        if switched_away || stale {
            // If focus was explicitly cleared by the pointer or Escape,
            // there is nothing to repair. An invalidated target moves to the
            // nearest surviving neighbor, else to its old position.
            let fallback = if !switched_away && state.tree == tree && !order.is_empty() {
                state.focused_slot.map(|slot| {
                    let survives = |candidate: &&Entity| order.contains(candidate);
                    let slot = slot.min(state.order.len());
                    state.order[slot..]
                        .iter()
                        .skip(1)
                        .find(survives)
                        .or_else(|| state.order[..slot].iter().rev().find(survives))
                        .copied()
                        .unwrap_or(order[slot.min(order.len() - 1)])
                })
            } else {
                None
            };
            change_focus(&mut focus, fallback, &elements, &mut trees);
            // The previous menu is no longer synced by `navigate`, so publish
            // its blur and style change in this update.
            if switched_away
                && let Some(owner) = owner
                && let Ok(mut ui) = trees.get_mut(owner)
                && let Some(rt) = ui.runtime.as_mut()
            {
                rt.settle();
                sync_tree(rt, owner, &mut commands, &mut outgoing);
            }
        }
    }
    state.tree = tree;
    state.order = order;
    state.focused_slot = focus
        .entity
        .and_then(|entity| state.order.iter().position(|&e| e == entity));
}

#[derive(Clone, Copy)]
enum Action {
    Tab(bool),
    Direction(CompassOctant),
    Confirm,
    Space,
}

fn keyboard_action(key: &KeyboardInput, reverse_tab: bool) -> Option<Action> {
    use CompassOctant::{East, North, South, West};
    Some(match &key.logical_key {
        Key::Tab if !key.repeat => Action::Tab(reverse_tab),
        Key::ArrowUp => Action::Direction(North),
        Key::ArrowDown => Action::Direction(South),
        Key::ArrowLeft => Action::Direction(West),
        Key::ArrowRight => Action::Direction(East),
        Key::Enter if !key.repeat => Action::Confirm,
        Key::Space if !key.repeat => Action::Space,
        Key::Character(text) if text == " " && !key.repeat => Action::Space,
        _ => return None,
    })
}

fn gamepad_action(button: GamepadButton) -> Option<Action> {
    use CompassOctant::{East, North, South, West};
    Some(match button {
        GamepadButton::DPadUp => Action::Direction(North),
        GamepadButton::DPadDown => Action::Direction(South),
        GamepadButton::DPadLeft => Action::Direction(West),
        GamepadButton::DPadRight => Action::Direction(East),
        GamepadButton::South => Action::Confirm,
        _ => return None,
    })
}

fn directional_map(
    order: &[Entity],
    layout: &Query<(&ComputedNode, &UiGlobalTransform)>,
) -> DirectionalNavigationMap {
    use CompassOctant::{East, North, South, West};
    let positions: Vec<_> = order
        .iter()
        .filter_map(|&entity| {
            let (node, transform) = layout.get(entity).ok()?;
            (node.size().min_element() > 0.0).then_some((entity, transform.translation))
        })
        .collect();
    let mut map = DirectionalNavigationMap::default();
    for &(entity, origin) in &positions {
        for (direction, axis) in [
            (North, Vec2::NEG_Y),
            (South, Vec2::Y),
            (West, Vec2::NEG_X),
            (East, Vec2::X),
        ] {
            let nearest = positions
                .iter()
                .filter_map(|&(target, position)| {
                    let delta = position - origin;
                    let forward = delta.dot(axis);
                    let lateral = delta.perp_dot(axis).abs();
                    (forward > 0.0).then_some((target, forward + 2.0 * lateral))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((target, _)) = nearest {
                map.add_edge(entity, target, direction);
            }
        }
    }
    map
}

#[derive(Clone, Copy)]
enum Input<'a> {
    Keyboard(&'a KeyboardInput, bool),
    Gamepad(GamepadButton),
}

/// Applies ordered keyboard input and gamepad button presses to the active menu.
#[allow(clippy::too_many_arguments)]
pub(crate) fn navigate(
    mut keys: MessageReader<KeyboardInput>,
    mut buttons: MessageReader<GamepadButtonStateChangedEvent>,
    mut focus_lost: MessageReader<KeyboardFocusLost>,
    mut shift: Local<[bool; 2]>,
    mut state: ResMut<NavigationState>,
    mut focus: ResMut<NekoFocus>,
    elements: Query<&NekoElement>,
    mut trees: Query<&mut NekoUITree>,
    tab: TabNavigation,
    layout: Query<(&ComputedNode, &UiGlobalTransform)>,
    mut commands: Commands,
    mut outgoing: MessageWriter<NekoEvent>,
) {
    if focus_lost.read().count() != 0 {
        *shift = [false; 2];
    }
    let keyboard = keys.read().filter_map(|key| {
        let pressed = key.state == ButtonState::Pressed;
        match key.key_code {
            KeyCode::ShiftLeft => shift[0] = pressed,
            KeyCode::ShiftRight => shift[1] = pressed,
            _ => {}
        }
        pressed.then_some(Input::Keyboard(key, shift[0] || shift[1]))
    });
    let Some(tree) = state.tree else {
        keyboard.for_each(drop);
        buttons.clear();
        return;
    };
    let outside_tree = focus.entity.and_then(|entity| {
        let owner = elements.get(entity).ok()?.tree;
        (owner != tree).then_some(owner)
    });

    let buttons = buttons
        .read()
        .filter(|button| button.state == ButtonState::Pressed)
        .map(|button| Input::Gamepad(button.button));
    let mut directions = None;
    for input in keyboard.chain(buttons) {
        let action = match input {
            Input::Keyboard(key, shift) => keyboard_action(key, shift),
            Input::Gamepad(button) => gamepad_action(button),
        };
        let current = focus.entity.filter(|entity| state.order.contains(entity));
        // Keys typed into a text input of another tree stay there, so arrows
        // and Tab cannot pull focus into the menu.
        if current.is_none()
            && let (Some(entity), Input::Keyboard(key, _)) = (focus.entity, input)
        {
            let mut typing = false;
            let mut blur = false;
            with_runtime(entity, &elements, &mut trees, |rt, id| {
                if rt.is_enabled(id) && rt.elems[id].native == NativeKind::TextInput {
                    typing = true;
                    blur = edit_text(rt, id, std::iter::once(key));
                }
            });
            if blur {
                change_focus(&mut focus, None, &elements, &mut trees);
            }
            if typing {
                continue;
            }
        }
        if let Some(Action::Tab(reverse)) = action {
            let next = if let Some(entity) = current {
                let action = if reverse {
                    NavAction::Previous
                } else {
                    NavAction::Next
                };
                tab.navigate(&InputFocus::from_entity(entity), action)
                    .ok()
                    .filter(|next| state.order.contains(next))
            } else if reverse {
                state.order.last().copied()
            } else {
                state.order.first().copied()
            };
            if next.is_some() {
                change_focus(&mut focus, next, &elements, &mut trees);
            }
            continue;
        }

        let Some(entity) = current else {
            if matches!(action, Some(Action::Direction(_))) {
                // Select a control first, so an initial key cannot trigger it.
                change_focus(
                    &mut focus,
                    state.order.first().copied(),
                    &elements,
                    &mut trees,
                );
            }
            continue;
        };
        let mut blur = false;
        let mut direction = None;
        with_runtime(entity, &elements, &mut trees, |rt, id| {
            if !rt.is_enabled(id) {
                return;
            }
            let native = rt.elems[id].native;
            match action {
                Some(Action::Confirm | Action::Space) if native == NativeKind::Button => {
                    rt.interact(id, InteractionKind::Submit);
                }
                Some(Action::Space) if native == NativeKind::Checkbox => toggle_checkbox(rt, id),
                Some(Action::Confirm) if matches!(input, Input::Gamepad(_)) => match native {
                    NativeKind::Checkbox => toggle_checkbox(rt, id),
                    NativeKind::TextInput => rt.interact(id, InteractionKind::Submit),
                    _ => {}
                },
                Some(Action::Direction(dir @ (CompassOctant::East | CompassOctant::West)))
                    if native == NativeKind::Slider =>
                {
                    adjust_slider(
                        rt,
                        id,
                        if dir == CompassOctant::East {
                            1.0
                        } else {
                            -1.0
                        },
                    );
                }
                Some(Action::Direction(CompassOctant::East | CompassOctant::West))
                    if native == NativeKind::TextInput && matches!(input, Input::Keyboard(..)) => {}
                Some(Action::Direction(dir)) => direction = Some(dir),
                _ if native == NativeKind::TextInput => {
                    if let Input::Keyboard(key, _) = input {
                        blur = edit_text(rt, id, std::iter::once(key));
                    }
                }
                _ => {}
            }
        });
        if blur {
            change_focus(&mut focus, None, &elements, &mut trees);
        }
        if let Some(dir) = direction {
            let map = directions.get_or_insert_with(|| directional_map(&state.order, &layout));
            if let Some(next) = map.get_neighbor(entity, dir) {
                change_focus(&mut focus, Some(next), &elements, &mut trees);
            }
        }
    }
    state.focused_slot = focus
        .entity
        .and_then(|entity| state.order.iter().position(|&e| e == entity));

    // Navigation follows the initial entity sync so Bevy sees current tab
    // groups. Apply any focus, value and event changes in the same update.
    for tree in std::iter::once(tree).chain(outside_tree) {
        if let Ok(mut ui) = trees.get_mut(tree)
            && let Some(rt) = ui.runtime.as_mut()
        {
            rt.settle();
            sync_tree(rt, tree, &mut commands, &mut outgoing);
        }
    }
}

fn adjust_slider(rt: &mut Runtime, id: Id, direction: f64) {
    let num = |prop| rt.resolve(id, prop).and_then(Value::as_f64);
    let min = num(props::MIN).unwrap_or(0.0);
    let max = num(props::MAX).unwrap_or(1.0);
    let step = num(props::STEP)
        .filter(|&step| step > 0.0)
        .unwrap_or((max - min).abs() / 20.0);
    let current = rt.intrinsic(id).and_then(Value::as_f64).unwrap_or(min);
    let mut next = current + direction * step;
    if step > 0.0 {
        // Snap to the same grid as dragging.
        next = min + ((next - min) / step).round() * step;
    }
    let next = next.clamp(min.min(max), min.max(max));
    rt.set_intrinsic(id, Value::Number((next * 1e9).round() / 1e9));
}
