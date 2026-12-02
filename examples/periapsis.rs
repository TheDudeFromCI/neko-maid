//! A title screen with a live navigation display and settings panel.

use bevy::{prelude::*, window::WindowResolution};
use neko_maid::prelude::*;

fn main() {
    App::new()
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Periapsis".into(),
                resolution: WindowResolution::new(1120, 700),
                resize_constraints: bevy::window::WindowResizeConstraints {
                    min_width: 840.0,
                    min_height: 560.0,
                    ..default()
                },
                ..default()
            }),
            ..default()
        }))
        .add_plugins(NekoMaidPlugin)
        .add_systems(Startup, setup)
        .add_systems(Update, menu_events.after(neko_maid::NekoMaidSystems))
        .run();
}

fn setup(mut commands: Commands, assets: Res<AssetServer>) {
    commands.spawn(Camera2d);
    commands.spawn(NekoUITree::new(assets.load("periapsis.neko_ui")));
}

fn menu_events(
    mut events: MessageReader<NekoEvent>,
    mut trees: Query<&mut NekoUITree>,
    mut exit: MessageWriter<AppExit>,
) {
    for event in events.read() {
        let Ok(mut tree) = trees.get_mut(event.tree) else {
            continue;
        };

        match event.value.as_str() {
            Some("home") => tree.set_var("screen", "home"),
            Some("settings") => tree.set_var("screen", "settings"),
            Some("launch") => tree.set_var("screen", "flight"),
            Some("quit") => {
                exit.write(AppExit::Success);
            }
            _ => {
                for name in ["signal", "grid", "callsign"] {
                    if let Some(value) = event.value.get(name) {
                        tree.set_var(name, value.clone());
                    }
                }
            }
        }
    }
}
