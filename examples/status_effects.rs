//! Loops, conditions and conditional styles.
//!
//! - P: adds poison.
//! - B: adds burn.
//! - C: clears all effects.
//! - G: toggles god mode.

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
    commands.spawn(NekoUITree::new(asset_server.load("status_effects.neko_ui")));
}

fn effect(name: &str, color: Color) -> Value {
    Value::dict([("name", Value::from(name)), ("color", Value::from(color))])
}

fn controls(keys: Res<ButtonInput<KeyCode>>, mut trees: Query<&mut NekoUITree>) {
    for mut tree in &mut trees {
        if keys.just_pressed(KeyCode::KeyP) {
            tree.push_var(
                "status-effects",
                effect("Poison", Color::srgb(0.3, 0.8, 0.2)),
            );
        }
        if keys.just_pressed(KeyCode::KeyB) {
            tree.push_var("status-effects", effect("Burn", Color::srgb(0.9, 0.4, 0.1)));
        }
        if keys.just_pressed(KeyCode::KeyC) {
            tree.set_var("status-effects", Value::list(Vec::<Value>::new()));
        }
        if keys.just_pressed(KeyCode::KeyG) {
            let god = tree.get_var("god-mode").is_some_and(Value::truthy);
            tree.set_var("god-mode", !god);
        }
    }
}
