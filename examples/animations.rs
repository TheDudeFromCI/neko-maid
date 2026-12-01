//! Animations driven by triggers.
//!
//! - Space: toggles `$star`.
//! - E: emits an event to the UI.
//! - M: pushes a message onto the `$messages` list.
//! - R: emits the `"spin"` event, which replays a timed animation.

use bevy::prelude::*;
use neko_maid::prelude::*;

fn main() {
    App::new()
        .add_plugins(DefaultPlugins)
        .add_plugins(NekoMaidPlugin)
        .add_systems(Startup, setup)
        .add_systems(Update, controls)
        .run();
}

fn setup(asset_server: Res<AssetServer>, mut commands: Commands) {
    commands.spawn(Camera2d);
    commands.spawn(NekoUITree::new(asset_server.load("animations.neko_ui")));
}

fn controls(
    keys: Res<ButtonInput<KeyCode>>,
    mut trees: Query<&mut NekoUITree>,
    mut counter: Local<u32>,
) {
    for mut tree in &mut trees {
        if keys.just_pressed(KeyCode::Space) {
            let star = tree.get_var("star").is_some_and(Value::truthy);
            tree.set_var("star", !star);
        }
        if keys.just_pressed(KeyCode::KeyE) {
            *counter += 1;
            tree.emit(format!("found treasure #{}", *counter));
        }
        if keys.just_pressed(KeyCode::KeyR) {
            tree.emit("spin");
        }
        if keys.just_pressed(KeyCode::KeyM) {
            *counter += 1;
            tree.push_var("messages", format!("Message #{}", *counter));
        }
    }
}
