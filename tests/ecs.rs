//! Headless tests that run NekoMaid inside a Bevy app.

use bevy::asset::{AssetEvent, AssetPlugin};
use bevy::ecs::message::Messages;
use bevy::input::{
    ButtonState,
    gamepad::GamepadButtonStateChangedEvent,
    keyboard::{Key, KeyboardInput},
};
use bevy::prelude::*;
use bevy::ui::UiGlobalTransform;
use neko_maid::NekoFocus;
use neko_maid::prelude::*;

fn app() -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default(), NekoMaidPlugin));
    // Normally added by `TextPlugin`; needed by UIs that set `font`.
    app.init_asset::<Font>();
    app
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
    assert_eq!(app.world().get::<TextFont>(p).unwrap().font_size, 12.0);

    set_var(&mut app, tree, "name", "Neko");
    set_var(&mut app, tree, "scale", 2);
    assert_eq!(texts(&mut app, tree), vec!["Hello, Neko!"]);
    assert_eq!(app.world().get::<TextFont>(p).unwrap().font_size, 24.0);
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
  emit "button pressed" on down;
  emit "clicked" on click;
  emit "submitted" on submit;
  with p { text: "Click me"; }
}
layout p {
  text: "waiting";
  on event local e if $e == "clicked" { text: "done"; }
}
"#,
    );
    let mut q = app.world_mut().query_filtered::<Entity, With<Button>>();
    let button = q.single(app.world()).unwrap();

    *app.world_mut().get_mut::<Interaction>(button).unwrap() = Interaction::Hovered;
    app.update();
    assert_eq!(
        app.world().get::<BackgroundColor>(button).unwrap().0,
        Srgba::hex("808080").unwrap().into()
    );

    *app.world_mut().get_mut::<Interaction>(button).unwrap() = Interaction::Pressed;
    app.update();
    *app.world_mut().get_mut::<Interaction>(button).unwrap() = Interaction::Hovered;
    app.update();

    let events: Vec<NekoEvent> = app
        .world_mut()
        .resource_mut::<Messages<NekoEvent>>()
        .drain()
        .collect();
    let values: Vec<Value> = events.iter().map(|e| e.value.clone()).collect();
    assert_eq!(
        values,
        vec![
            Value::from("button pressed"),
            Value::from("clicked"),
            Value::from("submitted"),
        ]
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
layout button { disabled: $locked; emit "x" on down; }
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

    let mut q = app.world_mut().query_filtered::<Entity, With<Button>>();
    let button = q.single(app.world()).unwrap();
    *app.world_mut().get_mut::<Interaction>(button).unwrap() = Interaction::Pressed;
    app.update();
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
    emit "focused" on focus;
  }
}
"#;
    let tree = spawn(&mut app, source);
    set_var(&mut app, tree, "open", true);
    let input = app
        .world_mut()
        .query_filtered::<Entity, With<Button>>()
        .single(app.world())
        .unwrap();
    *app.world_mut().get_mut::<Interaction>(input).unwrap() = Interaction::Pressed;
    app.update();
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

fn key(app: &mut App, code: KeyCode, logical: Key, state: ButtonState, repeat: bool) {
    let text = match &logical {
        Key::Character(text) => Some(text.clone()),
        _ => None,
    };
    app.world_mut().write_message(KeyboardInput {
        key_code: code,
        logical_key: logical,
        state,
        text,
        repeat,
        window: Entity::PLACEHOLDER,
    });
}

fn press(app: &mut App, code: KeyCode, logical: Key) {
    key(app, code, logical, ButtonState::Pressed, false);
    app.update();
}

fn widget(app: &mut App, label: &str) -> Entity {
    let text = find_text(app, label);
    app.world().get::<ChildOf>(text).unwrap().parent()
}

fn focused(app: &App) -> Option<Entity> {
    app.world().resource::<NekoFocus>().entity
}

fn take_event_values(app: &mut App) -> Vec<Value> {
    app.world_mut()
        .resource_mut::<Messages<NekoEvent>>()
        .drain()
        .map(|event| event.value)
        .collect()
}

#[test]
fn keyboard_navigation_uses_current_tab_order_and_submits_buttons() {
    let mut app = app();
    let tree = spawn(
        &mut app,
        r#"
var show = true;
style button +focused { background-color: blue; }
layout div {
  with button { with p { text: "First"; } }
  with button { disabled: true; with p { text: "Disabled"; } }
  with div { visibility: hidden; with button { with p { text: "Hidden"; } } }
  with div { display: none; with button { with p { text: "Collapsed"; } } }
  with button if $show {
    emit "submit" on submit;
    emit "click" on click;
    with p { text: "Middle"; }
  }
  with button { with p { text: "Last"; } }
}
"#,
    );
    let first = widget(&mut app, "First");
    let middle = widget(&mut app, "Middle");
    let last = widget(&mut app, "Last");
    press(&mut app, KeyCode::Tab, Key::Tab);
    assert_eq!(focused(&app), None);

    app.world_mut().insert_resource(NekoNavigation { tree });
    press(&mut app, KeyCode::Tab, Key::Tab);
    assert_eq!(focused(&app), Some(first));
    press(&mut app, KeyCode::Tab, Key::Tab);
    assert_eq!(focused(&app), Some(middle));
    assert_eq!(
        app.world().get::<BackgroundColor>(middle).unwrap().0,
        Color::from(bevy::color::palettes::css::BLUE)
    );
    key(
        &mut app,
        KeyCode::Enter,
        Key::Enter,
        ButtonState::Pressed,
        false,
    );
    key(
        &mut app,
        KeyCode::Enter,
        Key::Enter,
        ButtonState::Pressed,
        true,
    );
    app.update();
    assert_eq!(take_event_values(&mut app), vec![Value::from("submit")]);

    // Modifier press and release may both arrive before the next update.
    key(
        &mut app,
        KeyCode::ShiftLeft,
        Key::Shift,
        ButtonState::Pressed,
        false,
    );
    key(
        &mut app,
        KeyCode::Tab,
        Key::Tab,
        ButtonState::Pressed,
        false,
    );
    key(
        &mut app,
        KeyCode::ShiftLeft,
        Key::Shift,
        ButtonState::Released,
        false,
    );
    app.update();
    assert_eq!(focused(&app), Some(first));
    press(&mut app, KeyCode::Tab, Key::Tab);
    assert_eq!(focused(&app), Some(middle));
    set_var(&mut app, tree, "show", false);
    assert_eq!(focused(&app), Some(last));
    press(&mut app, KeyCode::Tab, Key::Tab);
    assert_eq!(focused(&app), Some(first));

    app.world_mut().remove_resource::<NekoNavigation>();
    app.update();
    assert_eq!(focused(&app), None);
}

#[test]
fn navigation_restores_named_focus_and_falls_back_for_unnamed_widgets() {
    let mut app = app();
    let tree = spawn(
        &mut app,
        r#"
layout button { with p { text: "A"; } }
layout button { id retained; with p { text: "B"; } }
"#,
    );
    app.world_mut().insert_resource(NekoNavigation { tree });
    press(&mut app, KeyCode::Tab, Key::Tab);
    press(&mut app, KeyCode::Tab, Key::Tab);
    let b = widget(&mut app, "B");
    assert_eq!(focused(&app), Some(b));

    let asset = app.world().get::<NekoUITree>(tree).unwrap().asset().id();
    let reload = |app: &mut App, source| {
        app.world_mut()
            .resource_mut::<Assets<NekoMaidUI>>()
            .insert(asset, NekoMaidUI::from_source(source).unwrap())
            .unwrap();
        app.update();
        app.update();
    };
    reload(
        &mut app,
        r#"
layout button { id retained; with p { text: "B moved"; } }
layout button { with p { text: "A"; } }
"#,
    );
    let replacement = widget(&mut app, "B moved");
    assert_ne!(replacement, b);
    assert_eq!(focused(&app), Some(replacement));
    press(&mut app, KeyCode::Tab, Key::Tab);
    let a = widget(&mut app, "A");
    assert_eq!(focused(&app), Some(a));

    reload(
        &mut app,
        r#"
layout button { with p { text: "First"; } }
layout button { with p { text: "Next at previous slot"; } }
"#,
    );
    let next = widget(&mut app, "Next at previous slot");
    assert_eq!(focused(&app), Some(next));
    reload(&mut app, "layout div;");
    assert_eq!(focused(&app), None);
    press(&mut app, KeyCode::Tab, Key::Tab);
    assert_eq!(focused(&app), None);
}

#[test]
fn directional_input_uses_layout_and_gamepad_confirm_submits() {
    let mut app = app();
    let tree = spawn(
        &mut app,
        r#"
layout button { with p { text: "Top left"; } }
layout button {
  with p { text: "Top right"; }
  emit "confirm" on submit;
  emit "mouse" on click;
}
layout button { with p { text: "Bottom left"; } }
layout button { with p { text: "Bottom right"; } }
"#,
    );
    let top_left = widget(&mut app, "Top left");
    let top_right = widget(&mut app, "Top right");
    let bottom_left = widget(&mut app, "Bottom left");
    let bottom_right = widget(&mut app, "Bottom right");
    for (entity, position) in [
        (top_left, Vec2::new(20.0, 20.0)),
        (top_right, Vec2::new(120.0, 20.0)),
        (bottom_left, Vec2::new(20.0, 80.0)),
        (bottom_right, Vec2::new(120.0, 80.0)),
    ] {
        app.world_mut().entity_mut(entity).insert((
            ComputedNode {
                size: Vec2::splat(20.0),
                ..default()
            },
            UiGlobalTransform::from(bevy::math::Affine2::from_translation(position)),
        ));
    }
    app.world_mut().insert_resource(NekoNavigation { tree });
    press(&mut app, KeyCode::Tab, Key::Tab);
    // A remapped key should navigate according to its logical meaning.
    press(&mut app, KeyCode::NumpadEnter, Key::ArrowDown);
    assert_eq!(focused(&app), Some(bottom_left));

    let gamepad = app.world_mut().spawn_empty().id();
    for (button, expected) in [
        (GamepadButton::DPadRight, bottom_right),
        (GamepadButton::DPadUp, top_right),
        (GamepadButton::South, top_right),
    ] {
        app.world_mut()
            .write_message(GamepadButtonStateChangedEvent::new(
                gamepad,
                button,
                ButtonState::Pressed,
            ));
        app.update();
        assert_eq!(focused(&app), Some(expected));
    }
    assert_eq!(take_event_values(&mut app), vec![Value::from("confirm")]);
}

#[test]
fn keyboard_navigation_edits_controls_in_event_order() {
    let mut app = app();
    let tree = spawn(
        &mut app,
        r#"
layout slider {
  value: 0.5;
  step: 0.1;
  emit $value on changed;
}
layout checkbox { emit $value on changed; }
layout text-input { emit $value on submit; }
"#,
    );
    app.world_mut().insert_resource(NekoNavigation { tree });
    for (code, logical) in [
        (KeyCode::Tab, Key::Tab),
        (KeyCode::ArrowRight, Key::ArrowRight),
        (KeyCode::Tab, Key::Tab),
        (KeyCode::Space, Key::Character(" ".into())),
        (KeyCode::Tab, Key::Tab),
        (KeyCode::KeyA, Key::Character("A".into())),
        (KeyCode::Space, Key::Character(" ".into())),
        (KeyCode::KeyB, Key::Character("B".into())),
        (KeyCode::Enter, Key::Enter),
    ] {
        key(&mut app, code, logical, ButtonState::Pressed, false);
    }
    app.update();
    assert_eq!(
        take_event_values(&mut app),
        vec![Value::from(0.6), Value::from(true), Value::from("A B")]
    );
    assert_eq!(texts(&mut app, tree), vec!["A B|"]);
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
    let main = main.replace(&format!("import \"{import}\";"), "");
    format!("{imported}\n{main}")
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
