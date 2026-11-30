//! Sliders, text inputs and checkboxes.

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
    commands.spawn(NekoUITree::new(asset_server.load("inputs.neko_ui")));
}

fn on_ui_event(mut events: MessageReader<NekoEvent>, mut trees: Query<&mut NekoUITree>) {
    for event in events.read() {
        let Ok(mut tree) = trees.get_mut(event.tree) else {
            continue;
        };
        if let Some(volume) = event.value.get("volume") {
            tree.set_var("volume", volume.clone());
        } else if let Some(name) = event.value.get("name") {
            tree.set_var("player-name", name.clone());
        } else {
            info!("UI event: {}", event.value);
        }
    }
}
