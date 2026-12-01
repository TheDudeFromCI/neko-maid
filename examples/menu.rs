//! A dialog box with buttons that send events back to the engine.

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
    commands.spawn(NekoUITree::new(asset_server.load("menu.neko_ui")));
}

fn on_ui_event(
    mut events: MessageReader<NekoEvent>,
    mut trees: Query<&mut NekoUITree>,
    mut clicks: Local<u32>,
) {
    for event in events.read() {
        info!("UI event: {}", event.value);
        *clicks += 1;
        if let Ok(mut tree) = trees.get_mut(event.tree) {
            tree.set_var("clicks", *clicks);
            tree.set_var(
                "message",
                format!("You clicked \"{}\".", event.value.to_display_string()),
            );
        }
    }
}
