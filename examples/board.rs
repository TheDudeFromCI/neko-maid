//! A 40x40 grid of cells. The engine owns the board state; clicks are sent
//! as events, and the updated board is sent back as a variable.

use bevy::prelude::*;
use neko_maid::prelude::*;

const SIZE: usize = 40;

#[derive(Resource)]
struct Board(Vec<Vec<bool>>);

impl Board {
    /// Converts the board into a NekoMaid value: a list of rows of cells.
    fn to_value(&self) -> Value {
        Value::list(self.0.iter().enumerate().map(|(y, row)| {
            Value::list(row.iter().enumerate().map(|(x, on)| {
                Value::dict([
                    ("x", Value::from(x)),
                    ("y", Value::from(y)),
                    ("on", Value::from(*on)),
                ])
            }))
        }))
    }
}

fn main() {
    App::new()
        .add_plugins(DefaultPlugins)
        .add_plugins(NekoMaidPlugin)
        .insert_resource(Board(vec![vec![false; SIZE]; SIZE]))
        .add_systems(Startup, setup)
        .add_systems(Update, toggle_cells.after(neko_maid::NekoMaidSystems))
        .run();
}

fn setup(asset_server: Res<AssetServer>, board: Res<Board>, mut commands: Commands) {
    commands.spawn(Camera2d);
    commands.spawn(
        NekoUITree::new(asset_server.load("board.neko_ui")).with_var("board", board.to_value()),
    );
}

fn toggle_cells(
    mut events: MessageReader<NekoEvent>,
    mut board: ResMut<Board>,
    mut trees: Query<&mut NekoUITree>,
) {
    let mut changed = false;
    for event in events.read() {
        let (Some(x), Some(y)) = (
            event.value.index(0).and_then(Value::as_f64),
            event.value.index(1).and_then(Value::as_f64),
        ) else {
            continue;
        };
        let cell = &mut board.0[y as usize][x as usize];
        *cell = !*cell;
        changed = true;
    }
    if changed {
        let value = board.to_value();
        for mut tree in &mut trees {
            tree.set_var("board", value.clone());
        }
    }
}
