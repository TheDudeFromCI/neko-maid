//! Changes global variables every frame on a tree with 400 widgets, logging
//! the frame rate. Press Up/Down to change the number of widgets.

use bevy::diagnostic::{DiagnosticsStore, FrameTimeDiagnosticsPlugin};
use bevy::prelude::*;
use neko_maid::prelude::*;

fn main() {
    App::new()
        .add_plugins(DefaultPlugins)
        .add_plugins(FrameTimeDiagnosticsPlugin::default())
        .add_plugins(NekoMaidPlugin)
        .add_systems(Startup, setup)
        .add_systems(Update, (animate, change_count, log_fps))
        .run();
}

fn setup(asset_server: Res<AssetServer>, mut commands: Commands) {
    commands.spawn(Camera2d);
    commands.spawn(NekoUITree::new(asset_server.load("stress.neko_ui")));
}

fn animate(
    time: Res<Time>,
    mouse: Res<ButtonInput<MouseButton>>,
    mut trees: Query<&mut NekoUITree>,
) {
    if mouse.pressed(MouseButton::Left) {
        return;
    }
    let t = time.elapsed_secs_f64();
    let color = Color::hsl(((t % 4.0) / 4.0 * 360.0) as f32, 0.5, 0.3);
    let num = ((20.0 + (t * 5.0).sin() * 5.0) * 20.0).round() / 20.0;
    for mut tree in &mut trees {
        tree.set_var("random-color", color);
        tree.set_var("random-num", num);
    }
}

fn change_count(
    keys: Res<ButtonInput<KeyCode>>,
    mut trees: Query<&mut NekoUITree>,
    mut count: Local<Option<i32>>,
) {
    let c = count.get_or_insert(400);
    if keys.just_pressed(KeyCode::ArrowUp) {
        *c += 100;
    } else if keys.just_pressed(KeyCode::ArrowDown) {
        *c = (*c - 100).max(0);
    } else {
        return;
    }
    info!("Widgets: {c}");
    for mut tree in &mut trees {
        tree.set_var("count", *c);
    }
}

fn log_fps(diagnostics: Res<DiagnosticsStore>, time: Res<Time>, mut last: Local<f32>) {
    if time.elapsed_secs() - *last < 1.0 {
        return;
    }
    *last = time.elapsed_secs();
    if let Some(fps) = diagnostics
        .get(&FrameTimeDiagnosticsPlugin::FPS)
        .and_then(|d| d.smoothed())
    {
        info!("FPS: {fps:.0}");
    }
}
