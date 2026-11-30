//! Loads every example asset through the asset server and renders it.

use std::time::{Duration, Instant};

use bevy::asset::{AssetPlugin, LoadState};
use bevy::prelude::*;
use neko_maid::prelude::*;

#[test]
fn all_example_assets_load_and_render() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::log::LogPlugin::default(),
        AssetPlugin::default(),
        NekoMaidPlugin,
    ));

    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let mut files: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.ends_with(".neko_ui"))
        .collect();
    files.sort();
    assert!(files.len() >= 8);

    let server = app.world().resource::<AssetServer>().clone();
    let handles: Vec<(String, Handle<NekoMaidUI>)> = files
        .iter()
        .map(|f| (f.clone(), server.load(f.clone())))
        .collect();
    let trees: Vec<Entity> = handles
        .iter()
        .map(|(_, h)| app.world_mut().spawn(NekoUITree::new(h.clone())).id())
        .collect();

    let start = Instant::now();
    loop {
        app.update();
        let states: Vec<_> = handles
            .iter()
            .map(|(f, h)| (f, server.get_load_state(h.id())))
            .collect();
        for (f, s) in &states {
            if let Some(LoadState::Failed(e)) = s {
                panic!("{f} failed to load: {e}");
            }
        }
        if states
            .iter()
            .all(|(_, s)| matches!(s, Some(LoadState::Loaded)))
        {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "timed out loading assets"
        );
        std::thread::sleep(Duration::from_millis(5));
    }

    for _ in 0..3 {
        app.update();
    }
    for (tree, (f, _)) in trees.iter().zip(&handles) {
        let t = app.world().get::<NekoUITree>(*tree).unwrap();
        assert!(t.is_loaded(), "{f} did not build");
    }
}
