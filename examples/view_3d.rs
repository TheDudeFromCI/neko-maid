//! Two live 3D previews in NekoMaid images alongside a separate world scene.

use bevy::prelude::*;
use neko_maid::prelude::*;

#[derive(Component)]
struct Spin;

fn main() {
    App::new()
        .add_plugins((DefaultPlugins, NekoMaidPlugin))
        .add_systems(Startup, setup)
        .add_systems(Update, spin)
        .run();
}

fn setup(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let camera = Transform::from_xyz(3.0, 2.0, 5.0).looking_at(Vec3::ZERO, Vec3::Y);
    commands.spawn((Camera3d::default(), camera));
    commands.spawn((
        Mesh3d(meshes.add(Sphere::new(1.0))),
        MeshMaterial3d(materials.add(Color::srgb(0.25, 0.5, 0.9))),
    ));
    commands.spawn((DirectionalLight::default(), camera));

    let mut previews = Vec::new();
    for (layer, mesh, color) in [
        (
            1,
            Mesh::from(Cuboid::from_length(1.8)),
            Color::srgb(0.95, 0.3, 0.18),
        ),
        (
            65,
            Mesh::from(Cone::new(1.0, 2.2)),
            Color::srgb(0.22, 0.85, 0.45),
        ),
    ] {
        let view = Neko3dView::new(&mut images, UVec2::splat(256), layer);
        commands.spawn((view.camera(), camera));
        commands.spawn((
            Mesh3d(meshes.add(mesh)),
            MeshMaterial3d(materials.add(color)),
            view.layers(),
            Spin,
        ));
        commands.spawn((DirectionalLight::default(), camera, view.layers()));
        previews.push(view.image());
    }
    commands.spawn(
        NekoUITree::new(asset_server.load("view_3d.neko_ui")).with_var("previews", previews),
    );
}

fn spin(time: Res<Time>, mut meshes: Query<&mut Transform, With<Spin>>) {
    for mut transform in &mut meshes {
        transform.rotate_y(time.delta_secs());
        transform.rotate_x(time.delta_secs() * 0.5);
    }
}
