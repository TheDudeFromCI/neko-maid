//! A live 3D preview and two static thumbnails that reuse one render layer.

use std::collections::VecDeque;

use bevy::prelude::*;
use neko_maid::prelude::*;

#[derive(Component)]
struct Spin;

#[derive(Resource)]
struct Thumbnails {
    tree: Entity,
    pending: Option<Entity>,
    items: VecDeque<(Mesh, Color)>,
}

fn main() {
    App::new()
        .add_plugins((DefaultPlugins, NekoMaidPlugin))
        .add_systems(Startup, setup)
        .add_systems(Update, (spin, update_thumbnails))
        .run();
}

fn setup(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    // Draw the blue sphere in the main world on Bevy's default layer.
    let camera = Transform::from_xyz(3.0, 2.0, 5.0).looking_at(Vec3::ZERO, Vec3::Y);
    commands.spawn((Camera3d::default(), camera));
    commands.spawn((
        Mesh3d(meshes.add(Sphere::new(1.0))),
        MeshMaterial3d(materials.add(Color::srgb(0.25, 0.5, 0.9))),
    ));
    commands.spawn((DirectionalLight::default(), camera));

    // Keep an offscreen camera running for the animated cube. Its camera,
    // mesh, and light share layer 1.
    let view = Neko3dView::new(&mut images, UVec2::splat(256), 1);
    commands.spawn((view.camera(), camera));
    commands.spawn((
        Mesh3d(meshes.add(Cuboid::from_length(1.8))),
        MeshMaterial3d(materials.add(Color::srgb(0.95, 0.3, 0.18))),
        view.layers(),
        Spin,
    ));
    commands.spawn((DirectionalLight::default(), camera, view.layers()));

    // Start the UI with the live texture. The template displays each handle
    // in the previews list as an image.
    let tree = commands
        .spawn(
            NekoUITree::new(asset_server.load("view_3d.neko_ui"))
                .with_var("previews", vec![view.image()]),
        )
        .id();
    // Queue two static thumbnails to add to the preview list as they finish.
    commands.insert_resource(Thumbnails {
        tree,
        pending: None,
        items: VecDeque::from([
            (
                Mesh::from(Cone::new(1.0, 2.2)),
                Color::srgb(0.22, 0.85, 0.45),
            ),
            (Mesh::from(Torus::default()), Color::srgb(0.96, 0.62, 0.1)),
        ]),
    });
}

fn spin(time: Res<Time>, mut meshes: Query<&mut Transform, With<Spin>>) {
    for mut transform in &mut meshes {
        transform.rotate_y(time.delta_secs());
        transform.rotate_x(time.delta_secs() * 0.5);
    }
}

fn update_thumbnails(
    mut commands: Commands,
    mut ready: MessageReader<Neko3dViewReady>,
    mut thumbnails: ResMut<Thumbnails>,
    mut trees: Query<&mut NekoUITree>,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    // Match the completion message to our pending scene. By this point,
    // the GPU has finished and NekoMaid has despawned the temporary scene.
    for capture in ready.read() {
        if thumbnails.pending == Some(capture.scene) {
            thumbnails.pending = None;
            if let Ok(mut tree) = trees.get_mut(thumbnails.tree) {
                // Keep the frozen texture alive by storing its handle in the UI.
                tree.push_var("previews", capture.image.clone());
            }
        }
    }

    // The next item can take layer 65 as soon as the previous scene releases it.
    if thumbnails.pending.is_none()
        && let Some((mesh, color)) = thumbnails.items.pop_front()
    {
        // Each thumbnail gets a fresh texture, so reusing layer 65 preserves
        // every thumbnail already displayed in the UI.
        let view = Neko3dView::new(&mut images, UVec2::splat(256), 65);
        let camera = Transform::from_xyz(3.0, 2.0, 5.0).looking_at(Vec3::ZERO, Vec3::Y);
        thumbnails.pending = Some(view.spawn_once(&mut commands, camera, |scene| {
            scene.spawn((
                Mesh3d(meshes.add(mesh)),
                MeshMaterial3d(materials.add(color)),
                view.layers(),
            ));
            scene.spawn((DirectionalLight::default(), camera, view.layers()));
        }));
    }
}
