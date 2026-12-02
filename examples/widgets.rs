//! The widgets that come with NekoMaid, scroll panes and multiline text
//! inputs.

use bevy::prelude::*;
use neko_maid::prelude::*;

fn main() {
    App::new()
        .add_plugins(DefaultPlugins)
        .add_plugins(NekoMaidPlugin)
        .add_systems(Startup, setup)
        .add_systems(Update, fill)
        .add_systems(Update, on_ui_event.after(neko_maid::NekoMaidSystems))
        .run();
}

fn setup(asset_server: Res<AssetServer>, mut commands: Commands) {
    commands.spawn(Camera2d);
    let log: Vec<Value> = (1..=30)
        .map(|i| Value::from(format!("Log line {i}")))
        .collect();
    commands.spawn(NekoUITree::new(asset_server.load("widgets.neko_ui")).with_var("log", log));
}

/// Fills the progress bar a little every second.
fn fill(time: Res<Time>, mut timer: Local<f32>, mut trees: Query<&mut NekoUITree>) {
    *timer += time.delta_secs();
    if *timer < 1.0 {
        return;
    }
    *timer = 0.0;
    for mut tree in &mut trees {
        let p = tree
            .get_var("progress")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        tree.set_var("progress", (p + 0.1).min(1.0));
    }
}

fn on_ui_event(mut events: MessageReader<NekoEvent>, mut trees: Query<&mut NekoUITree>) {
    for event in events.read() {
        let Ok(mut tree) = trees.get_mut(event.tree) else {
            continue;
        };
        // The built-in widgets send `{ name, value }`.
        if let (Some(name), Some(value)) = (event.value.get("name"), event.value.get("value")) {
            tree.set_var("last-choice", format!("{name}: {value}"));
        } else if let Some(notes) = event.value.get("notes") {
            tree.set_var("notes", notes.clone());
        } else if event.value == Value::from("reset") {
            tree.set_var("progress", 0.0);
        } else if event.value == Value::from("log") {
            let mut log = match tree.get_var("log") {
                Some(Value::List(l)) => l.to_vec(),
                _ => Vec::new(),
            };
            log.push(Value::from(format!("Log line {}", log.len() + 1)));
            tree.set_var("log", log);
        }
    }
}
