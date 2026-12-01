//! UI floating in the 3D world.
//!
//! Hover a shape to show its name plate, and click it to deal damage. The
//! plates are regular `.neko_ui` files, spawned with `Neko3dUITree` instead
//! of `NekoUITree`.

use std::f32::consts::TAU;

use bevy::picking::Pickable;
use bevy::prelude::*;
use neko_maid::prelude::*;

fn main() {
    App::new()
        .add_plugins((DefaultPlugins, MeshPickingPlugin))
        .add_plugins(NekoMaidPlugin)
        .add_systems(Startup, setup)
        .add_systems(
            Update,
            (orbit_camera, ignore_ui_picking, update_stats).before(neko_maid::NekoMaidSystems),
        )
        .run();
}

/// The stats of a shape, shown on its name plate.
#[derive(Component)]
struct Stats {
    hp: f32,
    hp_trail: f32,
    max_hp: f32,
    max_mp: f32,
    /// The phase of the mana animation.
    mp_phase: f32,
    /// The name plate tree.
    plate: Entity,
}

fn setup(
    asset_server: Res<AssetServer>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    commands.spawn((
        Camera3d::default(),
        Transform::from_xyz(0.0, 5.0, 10.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));

    commands.spawn((
        DirectionalLight {
            illuminance: 8000.0,
            shadows_enabled: true,
            ..default()
        },
        Transform::from_xyz(4.0, 8.0, 3.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));

    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(12.0, 12.0))),
        MeshMaterial3d(materials.add(Color::srgb(0.25, 0.3, 0.22))),
        Pickable::IGNORE,
    ));

    let plate = asset_server.load("world_ui.neko_ui");
    let shapes = [
        (
            "Crimson Cube",
            "Guardian of Corners",
            12,
            Mesh::from(Cuboid::from_length(1.2)),
            Color::srgb(0.75, 0.2, 0.2),
            Vec3::new(-2.5, 0.6, 0.0),
            0.9,
            120.0,
        ),
        (
            "Azure Sphere",
            "Rolling Sage",
            27,
            Mesh::from(Sphere::new(0.7)),
            Color::srgb(0.2, 0.4, 0.85),
            Vec3::new(0.0, 0.7, -1.5),
            0.9,
            80.0,
        ),
        (
            "Golden Cone",
            "Pointy Menace",
            5,
            Mesh::from(Cone::new(0.7, 1.6)),
            Color::srgb(0.9, 0.7, 0.2),
            Vec3::new(2.5, 0.8, 0.5),
            1.0,
            60.0,
        ),
    ];

    for (i, (name, title, level, mesh, color, pos, height, max_hp)) in
        shapes.into_iter().enumerate()
    {
        let shape = commands
            .spawn((
                Name::new(name),
                Mesh3d(meshes.add(mesh)),
                MeshMaterial3d(materials.add(color)),
                Transform::from_translation(pos),
            ))
            .id();

        // The plate follows the shape, floating a little above it.
        let plate = commands
            .spawn(
                Neko3dUITree::new(plate.clone())
                    .following(shape)
                    .with_offset(Vec3::Y * (height + 0.05))
                    .with_units_per_pixel(0.0045)
                    .with_scale_limits(0.2, 0.75)
                    .with_var("name", name)
                    .with_var("title", title)
                    .with_var("level", level as f32),
            )
            .id();

        commands
            .entity(shape)
            .insert(Stats {
                hp: max_hp,
                hp_trail: max_hp,
                max_hp,
                max_mp: 50.0,
                mp_phase: i as f32 * 2.0,
                plate,
            })
            .observe(on_hover)
            .observe(on_leave)
            .observe(on_click);
    }
}

/// Slowly orbits the camera around the center of the scene.
fn orbit_camera(time: Res<Time>, mut cameras: Query<&mut Transform, With<Camera3d>>) {
    let angle = time.elapsed_secs() * TAU / 60.0;
    for mut transform in &mut cameras {
        let pos = Vec3::new(angle.sin() * 10.0, 5.0, angle.cos() * 10.0);
        *transform = Transform::from_translation(pos).looking_at(Vec3::Y * 0.5, Vec3::Y);
    }
}

/// Keeps the plates from blocking the mouse from the shapes behind them.
fn ignore_ui_picking(elements: Query<Entity, Added<NekoElement>>, mut commands: Commands) {
    for e in &elements {
        commands.entity(e).insert(Pickable::IGNORE);
    }
}

fn set_emissive(
    entity: Entity,
    emissive: LinearRgba,
    shapes: &Query<&MeshMaterial3d<StandardMaterial>>,
    materials: &mut Assets<StandardMaterial>,
) {
    if let Ok(handle) = shapes.get(entity)
        && let Some(material) = materials.get_mut(handle)
    {
        material.emissive = emissive;
    }
}

fn on_hover(
    over: On<Pointer<Over>>,
    stats: Query<&Stats>,
    mut trees: Query<&mut NekoUITree>,
    shapes: Query<&MeshMaterial3d<StandardMaterial>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let Ok(stats) = stats.get(over.entity) else {
        return;
    };
    if let Ok(mut tree) = trees.get_mut(stats.plate) {
        tree.set_var("shown", true);
    }
    let glow = LinearRgba::rgb(0.08, 0.07, 0.03);
    set_emissive(over.entity, glow, &shapes, &mut materials);
}

fn on_leave(
    out: On<Pointer<Out>>,
    stats: Query<&Stats>,
    mut trees: Query<&mut NekoUITree>,
    shapes: Query<&MeshMaterial3d<StandardMaterial>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let Ok(stats) = stats.get(out.entity) else {
        return;
    };
    if let Ok(mut tree) = trees.get_mut(stats.plate) {
        tree.set_var("shown", false);
    }
    set_emissive(out.entity, LinearRgba::BLACK, &shapes, &mut materials);
}

fn on_click(
    click: On<Pointer<Click>>,
    mut stats: Query<&mut Stats>,
    mut trees: Query<&mut NekoUITree>,
) {
    let Ok(mut stats) = stats.get_mut(click.entity) else {
        return;
    };
    let damage = rand::random_range(4..=18) as f32;
    stats.hp = (stats.hp - damage).max(0.0);
    if let Ok(mut tree) = trees.get_mut(stats.plate) {
        // Shakes the plate and shows a damage number.
        tree.emit(damage);
    }
}

/// Regenerates health and mana, and sends the stats to the plates.
fn update_stats(time: Res<Time>, mut shapes: Query<&mut Stats>, mut trees: Query<&mut NekoUITree>) {
    let dt = time.delta_secs();
    for mut stats in &mut shapes {
        let regen = if stats.hp <= 0.0 { stats.max_hp } else { 2.0 };
        stats.hp = (stats.hp + regen * dt).min(stats.max_hp);
        // The trail catches up with the health bar after a short delay.
        stats.hp_trail = if stats.hp_trail < stats.hp {
            stats.hp
        } else {
            stats.hp_trail - (stats.hp_trail - stats.hp) * (3.0 * dt).min(1.0)
        };
        stats.mp_phase += dt * 0.7;

        let Ok(mut tree) = trees.get_mut(stats.plate) else {
            continue;
        };
        tree.set_var("hp", stats.hp);
        tree.set_var("hp-trail", stats.hp_trail);
        tree.set_var("max-hp", stats.max_hp);
        tree.set_var("max-mp", stats.max_mp);
        tree.set_var("mp", stats.max_mp * (0.55 + 0.45 * stats.mp_phase.sin()));
    }
}
