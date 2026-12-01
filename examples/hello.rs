//! The basics. Edit `assets/hello.neko_ui` while this runs to see hot
//! reloading in action.

use bevy::prelude::*;
use neko_maid::prelude::*;

fn main() {
    App::new()
        .add_plugins(DefaultPlugins)
        .add_plugins(NekoMaidPlugin)
        .add_systems(Startup, setup)
        .add_systems(Update, breathe)
        .run();
}

fn setup(asset_server: Res<AssetServer>, mut commands: Commands) {
    commands.spawn(Camera2d);
    commands
        .spawn(NekoUITree::new(asset_server.load("hello.neko_ui")).with_var("name", "NekoMaid"));
}

/// Changes a global variable every frame. Only the text that uses `$scale`
/// is updated.
fn breathe(time: Res<Time>, mut trees: Query<&mut NekoUITree>) {
    let scale = 1.0 + 0.25 * (time.elapsed_secs() * 2.0).sin();
    for mut tree in &mut trees {
        tree.set_var("scale", scale);
    }
}
