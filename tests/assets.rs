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
    // Normally added by `TextPlugin`; needed by examples that set `font`.
    app.init_asset::<Font>();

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

#[test]
fn themes_example_switches_themes() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default(), NekoMaidPlugin));
    app.init_asset::<Font>();
    // Each update moves the clock on by half a second, so the themes'
    // entrance animations finish within a couple of updates.
    app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
        Duration::from_millis(500),
    ));
    let server = app.world().resource::<AssetServer>().clone();
    let handle: Handle<NekoMaidUI> = server.load("themes.neko_ui");
    let tree = app.world_mut().spawn(NekoUITree::new(handle.clone())).id();

    let start = Instant::now();
    while !app.world().get::<NekoUITree>(tree).unwrap().is_loaded() {
        app.update();
        if let Some(LoadState::Failed(e)) = server.get_load_state(handle.id()) {
            panic!("themes.neko_ui failed to load: {e}");
        }
        assert!(start.elapsed() < Duration::from_secs(20), "timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
    for _ in 0..3 {
        app.update();
    }

    // The "Quit" button's border color and its label's font.
    let quit_background = |app: &mut App| {
        let mut q = app.world_mut().query::<(&Text, &ChildOf)>();
        let parent = q
            .iter(app.world())
            .find(|(t, _)| t.0 == "Quit")
            .map(|(_, c)| c.parent())
            .expect("Quit button");
        let border = app.world().get::<BorderColor>(parent).unwrap().top;
        let font = {
            let mut q = app.world_mut().query::<(&Text, &TextFont)>();
            q.iter(app.world())
                .find(|(t, _)| t.0 == "Quit")
                .map(|(_, f)| f.font.clone())
                .unwrap()
        };
        (border, font)
    };

    let set = |app: &mut App, theme: &str| {
        let mut t = app.world_mut().get_mut::<NekoUITree>(tree).unwrap();
        t.set_arg("theme", theme);
        for _ in 0..4 {
            app.update();
        }
    };

    let arcade = quit_background(&mut app);
    set(&mut app, "parchment");
    let parchment = quit_background(&mut app);
    set(&mut app, "glass");
    let glass = quit_background(&mut app);
    set(&mut app, "arcade");
    let arcade_again = quit_background(&mut app);

    // Each theme draws the same button differently, with its own font, and
    // switching back restores the first look exactly.
    assert_ne!(arcade, parchment);
    assert_ne!(parchment, glass);
    assert_ne!(arcade.1, parchment.1);
    assert_ne!(parchment.1, glass.1);
    assert_eq!(arcade, arcade_again);
}

#[test]
fn builtin_tooltips_show_on_hover() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default(), NekoMaidPlugin));
    app.init_asset::<Font>();
    let server = app.world().resource::<AssetServer>().clone();
    let tree = app
        .world_mut()
        .spawn(NekoUITree::new(server.load("widgets.neko_ui")))
        .id();
    let start = Instant::now();
    while !app.world().get::<NekoUITree>(tree).unwrap().is_loaded() {
        assert!(start.elapsed() < Duration::from_secs(20), "timed out");
        app.update();
        std::thread::sleep(Duration::from_millis(5));
    }
    app.update();

    let tip_text = app
        .world_mut()
        .query::<(Entity, &Text)>()
        .iter(app.world())
        .find(|(_, t)| t.0 == "Starts the bar over.")
        .map(|(e, _)| e)
        .expect("tooltip text");
    let tip = app.world().get::<ChildOf>(tip_text).unwrap().parent();
    let button = app.world().get::<ChildOf>(tip).unwrap().parent();
    assert_eq!(
        app.world().get::<Visibility>(tip),
        Some(&Visibility::Hidden)
    );

    *app.world_mut().get_mut::<Interaction>(button).unwrap() = Interaction::Hovered;
    app.update();
    assert_eq!(
        app.world().get::<Visibility>(tip),
        Some(&Visibility::Visible)
    );

    *app.world_mut().get_mut::<Interaction>(button).unwrap() = Interaction::None;
    app.update();
    assert_eq!(
        app.world().get::<Visibility>(tip),
        Some(&Visibility::Hidden)
    );
}
