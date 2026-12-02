//! All text in the UI files, in any number of languages.
//!
//! `locale_strings.neko_ui` holds the text of every language, and
//! `locale.neko_ui` picks and fills it in. Adding a language only means
//! editing `locale_strings.neko_ui`: this file never sees any text, and hot
//! reloading shows new languages while the game runs.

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
    commands.spawn(NekoUITree::new(asset_server.load("locale.neko_ui")));
}

/// The UI sends two kinds of requests:
/// - `{ name: name, value: x }` sets a variable, such as the language. The
///   built-in dropdown sends these too.
/// - `{ log: entry }` adds an event to the log. Entries hold message keys and
///   values, not text, so they are translated when they are shown.
fn on_ui_event(mut events: MessageReader<NekoEvent>, mut trees: Query<&mut NekoUITree>) {
    for event in events.read() {
        let Ok(mut tree) = trees.get_mut(event.tree) else {
            continue;
        };
        if let Some(name) = event.value.get("name").and_then(Value::as_str) {
            let value = event.value.get("value").cloned().unwrap_or_default();
            tree.set_var(name, value);
        } else if let Some(entry) = event.value.get("log") {
            tree.push_var("log", entry.clone());
        }
    }
}
