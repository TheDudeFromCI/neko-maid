//! Bevy systems that build, update and render NekoMaid trees.

use std::time::Instant;

use bevy::asset::AssetLoadFailedEvent;
use bevy::prelude::*;
use bevy::text::LineHeight;

pub(crate) mod apply;
pub(crate) mod input;
pub(crate) mod scroll;

use apply::{ElemComponents, InputText, SliderThumb, apply, spawn_native};
use input::{NekoFocus, set_focus_state};

use crate::asset::NekoMaidUI;
use crate::compile::props::NativeKind;
use crate::runtime::{Runtime, arena::Id};
use crate::tree::{NekoElement, NekoEvent, NekoUITree};
use crate::value::Value;
use crate::world::Neko3dUITree;

/// Marks trees for rebuilding when their asset changes.
pub(crate) fn asset_events(
    mut events: MessageReader<AssetEvent<NekoMaidUI>>,
    mut failures: MessageReader<AssetLoadFailedEvent<NekoMaidUI>>,
    mut trees: Query<&mut NekoUITree>,
) {
    for event in events.read() {
        if let AssetEvent::Modified { id } | AssetEvent::LoadedWithDependencies { id } = event {
            for mut tree in &mut trees {
                if tree.asset().id() == *id {
                    tree.rebuild();
                }
            }
        }
    }
    for failure in failures.read() {
        error!("NekoMaid: {}", failure.error);
        for mut tree in &mut trees {
            if tree.asset().id() == failure.id {
                // An empty screen is a clear sign that something is wrong.
                tree.clear();
                tree.rebuild();
            }
        }
    }
}

/// Builds trees whose asset is (re)loaded.
pub(crate) fn build_trees(
    assets: Res<Assets<NekoMaidUI>>,
    mut trees: Query<(Entity, &mut NekoUITree, &mut Node, Has<Neko3dUITree>)>,
    elements: Query<&NekoElement>,
    mut focus: ResMut<NekoFocus>,
    mut commands: Commands,
) {
    for (entity, mut tree, mut node, is_3d) in &mut trees {
        if !tree.needs_build {
            continue;
        }
        let Some(asset) = assets.get(tree.asset()) else {
            if tree.runtime.is_some() {
                tree.clear();
                commands.entity(entity).despawn_related::<Children>();
            }
            continue;
        };
        let t = Instant::now();
        commands.entity(entity).despawn_related::<Children>();
        *node = if is_3d {
            // Sized to its content and placed by `world::position_trees`.
            Node {
                position_type: PositionType::Absolute,
                left: node.left,
                top: node.top,
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                ..default()
            }
        } else {
            Node {
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                ..default()
            }
        };
        let program = match asset.program_for(tree.args.iter().map(|(n, v)| (n.as_str(), v))) {
            Ok(p) => p.clone(),
            Err(e) => {
                // Keep the args of the current program.
                warn!("NekoMaid: {e}");
                tree.args = tree.built_args.clone();
                match asset.program_for(tree.args.iter().map(|(n, v)| (n.as_str(), v))) {
                    Ok(p) => p.clone(),
                    Err(_) => {
                        tree.args.clear();
                        asset.program().clone()
                    }
                }
            }
        };
        let focused_name = focus.entity.and_then(|focused| {
            let element = elements.get(focused).ok()?;
            if element.tree != entity {
                return None;
            }
            focus.entity = None;
            tree.runtime.as_ref()?.elems.get(element.id)?.id.clone()
        });
        tree.built_args = tree.args.clone();
        tree.build(program);
        if let Some(name) = focused_name
            && let Some(rt) = tree.runtime.as_mut()
        {
            // Engine variables carried over by build may control whether
            // the input exists. Restore it before processing keyboard input.
            rt.settle();
            if let Some(&id) = rt.named.get(&name)
                && rt.elems[id].native == NativeKind::TextInput
                && rt.is_enabled(id)
            {
                focus.entity = spawn_element(&mut commands, entity, rt, id);
                set_focus_state(rt, id, true);
            }
        }
        debug!(
            "Built NekoMaid tree {entity} in {} ms.",
            t.elapsed().as_millis()
        );
    }
}

/// Spawns a realized element once and records its Bevy entities.
fn spawn_element(
    commands: &mut Commands,
    tree: Entity,
    rt: &mut Runtime,
    id: Id,
) -> Option<Entity> {
    let wants_pointer = rt.wants_pointer(id);
    let e = rt.elems.get_mut(id)?;
    if e.entity.is_none() {
        let (entity, internal) = spawn_native(commands, e.native, NekoElement { tree, id });
        // Tracks the pointer without blocking it, for scrolling, pointer
        // tracking and `down-outside`.
        let mut ec = commands.entity(entity);
        ec.insert(bevy::ui::RelativeCursorPosition::default());
        if wants_pointer {
            ec.insert(input::NekoPointer::default());
        }
        if let Some(scroll) = e.scroll {
            ec.insert(ScrollPosition(scroll));
        }
        e.entity = Some(entity);
        e.internal = internal;
    }
    e.entity
}

/// Advances trees and synchronizes their entities.
pub(crate) fn update_trees(
    time: Res<Time>,
    mut trees: Query<(Entity, &mut NekoUITree)>,
    mut commands: Commands,
    mut events: MessageWriter<NekoEvent>,
    bars: Query<&scroll::NekoScrollbars>,
) {
    let dt = time.delta_secs();
    for (tree_entity, mut tree) in &mut trees {
        let Some(rt) = tree.runtime.as_mut() else {
            continue;
        };
        rt.update(dt);

        // Spawn new elements.
        for id in std::mem::take(&mut rt.spawned) {
            spawn_element(&mut commands, tree_entity, rt, id);
        }

        // Despawn removed elements.
        for entity in std::mem::take(&mut rt.despawned) {
            commands.entity(entity).try_despawn();
        }

        // Reorder children.
        let mut parents = std::mem::take(&mut rt.children_dirty);
        parents.sort_unstable();
        parents.dedup();
        let mut list = Vec::new();
        for parent in parents {
            list.clear();
            let parent_entity = match parent {
                None => tree_entity,
                Some(p) => match rt.elems.get(p) {
                    Some(e) => {
                        let Some(ent) = e.entity else { continue };
                        list.extend(e.internal);
                        ent
                    }
                    None => continue,
                },
            };
            rt.realized_children(parent, &mut list);
            // Scrollbars come last, so that they are drawn on top.
            if let Ok(b) = bars.get(parent_entity) {
                list.extend(b.tracks.iter().flatten().map(|(track, _)| *track));
            }
            commands.entity(parent_entity).replace_children(&list);
        }

        // Outgoing events.
        for ev in std::mem::take(&mut rt.outgoing) {
            events.write(NekoEvent {
                tree: tree_entity,
                element: ev.entity,
                value: ev.value,
            });
        }
    }
}

/// Applies dirty properties to components.
#[allow(clippy::type_complexity)]
pub(crate) fn apply_props(
    asset_server: Res<AssetServer>,
    mut trees: Query<&mut NekoUITree>,
    mut elems: Query<ElemComponents, With<NekoElement>>,
    mut input_texts: Query<
        (
            &mut Text,
            &mut TextFont,
            &mut LineHeight,
            &mut TextColor,
            &mut TextLayout,
            &mut Node,
        ),
        (With<InputText>, Without<NekoElement>, Without<SliderThumb>),
    >,
    mut thumbs: Query<
        (&mut Node, &mut BackgroundColor),
        (With<SliderThumb>, Without<NekoElement>, Without<InputText>),
    >,
    mut commands: Commands,
) {
    for mut tree in &mut trees {
        let Some(rt) = tree.runtime.as_mut() else {
            continue;
        };
        if rt.dirty_elems.is_empty() {
            continue;
        }
        let dirty = rt.take_dirty();
        let rt = &*rt;
        for (id, props) in dirty {
            let Some(e) = rt.elems.get(id) else {
                continue;
            };
            let Some(entity) = e.entity else {
                continue;
            };
            // Any `GlobalZIndex`, even 0, takes the element out of its
            // parent's stacking, so it is only there while the property is set.
            if props.contains(&crate::compile::props::GLOBAL_Z_INDEX) {
                match rt
                    .resolve(id, crate::compile::props::GLOBAL_Z_INDEX)
                    .and_then(Value::as_f32)
                {
                    Some(z) => commands.entity(entity).insert(GlobalZIndex(z as i32)),
                    None => commands.entity(entity).remove::<GlobalZIndex>(),
                };
            }
            if props.contains(&crate::compile::props::POINTER_EVENTS) {
                match input::pointer_events(
                    rt.resolve(id, crate::compile::props::POINTER_EVENTS)
                        .and_then(Value::as_str),
                ) {
                    Some(on) => commands.entity(entity).insert(input::PointerEvents(on)),
                    None => commands.entity(entity).remove::<input::PointerEvents>(),
                };
            }
            let Ok(mut c) = elems.get_mut(entity) else {
                continue;
            };
            let mut input_text = e.internal.and_then(|i| input_texts.get_mut(i).ok());
            let mut thumb = e.internal.and_then(|i| thumbs.get_mut(i).ok());
            apply(
                rt,
                id,
                &props,
                &mut c,
                &asset_server,
                input_text.as_mut().map(|(t, f, h, c, l, n)| {
                    (&mut **t, &mut **f, &mut **h, &mut **c, &mut **l, &mut **n)
                }),
                thumb.as_mut().map(|(n, b)| (&mut **n, &mut **b)),
            );
        }
    }
}
