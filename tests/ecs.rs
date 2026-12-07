//! Headless tests that run NekoMaid inside a Bevy app.

use std::collections::HashSet;

use bevy::asset::{AssetEvent, AssetPlugin};
use bevy::camera::visibility::RenderLayers;
use bevy::camera::{CameraProjection, ComputedCameraValues, RenderTarget, RenderTargetInfo};
use bevy::ecs::message::Messages;
use bevy::image::TRANSPARENT_IMAGE_HANDLE;
use bevy::input::{
    ButtonState,
    keyboard::{Key, KeyboardInput},
};
use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;
use neko_maid::NekoFocus;
use neko_maid::prelude::*;

fn app() -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default(), NekoMaidPlugin));
    // Normally added by `TextPlugin`; needed by UIs that set `font`.
    app.init_asset::<Font>();
    app.init_resource::<ButtonInput<MouseButton>>();
    app
}

/// Puts the pointer over an element, or over nothing. The headless app has
/// no layout, so this sets what Bevy's pointer handling would. See
/// `tests/pointer.rs` for tests with real layout.
fn point_at(app: &mut App, target: Option<Entity>) {
    let mut q = app.world_mut().query::<(
        Entity,
        &mut RelativeCursorPosition,
        &mut InheritedVisibility,
    )>();
    for (e, mut c, mut v) in q.iter_mut(app.world_mut()) {
        c.cursor_over = Some(e) == target;
        // Normally computed by the visibility systems.
        *v = InheritedVisibility::VISIBLE;
    }
    app.update();
}

/// Presses or releases the left mouse button.
fn mouse(app: &mut App, down: bool) {
    let mut m = app.world_mut().resource_mut::<ButtonInput<MouseButton>>();
    if down {
        m.press(MouseButton::Left);
    } else {
        m.release(MouseButton::Left);
    }
    app.update();
    app.world_mut()
        .resource_mut::<ButtonInput<MouseButton>>()
        .clear();
}

/// The only element of a widget with a `$value`, such as a text input.
fn value_widget(app: &mut App, tree: Entity) -> Entity {
    let mut q = app.world_mut().query::<(Entity, &NekoElement)>();
    let t = app.world().get::<NekoUITree>(tree).unwrap();
    let found: Vec<Entity> = q
        .iter(app.world())
        .filter(|(_, el)| t.element_value(el).is_some())
        .map(|(e, _)| e)
        .collect();
    assert_eq!(found.len(), 1);
    found[0]
}

/// The only element without text, such as a button without a label.
fn textless(app: &mut App) -> Entity {
    let mut q = app
        .world_mut()
        .query_filtered::<Entity, (With<NekoElement>, Without<Text>)>();
    q.single(app.world()).unwrap()
}

fn spawn(app: &mut App, src: &str) -> Entity {
    let asset = NekoMaidUI::from_source(src).expect("compile");
    let handle = app
        .world_mut()
        .resource_mut::<Assets<NekoMaidUI>>()
        .add(asset);
    let tree = app.world_mut().spawn(NekoUITree::new(handle)).id();
    app.update();
    tree
}

/// Collects the texts of all `Text` entities below `root`, depth first.
fn texts(app: &mut App, root: Entity) -> Vec<String> {
    fn walk(world: &World, e: Entity, out: &mut Vec<String>) {
        if let Some(t) = world.get::<Text>(e) {
            out.push(t.0.clone());
        }
        if let Some(children) = world.get::<Children>(e) {
            for c in children.iter() {
                walk(world, c, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(app.world(), root, &mut out);
    out
}

fn find_text(app: &mut App, text: &str) -> Entity {
    let mut q = app.world_mut().query::<(Entity, &Text)>();
    q.iter(app.world())
        .find(|(_, t)| t.0 == text)
        .map(|(e, _)| e)
        .expect("text entity")
}

fn set_var(app: &mut App, tree: Entity, name: &str, v: impl Into<Value>) {
    app.world_mut()
        .get_mut::<NekoUITree>(tree)
        .unwrap()
        .set_var(name, v);
    app.update();
}

#[test]
fn renders_and_updates_text() {
    let mut app = app();
    let tree = spawn(
        &mut app,
        r#"
var name = "World";
var scale = 1;
layout div {
  background-color: red;
  width: 100px;
  height: 75%;
  with p {
    local fs = 12px * $scale;
    font-size: $fs;
    text: "Hello, " + $name + "!";
  }
}
"#,
    );
    assert_eq!(texts(&mut app, tree), vec!["Hello, World!"]);

    let p = find_text(&mut app, "Hello, World!");
    let div = app.world().get::<ChildOf>(p).unwrap().parent();
    let node = app.world().get::<Node>(div).unwrap();
    assert_eq!(node.width, Val::Px(100.0));
    assert_eq!(node.height, Val::Percent(75.0));
    assert_eq!(
        app.world().get::<BackgroundColor>(div).unwrap().0,
        Color::from(bevy::color::palettes::css::RED)
    );
    assert_eq!(
        app.world().get::<TextFont>(p).unwrap().font_size,
        FontSize::Px(12.0)
    );

    set_var(&mut app, tree, "name", "Neko");
    set_var(&mut app, tree, "scale", 2);
    assert_eq!(texts(&mut app, tree), vec!["Hello, Neko!"]);
    assert_eq!(
        app.world().get::<TextFont>(p).unwrap().font_size,
        FontSize::Px(24.0)
    );
}

#[test]
fn loops_keep_order() {
    let mut app = app();
    let tree = spawn(
        &mut app,
        r#"
var items = ["b"];
var show-header = false;
layout div {
  with p if $show-header { text: "header"; }
  with p for local i of $items { text: $i; }
  with p { text: "footer"; }
}
"#,
    );
    assert_eq!(texts(&mut app, tree), vec!["b", "footer"]);

    set_var(&mut app, tree, "items", Value::list(["a", "b", "c"]));
    assert_eq!(texts(&mut app, tree), vec!["a", "b", "c", "footer"]);

    set_var(&mut app, tree, "show-header", true);
    assert_eq!(
        texts(&mut app, tree),
        vec!["header", "a", "b", "c", "footer"]
    );

    set_var(&mut app, tree, "items", Value::list(["z"]));
    assert_eq!(texts(&mut app, tree), vec!["header", "z", "footer"]);

    // Despawned entities are gone.
    let mut q = app.world_mut().query::<&Text>();
    assert_eq!(q.iter(app.world()).count(), 3);
}

#[test]
fn buttons_emit_events() {
    let mut app = app();
    let tree = spawn(
        &mut app,
        r#"
style button +hover { background-color: #808080; }
layout button {
  on down { emit "button pressed"; }
  on click { emit "clicked"; }
  with p { text: "Click me"; }
}
layout p {
  text: "waiting";
  on event local e if $e == "clicked" { text: "done"; }
}
"#,
    );
    let button = textless(&mut app);
    point_at(&mut app, Some(button));
    assert_eq!(
        app.world().get::<BackgroundColor>(button).unwrap().0,
        Srgba::hex("808080").unwrap().into()
    );

    mouse(&mut app, true);
    mouse(&mut app, false);

    let events: Vec<NekoEvent> = app
        .world_mut()
        .resource_mut::<Messages<NekoEvent>>()
        .drain()
        .collect();
    let values: Vec<Value> = events.iter().map(|e| e.value.clone()).collect();
    assert_eq!(
        values,
        vec![Value::from("button pressed"), Value::from("clicked")]
    );
    assert_eq!(events[0].tree, tree);
    assert_eq!(events[0].element, Some(button));
    assert_eq!(texts(&mut app, tree), vec!["Click me", "done"]);
}

#[test]
fn engine_events_and_disabled_buttons() {
    let mut app = app();
    let tree = spawn(
        &mut app,
        r#"
var locked = true;
layout button { disabled: $locked; on down { emit "x"; } }
layout p {
  text: "-";
  on event local e { text: "got " + $e; }
}
"#,
    );
    app.world_mut()
        .get_mut::<NekoUITree>(tree)
        .unwrap()
        .emit(42);
    app.update();
    assert_eq!(texts(&mut app, tree), vec!["got 42"]);

    let button = textless(&mut app);
    point_at(&mut app, Some(button));
    mouse(&mut app, true);
    assert_eq!(app.world().resource::<Messages<NekoEvent>>().len(), 0);
}

#[test]
fn hot_reload_keeps_variables() {
    let mut app = app();
    let asset = NekoMaidUI::from_source("var name = \"a\"; layout p { text: $name; }").unwrap();
    let handle = app
        .world_mut()
        .resource_mut::<Assets<NekoMaidUI>>()
        .add(asset);
    let tree = app
        .world_mut()
        .spawn(NekoUITree::new(handle.clone()).with_var("name", "engine"))
        .id();
    app.update();
    assert_eq!(texts(&mut app, tree), vec!["engine"]);

    let new =
        NekoMaidUI::from_source("var name = \"b\"; layout p { text: \"<\" + $name + \">\"; }")
            .unwrap();
    app.world_mut()
        .resource_mut::<Assets<NekoMaidUI>>()
        .insert(handle.id(), new)
        .unwrap();
    app.update();
    app.update();
    assert_eq!(texts(&mut app, tree), vec!["<engine>"]);
    let mut q = app.world_mut().query::<&Text>();
    assert_eq!(q.iter(app.world()).count(), 1);
}

#[test]
fn hot_reload_keeps_focus_for_a_named_text_input() {
    let mut app = app();
    let source = r#"
var open = false;
layout div {
  with text-input if $open {
    id callsign;
    value: "A";
    on focus { emit "focused"; }
  }
}
"#;
    let tree = spawn(&mut app, source);
    set_var(&mut app, tree, "open", true);
    let input = value_widget(&mut app, tree);
    point_at(&mut app, Some(input));
    mouse(&mut app, true);
    assert_eq!(app.world().resource::<NekoFocus>().entity, Some(input));
    assert_eq!(app.world().resource::<Messages<NekoEvent>>().len(), 1);
    app.world_mut()
        .resource_mut::<Messages<NekoEvent>>()
        .clear();

    let asset_id = app.world().get::<NekoUITree>(tree).unwrap().asset().id();
    let new_source = source.replace("id callsign;", "id callsign; width: 120px;");
    app.world_mut()
        .resource_mut::<Assets<NekoMaidUI>>()
        .insert(asset_id, NekoMaidUI::from_source(&new_source).unwrap())
        .unwrap();
    // Deliver the reload and a key press in the same update.
    app.world_mut()
        .write_message(AssetEvent::Modified { id: asset_id });
    app.world_mut().write_message(KeyboardInput {
        key_code: KeyCode::KeyB,
        logical_key: Key::Character("B".into()),
        state: ButtonState::Pressed,
        text: Some("B".into()),
        repeat: false,
        window: Entity::PLACEHOLDER,
    });
    app.update();
    let replacement = app.world().resource::<NekoFocus>().entity.unwrap();
    assert_ne!(replacement, input);
    assert!(app.world().get::<NekoElement>(input).is_none());
    assert_eq!(texts(&mut app, tree), vec!["AB|"]);
    assert!(app.world().resource::<Messages<NekoEvent>>().is_empty());

    let disabled = source.replace("id callsign;", "id callsign; disabled: true;");
    app.world_mut()
        .resource_mut::<Assets<NekoMaidUI>>()
        .insert(asset_id, NekoMaidUI::from_source(&disabled).unwrap())
        .unwrap();
    app.update();
    app.update();
    assert_eq!(app.world().resource::<NekoFocus>().entity, None);
    assert_eq!(texts(&mut app, tree), vec!["AB"]);
}

#[test]
fn widgets_and_outputs_render() {
    let mut app = app();
    let tree = spawn(
        &mut app,
        r#"
def card {
  input title = "Card";
  layout div {
    with p { text: $title; }
    with div { output body; }
  }
}
layout card {
  title: "Stats";
  with p in body { text: "HP: 10"; }
}
"#,
    );
    assert_eq!(texts(&mut app, tree), vec!["Stats", "HP: 10"]);
}

#[test]
fn text_inputs_and_sliders_spawn_parts() {
    let mut app = app();
    let tree = spawn(
        &mut app,
        r#"
layout text-input { placeholder: "Name..."; }
layout slider { min: 0; max: 10; value: 5; }
"#,
    );
    assert_eq!(texts(&mut app, tree), vec!["Name..."]);
}

#[test]
fn animations_rotate_elements() {
    let mut app = app();
    spawn(
        &mut app,
        r#"
animation spin { time: 0.25s; loop: true; keyframes { 0 { rotation: 0; } 1 { rotation: 360; } } }
layout div { on load { play spin; } }
"#,
    );
    let mut q = app
        .world_mut()
        .query_filtered::<&UiTransform, With<NekoElement>>();
    let first = q.single(app.world()).unwrap().rotation;
    std::thread::sleep(std::time::Duration::from_millis(20));
    app.update();
    let second = q.single(app.world()).unwrap().rotation;
    assert_ne!(first, second);
}

#[test]
fn engine_cannot_set_top_level_locals() {
    let mut app = app();
    let tree = spawn(
        &mut app,
        "var score = 1; local double = 2 * $score; layout p { text: $double; }",
    );
    set_var(&mut app, tree, "double", 100);
    assert_eq!(texts(&mut app, tree), vec!["2"]);
    set_var(&mut app, tree, "score", 4);
    assert_eq!(texts(&mut app, tree), vec!["8"]);
    let t = app.world().get::<NekoUITree>(tree).unwrap();
    assert_eq!(t.get_var("double"), Some(&Value::Number(8.0)));
}

#[test]
fn world_tree_inserts_tree_and_follows_target() {
    let mut app = app();
    let asset =
        NekoMaidUI::from_source("var name = \"x\"; layout p { text: $name; }").expect("compile");
    let handle = app
        .world_mut()
        .resource_mut::<Assets<NekoMaidUI>>()
        .add(asset);
    let target = app.world_mut().spawn(Transform::default()).id();
    let tree = app
        .world_mut()
        .spawn(
            Neko3dUITree::new(handle)
                .following(target)
                .with_var("name", "Goblin"),
        )
        .id();
    app.update();
    app.update();

    // The UI runs like a screen space tree.
    assert!(app.world().get::<NekoUITree>(tree).unwrap().is_loaded());
    assert_eq!(texts(&mut app, tree), vec!["Goblin".to_string()]);

    // The root is sized to its content instead of filling the screen.
    let node = app.world().get::<Node>(tree).unwrap();
    assert_eq!(node.position_type, PositionType::Absolute);
    assert_eq!(node.width, Val::Auto);

    // Without a camera, there is nowhere to draw it.
    assert_eq!(
        app.world().get::<Visibility>(tree),
        Some(&Visibility::Hidden)
    );

    // The tree goes away with its target.
    app.world_mut().despawn(target);
    app.update();
    assert!(app.world().get_entity(tree).is_err());
}

#[test]
fn image_elements_bind_independent_3d_views_in_a_loop() {
    let mut app = app();
    app.init_asset::<Image>();
    let tree = spawn(
        &mut app,
        r#"
var previews = [];
layout div {
  with img for local preview of $previews { src: $preview; }
}
"#,
    );
    let image_sources = |world: &World| {
        let list = world.get::<Children>(tree).unwrap()[0];
        world
            .get::<Children>(list)
            .unwrap()
            .iter()
            .map(|entity| world.get::<ImageNode>(entity).unwrap().image.clone())
            .collect::<Vec<_>>()
    };
    let mut handles = Vec::new();
    for layer in 1..=65 {
        let world = app.world_mut();
        let view = Neko3dView::new(
            &mut world.resource_mut::<Assets<Image>>(),
            UVec2::ONE,
            layer,
        );
        let camera = world.spawn(view.camera());
        let camera_layers = camera.get::<RenderLayers>().unwrap();
        assert_eq!(camera_layers, &view.layers());
        assert_eq!(camera_layers.iter().collect::<Vec<_>>(), [layer]);
        assert!(!camera_layers.intersects(&RenderLayers::default()));
        assert_eq!(
            camera.get::<RenderTarget>().unwrap().as_image(),
            Some(&view.image())
        );
        handles.push(view.image());
    }
    assert_eq!(
        handles.iter().map(Handle::id).collect::<HashSet<_>>().len(),
        65
    );
    set_var(&mut app, tree, "previews", handles.clone());
    assert_eq!(image_sources(app.world()), handles);

    let path: Handle<Image> = app.world().resource::<AssetServer>().load("preview.png");
    set_var(
        &mut app,
        tree,
        "previews",
        vec![
            Value::from("preview.png"),
            Value::Null,
            Value::from(handles[64].clone()),
        ],
    );
    assert_eq!(
        image_sources(app.world()),
        [path, TRANSPARENT_IMAGE_HANDLE, handles[64].clone()]
    );
}

#[test]
fn world_trees_ignore_offscreen_view_cameras_by_default() {
    let mut app = app();
    app.init_asset::<Image>();
    let view = Neko3dView::new(
        &mut app.world_mut().resource_mut::<Assets<Image>>(),
        UVec2::splat(128),
        1,
    );
    let world = app.world_mut();
    let transform = Transform::from_xyz(0.0, 0.0, 5.0);
    let preview = world.spawn((view.camera(), transform)).id();
    let computed = ComputedCameraValues {
        clip_from_view: PerspectiveProjection::default().get_clip_from_view(),
        target_info: Some(RenderTargetInfo {
            physical_size: UVec2::splat(128),
            scale_factor: 1.0,
        }),
        ..default()
    };
    world.get_mut::<Camera>(preview).unwrap().computed = computed.clone();
    let implicit = world.spawn(Neko3dUITree::new(Handle::default())).id();
    let explicit = world
        .spawn(Neko3dUITree::new(Handle::default()).with_camera(preview))
        .id();
    app.update();
    assert_eq!(
        app.world().get::<Visibility>(implicit),
        Some(&Visibility::Hidden)
    );
    assert_eq!(
        app.world().get::<Visibility>(explicit),
        Some(&Visibility::Inherited)
    );

    app.world_mut().spawn((
        Camera3d::default(),
        Camera {
            order: -2,
            computed,
            ..default()
        },
        transform,
    ));
    app.update();
    assert_eq!(
        app.world().get::<Visibility>(implicit),
        Some(&Visibility::Inherited)
    );
}

/// An app whose clock advances by exactly `step` seconds per update.
fn stepped_app(step: f32) -> App {
    let mut app = app();
    app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
        std::time::Duration::from_secs_f32(step),
    ));
    app
}

#[test]
fn inherited_opacity_fades_children() {
    let mut app = app();
    spawn(
        &mut app,
        r#"
layout div {
  opacity: 0.5 inherit;
  with p { text: "faded"; color: white; }
  with p { text: "own"; color: white; opacity: 1; }
}
"#,
    );
    let faded = find_text(&mut app, "faded");
    let own = find_text(&mut app, "own");
    let alpha = |app: &App, e| app.world().get::<TextColor>(e).unwrap().0.alpha();
    assert_eq!(alpha(&app, faded), 0.5);
    assert_eq!(alpha(&app, own), 1.0);
}

#[test]
fn target_widths_render_through_animations() {
    let mut app = stepped_app(0.25);
    let tree = spawn(
        &mut app,
        r#"
var w = 10px;
animation settle { time: 1s; keyframes { 0 { width: current; } 1 { width: target; } } }
layout div {
  width: $w target;
  on target-changed(width) { play settle; }
}
"#,
    );
    let mut q = app.world_mut().query_filtered::<&Node, With<NekoElement>>();
    let width = |app: &mut App, q: &mut QueryState<&Node, With<NekoElement>>| {
        q.single(app.world()).unwrap().width
    };
    assert_eq!(width(&mut app, &mut q), Val::Px(10.0));

    // `set_var` runs one update, which starts the animation.
    set_var(&mut app, tree, "w", Value::Pixels(50.0));
    assert_eq!(width(&mut app, &mut q), Val::Px(10.0));
    app.update();
    app.update();
    assert_eq!(width(&mut app, &mut q), Val::Px(30.0));
    app.update();
    app.update();
    assert_eq!(width(&mut app, &mut q), Val::Px(50.0));
}

#[test]
fn world_ui_trail_holds_then_slides() {
    let src = std::fs::read_to_string("assets/world_ui.neko_ui").unwrap();
    let mut app = stepped_app(0.1);
    let tree = spawn(&mut app, &src);
    for (k, v) in [("max-hp", 80.0), ("hp", 80.0)] {
        set_var(&mut app, tree, k, v);
    }
    set_var(&mut app, tree, "shown", true);

    // The trail bar is the one with the trail color.
    let trail_color = Color::srgb_u8(0xf0, 0xc0, 0x50).to_srgba();
    let mut q = app
        .world_mut()
        .query_filtered::<(&Node, &BackgroundColor), With<NekoElement>>();
    let mut trail_width = |app: &mut App| {
        let widths: Vec<Val> = q
            .iter(app.world())
            .filter(|(_, c)| {
                let c = c.0.to_srgba();
                (c.red - trail_color.red).abs() < 0.01
                    && (c.green - trail_color.green).abs() < 0.01
                    && (c.blue - trail_color.blue).abs() < 0.01
            })
            .map(|(n, _)| n.width)
            .collect();
        assert_eq!(widths.len(), 1, "one trail bar");
        match widths[0] {
            Val::Percent(p) => p,
            other => panic!("{other:?}"),
        }
    };
    assert!((trail_width(&mut app) - 100.0).abs() < 0.01);

    // A hit: the trail holds for 40% of 0.8s, then slides to the new value.
    set_var(&mut app, tree, "hp", 60.0);
    app.update();
    app.update();
    assert!((trail_width(&mut app) - 100.0).abs() < 0.01);
    for _ in 0..6 {
        app.update();
    }
    assert!((trail_width(&mut app) - 75.0).abs() < 0.01);
}

#[test]
fn world_ui_hp_text_counts() {
    let src = std::fs::read_to_string("assets/world_ui.neko_ui").unwrap();
    let mut app = stepped_app(0.1);
    let tree = spawn(&mut app, &src);
    for (k, v) in [("max-hp", 80.0), ("hp", 80.0)] {
        set_var(&mut app, tree, k, v);
    }
    let hp_text = |app: &mut App| {
        texts(app, tree)
            .into_iter()
            .find(|t| t.ends_with(" / 80"))
            .expect("hp text")
    };
    assert_eq!(hp_text(&mut app), "80 / 80");

    // The text counts down over 0.6s instead of jumping.
    set_var(&mut app, tree, "hp", 60.0);
    app.update();
    let mid = hp_text(&mut app);
    let n: f64 = mid.split(' ').next().unwrap().parse().unwrap();
    assert!(n > 60.0 && n < 80.0, "{mid}");
    for _ in 0..6 {
        app.update();
    }
    assert_eq!(hp_text(&mut app), "60 / 80");
}

/// Loads an example UI, with its single import inlined.
fn example_source(file: &str, import: &str) -> String {
    let main = std::fs::read_to_string(format!("assets/{file}.neko_ui")).unwrap();
    let imported = std::fs::read_to_string(format!("assets/{import}.neko_ui")).unwrap();
    let mut main = main.replace(&format!("import \"{import}\";"), "");
    // Built-in widgets, which have no layouts to leave out.
    let mut builtins = String::new();
    for name in neko_maid::asset::BUILTIN_WIDGETS {
        let line = format!("import \"neko://{name}\";");
        if main.contains(&line) {
            main = main.replace(&line, "");
            builtins += &std::fs::read_to_string(format!("src/widgets/{name}.neko_ui")).unwrap();
        }
    }
    format!("{builtins}\n{imported}\n{main}")
}

#[test]
fn locale_example_translates_everything() {
    let mut app = app();
    let tree = spawn(&mut app, &example_source("locale", "locale_strings"));
    let entry = |pairs: &[(&str, Value)]| Value::dict(pairs.iter().cloned());
    set_var(&mut app, tree, "username", "Neko");
    set_var(&mut app, tree, "formal", true);
    for e in [
        entry(&[
            ("key", "welcome".into()),
            ("name", "Neko".into()),
            ("formal", true.into()),
        ]),
        entry(&[
            ("key", "found".into()),
            ("name", "".into()),
            ("count", 1.into()),
        ]),
        entry(&[("key", "mail".into()), ("count", 0.into())]),
        entry(&[("key", "quest".into()), ("quest", 1.into())]),
    ] {
        app.world_mut()
            .get_mut::<NekoUITree>(tree)
            .unwrap()
            .push_var("log", e);
        app.update();
    }
    let log = |app: &mut App| -> Vec<String> {
        let t = texts(app, tree);
        let start = t
            .iter()
            .position(|s| s == "Events" || s == "Ereignisse")
            .unwrap();
        t[start + 1..].to_vec()
    };
    assert_eq!(
        log(&mut app),
        vec![
            "Quest complete: Find the Lost Cat!",
            "No new messages.",
            "Traveler found a single coin.",
            "Welcome back, Neko. It is an honor to see you again.",
        ]
    );

    // Changing the language translates the events logged earlier too.
    set_var(&mut app, tree, "lang", "Deutsch");
    assert_eq!(
        log(&mut app),
        vec![
            "Quest abgeschlossen: Die verlorene Katze finden!",
            "Keine neuen Nachrichten.",
            "Reisender hat eine einzige Münze gefunden.",
            "Willkommen zurück, Neko. Es ist mir eine Ehre, Sie wiederzusehen.",
        ]
    );
}

#[test]
fn compile_args_switch_programs() {
    let mut app = app();
    let tree = spawn(
        &mut app,
        r#"
arg theme of ["light", "dark"];
var name = "nobody";
def badge if @theme == "light" { layout p { text: "light " + $name; } }
def badge if @theme == "dark" { layout p { text: "DARK " + $name; } }
layout badge;
"#,
    );
    fn tree_mut(app: &mut App, tree: Entity) -> Mut<'_, NekoUITree> {
        app.world_mut().get_mut::<NekoUITree>(tree).unwrap()
    }
    tree_mut(&mut app, tree).set_var("name", "Neko");
    app.update();
    assert_eq!(texts(&mut app, tree), vec!["light Neko"]);

    // Switching rebuilds from the other compiled program, keeping variables.
    tree_mut(&mut app, tree).set_arg("theme", "dark");
    app.update();
    app.update();
    assert_eq!(texts(&mut app, tree), vec!["DARK Neko"]);
    assert_eq!(
        tree_mut(&mut app, tree).arg("theme"),
        Some(&Value::from("dark"))
    );

    // A value the UI does not allow keeps the current program.
    tree_mut(&mut app, tree).set_arg("theme", "sepia");
    app.update();
    app.update();
    assert_eq!(texts(&mut app, tree), vec!["DARK Neko"]);
    assert_eq!(
        tree_mut(&mut app, tree).arg("theme"),
        Some(&Value::from("dark"))
    );
}

#[test]
fn named_elements_survive_arg_switches() {
    let mut app = app();
    let tree = spawn(
        &mut app,
        r#"
arg theme of ["light", "dark"];
style slider { width: if @theme == "light" then 100px else 200px; }
layout div {
  with slider { id volume; min: 0; max: 1; value: 0.5; }
  with slider { min: 0; max: 1; value: 0.5; }
}
"#,
    );
    let values = |app: &mut App| {
        let mut q = app.world_mut().query::<(Entity, &NekoElement)>();
        let elements: Vec<_> = q.iter(app.world()).map(|(e, el)| (e, *el)).collect();
        let tree = app.world().get::<NekoUITree>(tree).unwrap();
        let mut out: Vec<Value> = elements
            .iter()
            .filter_map(|(_, el)| tree.element_value(el).cloned())
            .collect();
        out.sort_by(|a, b| a.as_f64().partial_cmp(&b.as_f64()).unwrap());
        out
    };
    // Both sliders are moved by the user.
    {
        let mut q = app.world_mut().query::<&NekoElement>();
        let els: Vec<NekoElement> = q.iter(app.world()).copied().collect();
        let mut t = app.world_mut().get_mut::<NekoUITree>(tree).unwrap();
        for el in els {
            t.set_element_value(&el, 0.9);
        }
    }
    app.update();
    assert_eq!(
        values(&mut app),
        vec![Value::Number(0.9), Value::Number(0.9)]
    );

    app.world_mut()
        .get_mut::<NekoUITree>(tree)
        .unwrap()
        .set_arg("theme", "dark");
    app.update();
    app.update();
    // Only the named slider kept its value.
    assert_eq!(
        values(&mut app),
        vec![Value::Number(0.5), Value::Number(0.9)]
    );
}

#[test]
fn tree_roots_do_not_block_picking() {
    use bevy::picking::Pickable;

    let mut app = app();
    let tree = spawn(&mut app, "layout div { width: 10px; }");
    let plate = app
        .world_mut()
        .spawn(Neko3dUITree::new(Handle::default()))
        .id();
    app.update();
    for root in [tree, plate] {
        let pickable = app.world().get::<Pickable>(root).expect("pickable");
        assert!(!pickable.should_block_lower && !pickable.is_hoverable);
    }
}

fn press_key(app: &mut App, key: Key, text: Option<&str>) {
    app.world_mut().write_message(KeyboardInput {
        key_code: KeyCode::Unidentified(bevy::input::keyboard::NativeKeyCode::Unidentified),
        logical_key: key,
        state: ButtonState::Pressed,
        text: text.map(Into::into),
        repeat: false,
        window: Entity::PLACEHOLDER,
    });
    app.update();
}

#[test]
fn multiline_text_inputs_take_new_lines() {
    let mut app = app();
    app.init_resource::<ButtonInput<KeyCode>>();
    let tree = spawn(
        &mut app,
        r#"
layout text-input {
  multiline: true;
  on submit { emit $value; }
}
"#,
    );
    let input = value_widget(&mut app, tree);
    point_at(&mut app, Some(input));
    mouse(&mut app, true);

    press_key(&mut app, Key::Character("a".into()), Some("a"));
    press_key(&mut app, Key::Enter, None);
    press_key(&mut app, Key::Character("b".into()), Some("b"));
    assert_eq!(texts(&mut app, tree), vec!["a\nb|"]);
    assert!(app.world().resource::<Messages<NekoEvent>>().is_empty());

    let mut q = app.world_mut().query::<(&Text, &TextLayout)>();
    let (_, layout) = q.single(app.world()).unwrap();
    assert_eq!(layout.linebreak, LineBreak::WordBoundary);

    // Ctrl+Enter submits.
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::ControlLeft);
    press_key(&mut app, Key::Enter, None);
    let events: Vec<Value> = app
        .world_mut()
        .resource_mut::<Messages<NekoEvent>>()
        .drain()
        .map(|e| e.value)
        .collect();
    assert_eq!(events, vec![Value::from("a\nb")]);
    assert_eq!(texts(&mut app, tree), vec!["a\nb|"]);
}

#[test]
fn single_line_text_inputs_submit_on_enter() {
    let mut app = app();
    let tree = spawn(
        &mut app,
        r#"layout text-input { on submit { emit $value; } }"#,
    );
    let input = value_widget(&mut app, tree);
    point_at(&mut app, Some(input));
    mouse(&mut app, true);
    press_key(&mut app, Key::Character("a".into()), Some("a"));
    press_key(&mut app, Key::Enter, None);
    assert_eq!(texts(&mut app, tree), vec!["a|"]);
    assert_eq!(app.world().resource::<Messages<NekoEvent>>().len(), 1);
    let mut q = app.world_mut().query::<(&Text, &TextLayout)>();
    let (_, layout) = q.single(app.world()).unwrap();
    assert_eq!(layout.linebreak, LineBreak::NoWrap);
}

/// Spawns a scroll pane whose layout is faked, as the headless app has no
/// layout system. Returns the pane.
fn scroll_pane(app: &mut App, drag: bool) -> Entity {
    spawn(
        app,
        &format!(
            "layout div {{ overflow-y: scroll; drag-scroll: {drag}; with div {{ height: 500px; }} }}"
        ),
    );
    let pane = app
        .world_mut()
        .query::<(Entity, &Node)>()
        .iter(app.world())
        .find(|(_, n)| n.overflow.y == OverflowAxis::Scroll)
        .map(|(e, _)| e)
        .unwrap();
    app.update();
    let mut computed = app.world_mut().get_mut::<ComputedNode>(pane).unwrap();
    computed.size = Vec2::new(100.0, 100.0);
    computed.content_size = Vec2::new(100.0, 500.0);
    computed.inverse_scale_factor = 1.0;
    set_cursor(app, pane, Vec2::ZERO);
    pane
}

fn set_cursor(app: &mut App, pane: Entity, normalized: Vec2) {
    *app.world_mut()
        .get_mut::<bevy::ui::RelativeCursorPosition>(pane)
        .expect("scroll panes track the cursor") = bevy::ui::RelativeCursorPosition {
        cursor_over: true,
        normalized: Some(normalized),
    };
    // Normally computed by the visibility systems.
    *app.world_mut()
        .get_mut::<InheritedVisibility>(pane)
        .unwrap() = InheritedVisibility::VISIBLE;
}

fn scroll_y(app: &App, pane: Entity) -> f32 {
    app.world().get::<ScrollPosition>(pane).unwrap().y
}

#[test]
fn mouse_wheel_scrolls_panes() {
    use bevy::input::mouse::{MouseScrollUnit, MouseWheel};
    let mut app = app();
    let pane = scroll_pane(&mut app, false);
    let wheel = |app: &mut App, y: f32| {
        app.world_mut().write_message(MouseWheel {
            unit: MouseScrollUnit::Pixel,
            x: 0.0,
            y,
            window: Entity::PLACEHOLDER,
            phase: bevy::input::touch::TouchPhase::Moved,
        });
        app.update();
    };
    wheel(&mut app, -150.0);
    assert_eq!(scroll_y(&app, pane), 150.0);
    // Stops at the end of the content.
    wheel(&mut app, -1000.0);
    assert_eq!(scroll_y(&app, pane), 400.0);
    wheel(&mut app, 1000.0);
    assert_eq!(scroll_y(&app, pane), 0.0);
}

#[test]
fn drag_scrolling_is_opt_in() {
    for drag in [false, true] {
        let mut app = app();
        app.init_resource::<ButtonInput<MouseButton>>();
        let pane = scroll_pane(&mut app, drag);
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .press(MouseButton::Left);
        app.update();
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .clear();
        // Drag up by half the pane, which scrolls down by 50px.
        set_cursor(&mut app, pane, Vec2::new(0.0, -0.5));
        app.update();
        let expected = if drag { 50.0 } else { 0.0 };
        assert_eq!(scroll_y(&app, pane), expected, "drag-scroll: {drag}");
    }
}

#[test]
fn globals_changed_by_set_survive_hot_reload() {
    let mut app = app();
    let source = r#"
var clicks = 0;
layout button {
  on click { set clicks = $clicks + 1; }
  with p { text: $clicks; }
}
"#;
    let tree = spawn(&mut app, source);
    let button = app
        .world_mut()
        .query_filtered::<Entity, (With<NekoElement>, Without<Text>)>()
        .single(app.world())
        .unwrap();
    for _ in 0..2 {
        point_at(&mut app, Some(button));
        mouse(&mut app, true);
        mouse(&mut app, false);
    }
    assert_eq!(texts(&mut app, tree), vec!["2"]);

    let asset_id = app.world().get::<NekoUITree>(tree).unwrap().asset().id();
    let edited = source.replace(
        "with p { text: $clicks; }",
        "with p { text: \"x\" + $clicks; }",
    );
    app.world_mut()
        .resource_mut::<Assets<NekoMaidUI>>()
        .insert(asset_id, NekoMaidUI::from_source(&edited).unwrap())
        .unwrap();
    app.world_mut()
        .write_message(AssetEvent::Modified { id: asset_id });
    app.update();
    app.update();
    assert_eq!(texts(&mut app, tree), vec!["x2"]);
    assert_eq!(
        app.world()
            .get::<NekoUITree>(tree)
            .unwrap()
            .get_var("clicks"),
        Some(&Value::from(2))
    );
}

/// Changing only a color must not mark the element's `Node` as changed, or
/// Bevy would lay out the whole UI again every frame that a color animates.
#[test]
fn color_changes_do_not_touch_the_layout() {
    let mut app = app();
    let tree = spawn(
        &mut app,
        r#"
var c = #ff0000;
var w = 10px;
layout div { width: $w; background-color: $c; }
"#,
    );
    let mut q = app
        .world_mut()
        .query_filtered::<Entity, (With<NekoElement>, With<BackgroundColor>)>();
    let div = q.single(app.world()).unwrap();
    let node_tick = |app: &App| {
        app.world()
            .entity(div)
            .get_ref::<Node>()
            .unwrap()
            .last_changed()
    };

    let before = node_tick(&app);
    set_var(&mut app, tree, "c", Color::srgb(0.0, 0.0, 1.0));
    assert_eq!(
        app.world().get::<BackgroundColor>(div).unwrap().0,
        Color::srgb(0.0, 0.0, 1.0)
    );
    assert_eq!(node_tick(&app), before, "a color change touched the Node");

    set_var(&mut app, tree, "w", Val::Px(20.0));
    assert_eq!(app.world().get::<Node>(div).unwrap().width, Val::Px(20.0));
    assert_ne!(
        node_tick(&app),
        before,
        "a width change did not touch the Node"
    );
}
