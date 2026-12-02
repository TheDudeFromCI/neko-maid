//! A menu with three switchable themes.
//!
//! `themes.neko_ui` only holds the menu's structure. Its looks come from the
//! themes in `assets/themes/`, chosen with the compile-time arg `@theme`.
//! Every theme is compiled when the menu loads, so switching is instant.
//! This file knows nothing about the themes: the UI asks for args to change
//! with `{ arg: name, value: x }`.

use bevy::prelude::*;
use neko_maid::prelude::*;

fn main() {
    App::new()
        .add_plugins(DefaultPlugins)
        .add_plugins(NekoMaidPlugin)
        .add_systems(Startup, setup)
        .add_systems(Update, on_ui_event.after(neko_maid::NekoMaidSystems))
        .run();
}

fn setup(asset_server: Res<AssetServer>, mut commands: Commands) {
    commands.spawn(Camera2d);
    commands.spawn(NekoUITree::new(asset_server.load("themes.neko_ui")));
}

fn on_ui_event(mut events: MessageReader<NekoEvent>, mut trees: Query<&mut NekoUITree>) {
    for event in events.read() {
        let Ok(mut tree) = trees.get_mut(event.tree) else {
            continue;
        };
        if let Some(name) = event.value.get("arg").and_then(Value::as_str) {
            let value = event.value.get("value").cloned().unwrap_or_default();
            tree.set_arg(name, value);
        } else {
            info!("Menu: {}", event.value);
        }
    }
}
