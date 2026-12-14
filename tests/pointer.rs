//! Runs Bevy's real UI layout and pointer handling headlessly, to test how
//! the pointer reaches nested and overlapping elements.

use bevy::ecs::message::Messages;
use bevy::input::ButtonState;
use bevy::input::mouse::MouseButtonInput;
use bevy::math::DVec2;
use bevy::prelude::*;
use bevy::window::{PrimaryWindow, WindowResolution};
use neko_maid::UnderPointer;
use neko_maid::prelude::*;

fn app() -> App {
    app_sized(800, 600)
}

fn app_sized(width: u32, height: u32) -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::input::InputPlugin,
        bevy::window::WindowPlugin {
            primary_window: Some(Window {
                resolution: WindowResolution::new(width, height).with_scale_factor_override(1.0),
                ..default()
            }),
            exit_condition: bevy::window::ExitCondition::DontExit,
            close_when_requested: false,
            ..default()
        },
        AssetPlugin::default(),
        bevy::camera::CameraPlugin,
        bevy::picking::DefaultPickingPlugins,
        bevy::text::TextPlugin,
        bevy::ui::UiPlugin,
        NekoMaidPlugin,
    ));
    // Normally added by the render plugins.
    app.init_asset::<Image>();
    app.init_asset::<Mesh>();
    app.init_asset::<bevy::mesh::skinning::SkinnedMeshInverseBindposes>();
    app.init_asset::<TextureAtlasLayout>();
    app.init_asset::<bevy::shader::Shader>();
    app.world_mut().spawn(Camera2d);
    app
}

/// Spawns a UI and lays it out.
fn spawn(app: &mut App, src: &str) {
    let asset = NekoMaidUI::from_source(src).expect("compile");
    let handle = app
        .world_mut()
        .resource_mut::<Assets<NekoMaidUI>>()
        .add(asset);
    app.world_mut().spawn(NekoUITree::new(handle));
    for _ in 0..3 {
        app.update();
    }
}

fn window(app: &mut App) -> Entity {
    app.world_mut()
        .query_filtered::<Entity, With<PrimaryWindow>>()
        .single(app.world())
        .unwrap()
}

/// Moves the pointer, and returns the events sent meanwhile.
fn move_to(app: &mut App, x: f64, y: f64) -> Vec<String> {
    let w = window(app);
    app.world_mut()
        .get_mut::<Window>(w)
        .unwrap()
        .set_physical_cursor_position(Some(DVec2::new(x, y)));
    step(app)
}

/// Presses or releases the left mouse button, and returns the events sent
/// meanwhile.
fn mouse(app: &mut App, state: ButtonState) -> Vec<String> {
    let window = window(app);
    app.world_mut().write_message(MouseButtonInput {
        button: MouseButton::Left,
        state,
        window,
    });
    step(app)
}

fn click(app: &mut App) -> Vec<String> {
    let mut ev = mouse(app, ButtonState::Pressed);
    ev.extend(mouse(app, ButtonState::Released));
    ev
}

/// Runs two updates: the pointer is seen by Bevy in the first, and the
/// classes it changes are drawn in the second.
fn step(app: &mut App) -> Vec<String> {
    let mut ev = Vec::new();
    for _ in 0..2 {
        app.update();
        ev.extend(
            app.world_mut()
                .resource_mut::<Messages<NekoEvent>>()
                .drain()
                .map(|e| e.value.to_display_string()),
        );
    }
    ev
}

fn sorted(mut v: Vec<String>) -> Vec<String> {
    v.sort();
    v
}

/// The background color of the node with the given width, in pixels.
fn background(app: &mut App, width: f32) -> Color {
    app.world_mut()
        .query::<(&Node, &BackgroundColor)>()
        .iter(app.world())
        .find(|(n, _)| n.width == Val::Px(width))
        .map(|(_, b)| b.0)
        .unwrap()
}

const RED: Color = Color::srgb(1.0, 0.0, 0.0);

const NESTED: &str = r#"
style div +hover { background-color: red; }
layout div {
  position: absolute;
  left: 0px;
  top: 0px;
  width: 200px;
  height: 200px;
  on hover { emit "div hover"; }
  on leave { emit "div leave"; }
  on click { emit "div click"; }

  with button {
    width: 100px;
    height: 100px;
    on hover { emit "button hover"; }
    on leave { emit "button leave"; }
    on click { emit "button click"; }
  }
}
"#;

#[test]
fn a_hoverable_div_does_not_block_its_button() {
    let mut app = app();
    spawn(&mut app, NESTED);

    // Over the button, which is inside of the div: both are hovered.
    let ev = move_to(&mut app, 50.0, 50.0);
    assert_eq!(sorted(ev), ["button hover", "div hover"]);
    assert_eq!(background(&mut app, 200.0), RED);

    // Clicking the button also clicks the div around it.
    let ev = click(&mut app);
    assert_eq!(sorted(ev), ["button click", "div click"]);

    // Off the button, still on the div.
    let ev = move_to(&mut app, 150.0, 150.0);
    assert_eq!(ev, ["button leave"]);
    assert_eq!(background(&mut app, 200.0), RED);
    assert_eq!(click(&mut app), ["div click"]);

    // Off both.
    let ev = move_to(&mut app, 400.0, 400.0);
    assert_eq!(ev, ["div leave"]);
    assert_ne!(background(&mut app, 200.0), RED);
}

#[test]
fn elements_drawn_on_top_hide_the_ones_below() {
    let mut app = app();
    spawn(
        &mut app,
        r#"
layout div {
  position: absolute;
  width: 200px;
  height: 200px;
  on hover { emit "below hover"; }
  on click { emit "below click"; }
}
// A sibling drawn over the first one.
layout div {
  position: absolute;
  width: 100px;
  height: 100px;
  on hover { emit "above hover"; }
  on click { emit "above click"; }
}
"#,
    );
    assert_eq!(move_to(&mut app, 50.0, 50.0), ["above hover"]);
    assert_eq!(click(&mut app), ["above click"]);
    assert_eq!(move_to(&mut app, 150.0, 150.0), ["below hover"]);
    assert_eq!(click(&mut app), ["below click"]);
}

#[test]
fn down_outside_counts_descendants_drawn_outside() {
    let mut app = app();
    spawn(
        &mut app,
        r#"
layout div {
  position: absolute;
  width: 100px;
  height: 100px;
  on down-outside { emit "outside"; }

  // Drawn below its parent, outside of its bounds.
  with button {
    position: absolute;
    top: 150px;
    width: 100px;
    height: 100px;
    on click { emit "option"; }
  }
}
"#,
    );
    move_to(&mut app, 50.0, 50.0);
    assert!(click(&mut app).is_empty());
    move_to(&mut app, 50.0, 200.0);
    assert_eq!(click(&mut app), ["option"]);
    move_to(&mut app, 400.0, 400.0);
    assert_eq!(click(&mut app), ["outside"]);
}

#[test]
fn dragging_a_scroll_pane_is_not_a_click() {
    let mut app = app();
    spawn(
        &mut app,
        r#"
layout div {
  position: absolute;
  width: 200px;
  height: 200px;
  flex-direction: column;
  overflow-y: scroll;
  drag-scroll: true;

  with button {
    width: 200px;
    height: 600px;
    flex-shrink: 0;
    on click { emit "click"; }
  }
}
"#,
    );
    move_to(&mut app, 100.0, 150.0);
    assert_eq!(click(&mut app), ["click"]);

    mouse(&mut app, ButtonState::Pressed);
    move_to(&mut app, 100.0, 50.0);
    let ev = mouse(&mut app, ButtonState::Released);
    assert!(ev.is_empty(), "{ev:?}");
    let scroll = app
        .world_mut()
        .query::<(&Node, &ScrollPosition)>()
        .iter(app.world())
        .find(|(n, _)| n.overflow.y == OverflowAxis::Scroll)
        .map(|(_, s)| s.y)
        .unwrap();
    assert_eq!(scroll, 100.0);
}

#[test]
fn nested_buttons_both_react() {
    let mut app = app();
    spawn(
        &mut app,
        r#"
layout button {
  position: absolute;
  width: 200px;
  height: 200px;
  on hover { emit "outer hover"; }
  on leave { emit "outer leave"; }
  on click { emit "outer click"; }
  with button {
    width: 100px;
    height: 100px;
    on hover { emit "inner hover"; }
    on leave { emit "inner leave"; }
    on click { emit "inner click"; }
  }
}
"#,
    );
    assert_eq!(move_to(&mut app, 150.0, 150.0), ["outer hover"]);
    assert_eq!(move_to(&mut app, 50.0, 50.0), ["inner hover"]);
    assert_eq!(sorted(click(&mut app)), ["inner click", "outer click"]);
    assert_eq!(move_to(&mut app, 150.0, 150.0), ["inner leave"]);
    assert_eq!(click(&mut app), ["outer click"]);
}

#[test]
fn overlays_block_buttons_below_them() {
    let mut app = app();
    spawn(
        &mut app,
        r#"
var backdrop = true;
layout button {
  position: absolute;
  width: 200px;
  height: 200px;
  on hover { emit "hover"; }
  on click { emit "click"; }
}
// A modal backdrop over the button.
layout div if $backdrop {
  position: absolute;
  width: 300px;
  height: 300px;
  background-color: #00000080;
}
// A transparent full screen layout, which lets the pointer through.
layout div {
  position: absolute;
  width: 100%;
  height: 100%;
}
"#,
    );
    assert!(move_to(&mut app, 50.0, 50.0).is_empty());
    assert!(click(&mut app).is_empty());

    let tree = app
        .world_mut()
        .query_filtered::<Entity, With<NekoUITree>>()
        .single(app.world())
        .unwrap();
    app.world_mut()
        .get_mut::<NekoUITree>(tree)
        .unwrap()
        .set_var("backdrop", false);
    assert_eq!(step(&mut app), ["hover"]);
    assert_eq!(click(&mut app), ["click"]);
}

/// Loads `assets/widgets.neko_ui`, which uses every built-in widget.
fn widgets_app() -> App {
    example_app("widgets.neko_ui")
}

/// Loads an example's UI file and waits for it to build.
fn example_app(file: &str) -> App {
    let mut app = app_sized(1600, 900);
    let server = app.world().resource::<AssetServer>().clone();
    // Without rendering, the camera does not know the window's size, so
    // percentages of the screen would be 0. Give the tree a parent instead.
    let screen = app
        .world_mut()
        .spawn(Node {
            width: Val::Px(1600.0),
            height: Val::Px(900.0),
            ..default()
        })
        .id();
    let tree = app
        .world_mut()
        .spawn((
            NekoUITree::new(server.load(file.to_string())),
            ChildOf(screen),
        ))
        .id();
    let start = std::time::Instant::now();
    while !app.world().get::<NekoUITree>(tree).unwrap().is_loaded() {
        assert!(start.elapsed().as_secs() < 20, "timed out");
        app.update();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    step(&mut app);
    app
}

fn has_text(app: &mut App, text: &str) -> bool {
    app.world_mut()
        .query::<&Text>()
        .iter(app.world())
        .any(|t| t.0 == text)
}

fn count_text(app: &mut App, text: &str) -> usize {
    app.world_mut()
        .query::<&Text>()
        .iter(app.world())
        .filter(|t| t.0 == text)
        .count()
}

/// Moves the pointer to the center of the only text with the given content.
fn point_at_text(app: &mut App, text: &str) -> Vec<String> {
    let found: Vec<Vec2> = app
        .world_mut()
        .query::<(&Text, &bevy::ui::UiGlobalTransform)>()
        .iter(app.world())
        .filter(|(t, _)| t.0 == text)
        .map(|(_, g)| g.translation)
        .collect();
    assert_eq!(found.len(), 1, "expected one text `{text}`");
    move_to(app, found[0].x as f64, found[0].y as f64)
}

/// Clicks the only text with the given content.
fn click_text(app: &mut App, text: &str) -> Vec<String> {
    let mut ev = point_at_text(app, text);
    ev.extend(click(app));
    ev
}

#[test]
fn builtin_tooltips_show_on_hover() {
    let mut app = widgets_app();
    let tip_text = app
        .world_mut()
        .query::<(Entity, &Text)>()
        .iter(app.world())
        .find(|(_, t)| t.0 == "Starts the bar over.")
        .map(|(e, _)| e)
        .expect("tooltip text");
    let tip = app.world().get::<ChildOf>(tip_text).unwrap().parent();
    assert_eq!(
        app.world().get::<Visibility>(tip),
        Some(&Visibility::Hidden)
    );

    point_at_text(&mut app, "Reset");
    assert_eq!(
        app.world().get::<Visibility>(tip),
        Some(&Visibility::Visible)
    );

    move_to(&mut app, 1.0, 1.0);
    assert_eq!(
        app.world().get::<Visibility>(tip),
        Some(&Visibility::Hidden)
    );
}

#[test]
fn builtin_tooltips_let_the_pointer_through() {
    let mut app = widgets_app();
    let tip_text = app
        .world_mut()
        .query::<(Entity, &Text)>()
        .iter(app.world())
        .find(|(_, t)| t.0 == "Starts the bar over.")
        .map(|(e, _)| e)
        .expect("tooltip text");
    let tip = app.world().get::<ChildOf>(tip_text).unwrap().parent();
    assert!(app.world().get::<NekoPointerTransparent>(tip).is_some());
    assert!(
        app.world()
            .get::<NekoPointerTransparent>(tip_text)
            .is_some()
    );
    assert!(
        app.world()
            .get::<bevy::ui::RelativeCursorPosition>(tip)
            .is_none()
    );

    // Hovering the button shows its tooltip.
    point_at_text(&mut app, "Reset");
    assert_eq!(
        app.world().get::<Visibility>(tip),
        Some(&Visibility::Visible)
    );

    // Moving onto the tooltip leaves the button, so the tooltip hides.
    point_at_text(&mut app, "Starts the bar over.");
    assert!(!app.world().resource::<UnderPointer>().contains(tip));
    assert_eq!(
        app.world().get::<Visibility>(tip),
        Some(&Visibility::Hidden)
    );

    // Pressing and releasing where the tooltip is does not click the button.
    let ev = click(&mut app);
    assert!(!ev.contains(&"reset".to_string()), "{ev:?}");

    // The button itself still works.
    assert!(click_text(&mut app, "Reset").contains(&"reset".to_string()));
}

#[test]
fn tooltip_like_children_with_pointer_events_none_do_not_click_their_parent() {
    let mut app = app();
    spawn(
        &mut app,
        r#"
style div +tip {
  visibility: hidden;
  pointer-events: none;
}
style * +hover {
  with div +tip { visibility: visible; }
}
layout button {
  position: absolute;
  left: 0px;
  top: 100px;
  width: 100px;
  height: 100px;
  on hover { emit "button hover"; }
  on leave { emit "button leave"; }
  on click { emit "button click"; }
  with div {
    class tip;
    position: absolute;
    bottom: 100%;
    width: 300px;
    height: 50px;
    background-color: black;
    with p { text: "tip"; }
  }
}
"#,
    );
    assert_eq!(move_to(&mut app, 50.0, 150.0), ["button hover"]);
    let tip = app
        .world_mut()
        .query::<(Entity, &Node)>()
        .iter(app.world())
        .find(|(_, n)| n.width == Val::Px(300.0))
        .map(|(e, _)| e)
        .unwrap();
    assert_eq!(
        app.world().get::<Visibility>(tip),
        Some(&Visibility::Visible)
    );

    // Over the tooltip, outside of the button.
    assert_eq!(move_to(&mut app, 250.0, 75.0), ["button leave"]);
    assert_eq!(
        app.world().get::<Visibility>(tip),
        Some(&Visibility::Hidden)
    );
    assert!(click(&mut app).is_empty());

    // Over the tooltip and inside of the button's column, but above it.
    assert!(move_to(&mut app, 50.0, 75.0).is_empty());
    assert!(click(&mut app).is_empty());
}

const OVERLAY: &str = r#"
var mode = "none";
layout button {
  position: absolute;
  width: 200px;
  height: 200px;
  on hover { emit "button hover"; }
  on click { emit "button click"; }
}
// A status pill drawn over the button.
layout div {
  position: absolute;
  width: 150px;
  height: 150px;
  background-color: #000000aa;
  pointer-events: $mode;
  on hover { emit "overlay hover"; }
  on click { emit "overlay click"; }
  with p { text: "Status"; }
  // A part of the overlay that catches the pointer again.
  with div {
    position: absolute;
    left: 100px;
    top: 100px;
    width: 40px;
    height: 40px;
    background-color: red;
    pointer-events: auto;
    on click { emit "catcher click"; }
  }
}
"#;

fn entity_with_width(app: &mut App, width: f32) -> Entity {
    app.world_mut()
        .query::<(Entity, &Node)>()
        .iter(app.world())
        .find(|(_, n)| n.width == Val::Px(width))
        .map(|(e, _)| e)
        .unwrap()
}

#[test]
fn pointer_events_none_lets_clicks_through() {
    let mut app = app();
    spawn(&mut app, OVERLAY);
    let button = entity_with_width(&mut app, 200.0);
    let overlay = entity_with_width(&mut app, 150.0);
    let catcher = entity_with_width(&mut app, 40.0);
    let text = app
        .world_mut()
        .query::<(Entity, &Text)>()
        .iter(app.world())
        .find(|(_, t)| t.0 == "Status")
        .map(|(e, _)| e)
        .unwrap();

    // The overlay and its text let the pointer through, the catcher does not.
    for e in [overlay, text] {
        assert!(app.world().get::<NekoPointerTransparent>(e).is_some());
        assert!(
            app.world()
                .get::<bevy::ui::RelativeCursorPosition>(e)
                .is_none()
        );
        assert_eq!(
            app.world().get::<bevy::picking::Pickable>(e),
            Some(&bevy::picking::Pickable::IGNORE)
        );
    }
    assert!(app.world().get::<NekoPointerTransparent>(catcher).is_none());
    assert!(
        app.world()
            .get::<bevy::ui::RelativeCursorPosition>(catcher)
            .is_some()
    );
    assert!(
        app.world()
            .get::<bevy::picking::Pickable>(catcher)
            .is_none()
    );

    // Over the overlay's text: the click reaches the button below.
    assert_eq!(move_to(&mut app, 10.0, 10.0), ["button hover"]);
    {
        let under = app.world().resource::<UnderPointer>();
        assert!(under.contains(button));
        assert!(!under.contains(overlay));
        assert!(!under.contains(text));
    }
    assert_eq!(click(&mut app), ["button click"]);

    // Over the catcher: it hides the button, and its transparent parent
    // still counts as under the pointer, as in CSS.
    let ev = move_to(&mut app, 120.0, 120.0);
    assert_eq!(sorted(ev), ["overlay hover"]);
    {
        let under = app.world().resource::<UnderPointer>();
        assert!(under.contains(catcher));
        assert!(!under.contains(button));
    }
    assert_eq!(sorted(click(&mut app)), ["catcher click", "overlay click"]);
}

#[test]
fn pointer_events_can_change_at_runtime() {
    let mut app = app();
    spawn(&mut app, OVERLAY);
    let overlay = entity_with_width(&mut app, 150.0);
    let text = app
        .world_mut()
        .query::<(Entity, &Text)>()
        .iter(app.world())
        .find(|(_, t)| t.0 == "Status")
        .map(|(e, _)| e)
        .unwrap();
    assert_eq!(move_to(&mut app, 10.0, 10.0), ["button hover"]);

    let tree = app
        .world_mut()
        .query_filtered::<Entity, With<NekoUITree>>()
        .single(app.world())
        .unwrap();
    app.world_mut()
        .get_mut::<NekoUITree>(tree)
        .unwrap()
        .set_var("mode", "auto");
    // The overlay blocks the button again.
    assert_eq!(step(&mut app), ["overlay hover"]);
    for e in [overlay, text] {
        assert!(app.world().get::<NekoPointerTransparent>(e).is_none());
        assert!(
            app.world()
                .get::<bevy::ui::RelativeCursorPosition>(e)
                .is_some()
        );
        assert!(app.world().get::<bevy::picking::Pickable>(e).is_none());
    }
    assert!(!app.world().resource::<UnderPointer>().is_empty());
    assert_eq!(click(&mut app), ["overlay click"]);

    app.world_mut()
        .get_mut::<NekoUITree>(tree)
        .unwrap()
        .set_var("mode", "none");
    step(&mut app);
    assert!(app.world().get::<NekoPointerTransparent>(text).is_some());
    assert_eq!(click(&mut app), ["button click"]);
}

#[test]
fn pointer_events_none_over_the_world_leaves_nothing_under_the_pointer() {
    let mut app = app();
    spawn(
        &mut app,
        r#"
layout div {
  position: absolute;
  width: 200px;
  height: 200px;
  background-color: black;
  pointer-events: none;
  on hover { emit "hover"; }
  with p { text: "Status"; }
}
"#,
    );
    assert!(move_to(&mut app, 10.0, 10.0).is_empty());
    assert!(app.world().resource::<UnderPointer>().is_empty());
    assert!(click(&mut app).is_empty());
}

#[test]
fn builtin_stateful_widgets_work() {
    let mut app = widgets_app();

    // Number spinner: 2, limited to 1..=8.
    assert!(has_text(&mut app, "2"));
    let mut ev = click_text(&mut app, "+");
    assert!(has_text(&mut app, "3"));
    ev.extend(click_text(&mut app, "-"));
    ev.extend(click_text(&mut app, "-"));
    ev.extend(click_text(&mut app, "-"));
    assert!(has_text(&mut app, "1"));
    assert_eq!(ev.len(), 3, "the limit does not emit: {ev:?}");

    // Selector.
    let ev = click_text(&mut app, "Hard!");
    assert_eq!(ev.len(), 1, "{ev:?}");
    assert!(
        ev[0].contains("difficulty") && ev[0].contains("hard"),
        "{ev:?}"
    );

    // Dropdown: closed until clicked.
    assert!(!has_text(&mut app, "2560x1440"));
    click_text(&mut app, "1920x1080 (recommended)");
    assert!(has_text(&mut app, "2560x1440"));
    let ev = click_text(&mut app, "2560x1440");
    assert!(
        ev[0].contains("resolution") && ev[0].contains("2560x1440"),
        "{ev:?}"
    );
    // Closed again, showing the choice.
    assert!(!has_text(&mut app, "1280x720"));
    assert!(has_text(&mut app, "2560x1440"));
    // Pressing anywhere else closes it without choosing.
    click_text(&mut app, "2560x1440");
    assert!(has_text(&mut app, "1280x720"));
    move_to(&mut app, 1.0, 1.0);
    assert!(click(&mut app).is_empty());
    assert!(!has_text(&mut app, "1280x720"));

    // Tree view: the first tree starts open, its branches closed.
    assert!(has_text(&mut app, "Weapons"));
    assert_eq!(count_text(&mut app, "Sword"), 0);
    click_text(&mut app, "Weapons");
    assert_eq!(count_text(&mut app, "Sword"), 1);
    click_text(&mut app, "Bow");
    assert!(has_text(&mut app, "Arrows x20"));
    let ev = click_text(&mut app, "Arrows x20");
    assert!(ev[0].contains("arrows"), "{ev:?}");
    click_text(&mut app, "Weapons");
    assert_eq!(count_text(&mut app, "Sword"), 0);
}

#[test]
fn named_scroll_panes_keep_their_position() {
    use bevy::input::mouse::{MouseScrollUnit, MouseWheel};
    let mut app = app();
    spawn(
        &mut app,
        r#"
var shown = true;
layout div if $shown {
  id pane;
  position: absolute;
  width: 200px;
  height: 200px;
  flex-direction: column;
  overflow-y: scroll;
  background-color: #222;
  with div { width: 200px; height: 600px; flex-shrink: 0; }
}
"#,
    );
    move_to(&mut app, 100.0, 100.0);
    let window = window(&mut app);
    app.world_mut().write_message(MouseWheel {
        unit: MouseScrollUnit::Pixel,
        x: 0.0,
        y: -150.0,
        window,
        phase: bevy::input::touch::TouchPhase::Moved,
    });
    step(&mut app);
    let scroll = |app: &mut App| {
        app.world_mut()
            .query::<(&Node, &ScrollPosition)>()
            .iter(app.world())
            .find(|(n, _)| n.overflow.y == OverflowAxis::Scroll)
            .map(|(_, s)| s.y)
    };
    assert_eq!(scroll(&mut app), Some(150.0));

    let tree = app
        .world_mut()
        .query_filtered::<Entity, With<NekoUITree>>()
        .single(app.world())
        .unwrap();
    for shown in [false, true] {
        app.world_mut()
            .get_mut::<NekoUITree>(tree)
            .unwrap()
            .set_var("shown", shown);
        step(&mut app);
    }
    assert_eq!(scroll(&mut app), Some(150.0));
}

#[test]
fn global_z_index_draws_and_hits_above_later_elements() {
    let mut app = app();
    spawn(
        &mut app,
        r#"
layout div {
  position: absolute;
  width: 100px;
  height: 100px;
  with button {
    position: absolute;
    top: 50px;
    width: 100px;
    height: 100px;
    global-z-index: 10;
    on click { emit "popup"; }
  }
}
// Comes later, so it would be drawn over the popup without global-z-index.
layout button {
  position: absolute;
  top: 100px;
  width: 100px;
  height: 100px;
  on click { emit "below"; }
}
"#,
    );
    move_to(&mut app, 50.0, 125.0);
    assert_eq!(click(&mut app), ["popup"]);
    move_to(&mut app, 50.0, 175.0);
    assert_eq!(click(&mut app), ["below"]);
}

/// The scroll position of the only element that scrolls vertically.
fn scroll_y(app: &mut App) -> f32 {
    app.world_mut()
        .query::<(&Node, &ScrollPosition)>()
        .iter(app.world())
        .find(|(n, _)| n.overflow.y == OverflowAxis::Scroll)
        .map(|(_, s)| s.y)
        .unwrap()
}

/// The center and size of the nodes with the given background color.
fn boxes_with(app: &mut App, color: Color) -> Vec<(Vec2, Vec2)> {
    app.world_mut()
        .query::<(
            &BackgroundColor,
            &ComputedNode,
            &bevy::ui::UiGlobalTransform,
            Option<&bevy::ui::CalculatedClip>,
        )>()
        .iter(app.world())
        .filter(|(b, ..)| b.0 == color)
        // Only what is drawn: nodes clipped away by their ancestors are not.
        .filter(|(_, n, g, clip)| {
            n.size != Vec2::ZERO && clip.is_none_or(|c| c.contains_point(g.translation))
        })
        .map(|(_, n, g, _)| (g.translation, n.size))
        .collect()
}

#[test]
fn scrollbars_show_and_move_the_scroll_position() {
    let mut app = app();
    spawn(
        &mut app,
        r#"
layout div {
  position: absolute;
  width: 200px;
  height: 200px;
  flex-direction: column;
  // Clipping sideways too, which Bevy's own scrollbar gutter would hide
  // the scrollbar in.
  overflow-x: clip;
  overflow-y: scroll;
  scrollbar-width: 10;
  scrollbar-color: #0000ff;
  scrollbar-thumb-color: #00ff00;
  with div { width: 100%; height: 800px; flex-shrink: 0; }
}
"#,
    );
    step(&mut app);
    let blue = Color::srgb(0.0, 0.0, 1.0);
    let green = Color::srgb(0.0, 1.0, 0.0);
    // The track fills the right edge, and the thumb is a quarter of it, as a
    // quarter of the content is visible.
    assert_eq!(
        boxes_with(&mut app, blue),
        [(Vec2::new(195.0, 100.0), Vec2::new(10.0, 200.0))]
    );
    assert_eq!(
        boxes_with(&mut app, green),
        [(Vec2::new(195.0, 25.0), Vec2::new(10.0, 50.0))]
    );

    // Dragging the thumb down by 30px scrolls by 30 / 150 of the 600px.
    move_to(&mut app, 195.0, 25.0);
    mouse(&mut app, ButtonState::Pressed);
    move_to(&mut app, 195.0, 55.0);
    assert!((scroll_y(&mut app) - 120.0).abs() < 0.01);
    mouse(&mut app, ButtonState::Released);
    step(&mut app);
    assert_eq!(boxes_with(&mut app, green)[0].0, Vec2::new(195.0, 55.0));

    // Pressing the track moves the thumb's center there.
    move_to(&mut app, 195.0, 125.0);
    click(&mut app);
    assert!((scroll_y(&mut app) - 400.0).abs() < 0.01);
    step(&mut app);
    assert_eq!(boxes_with(&mut app, green)[0].0, Vec2::new(195.0, 125.0));
}

#[test]
fn horizontal_scrollbars() {
    let mut app = app();
    spawn(
        &mut app,
        r#"
layout div {
  position: absolute;
  width: 200px;
  height: 100px;
  overflow-x: scroll;
  scrollbar-width: 10;
  scrollbar-thumb-color: #00ff00;
  with div { width: 400px; height: 50px; flex-shrink: 0; }
}
"#,
    );
    step(&mut app);
    let green = Color::srgb(0.0, 1.0, 0.0);
    // Half of the content is visible.
    assert_eq!(
        boxes_with(&mut app, green),
        [(Vec2::new(50.0, 95.0), Vec2::new(100.0, 10.0))]
    );
    move_to(&mut app, 50.0, 95.0);
    mouse(&mut app, ButtonState::Pressed);
    move_to(&mut app, 100.0, 95.0);
    mouse(&mut app, ButtonState::Released);
    step(&mut app);
    assert_eq!(
        boxes_with(&mut app, green),
        [(Vec2::new(100.0, 95.0), Vec2::new(100.0, 10.0))]
    );
}

#[test]
fn builtin_scroll_pane_scrolls_with_scrollbars() {
    use bevy::input::mouse::{MouseScrollUnit, MouseWheel};
    let mut app = widgets_app();
    let tree = app
        .world_mut()
        .query_filtered::<Entity, With<NekoUITree>>()
        .single(app.world())
        .unwrap();
    let log: Vec<Value> = (1..=30)
        .map(|i| Value::from(format!("Log line {i}")))
        .collect();
    app.world_mut()
        .get_mut::<NekoUITree>(tree)
        .unwrap()
        .set_var("log", log);
    step(&mut app);
    step(&mut app);
    // The log is longer than its pane, so its scrollbar shows.
    let thumb = Srgba::hex("ffffff66").unwrap().into();
    let thumbs = boxes_with(&mut app, thumb);
    assert!(!thumbs.is_empty());
    let before = thumbs[0].0;

    // It follows new lines, so it starts at the bottom. Scroll up.
    point_at_text(&mut app, "Log line 30");
    let window = window(&mut app);
    app.world_mut().write_message(MouseWheel {
        unit: MouseScrollUnit::Line,
        x: 0.0,
        y: 3.0,
        window,
        phase: bevy::input::touch::TouchPhase::Moved,
    });
    step(&mut app);
    let after = boxes_with(&mut app, thumb)[0].0;
    assert_eq!(after.x, before.x);
    assert!(after.y < before.y, "{before} -> {after}");
}

#[test]
fn locale_example_switches_language_with_the_dropdown() {
    let mut app = example_app("locale.neko_ui");
    assert!(has_text(&mut app, "Adventurer's Journal"));
    // The menu shows the current language, and opens on click.
    let ev = click_text(&mut app, "English");
    assert!(ev.is_empty());
    let ev = click_text(&mut app, "Deutsch");
    assert_eq!(ev.len(), 1, "{ev:?}");

    // What the example's Rust code does with the event.
    let tree = app
        .world_mut()
        .query_filtered::<Entity, With<NekoUITree>>()
        .single(app.world())
        .unwrap();
    app.world_mut()
        .get_mut::<NekoUITree>(tree)
        .unwrap()
        .set_var("lang", "Deutsch");
    step(&mut app);
    assert!(has_text(&mut app, "Tagebuch des Abenteurers"));
    // Closed, showing the new language.
    assert!(has_text(&mut app, "Deutsch"));
    assert!(!has_text(&mut app, "English"));
}

#[test]
fn scroll_follow_jumps_to_new_content() {
    use bevy::input::mouse::{MouseScrollUnit, MouseWheel};
    let mut app = app();
    spawn(
        &mut app,
        r#"
var lines = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
var edge = "bottom";
layout div {
  position: absolute;
  width: 200px;
  height: 100px;
  flex-direction: column;
  overflow-y: scroll;
  scroll-follow: $edge;
  with div for local l of $lines { height: 20px; flex-shrink: 0; }
}
"#,
    );
    step(&mut app);
    // Starts at the bottom: 200px of content in a 100px pane.
    assert_eq!(scroll_y(&mut app), 100.0);

    let tree = app
        .world_mut()
        .query_filtered::<Entity, With<NekoUITree>>()
        .single(app.world())
        .unwrap();
    let push = |app: &mut App| {
        app.world_mut()
            .get_mut::<NekoUITree>(tree)
            .unwrap()
            .push_var("lines", 0);
        step(app);
        step(app);
    };

    // Scrolled up by the user, then a line is added: back to the bottom.
    move_to(&mut app, 100.0, 50.0);
    let window = window(&mut app);
    app.world_mut().write_message(MouseWheel {
        unit: MouseScrollUnit::Pixel,
        x: 0.0,
        y: 60.0,
        window,
        phase: bevy::input::touch::TouchPhase::Moved,
    });
    step(&mut app);
    assert_eq!(scroll_y(&mut app), 40.0);
    push(&mut app);
    assert_eq!(scroll_y(&mut app), 120.0);

    // `top` goes back to the top instead.
    app.world_mut()
        .get_mut::<NekoUITree>(tree)
        .unwrap()
        .set_var("edge", "top");
    step(&mut app);
    push(&mut app);
    assert_eq!(scroll_y(&mut app), 0.0);

    // `false` stops following: the scroll position stays where it is.
    app.world_mut()
        .get_mut::<NekoUITree>(tree)
        .unwrap()
        .set_var("edge", false);
    step(&mut app);
    app.world_mut().write_message(MouseWheel {
        unit: MouseScrollUnit::Pixel,
        x: 0.0,
        y: -40.0,
        window,
        phase: bevy::input::touch::TouchPhase::Moved,
    });
    step(&mut app);
    assert_eq!(scroll_y(&mut app), 40.0);
    push(&mut app);
    assert_eq!(scroll_y(&mut app), 40.0);
}

#[test]
fn text_areas_scroll_to_the_line_being_typed() {
    use bevy::input::keyboard::{Key, KeyboardInput};
    let mut app = app();
    spawn(
        &mut app,
        r#"
layout div {
  position: absolute;
  width: 300px;
  height: 400px;
  flex-direction: column;
  with text-input { multiline: true; width: 200px; height: 100px; font-size: 16px; }
  with p { text: "below"; }
}
"#,
    );
    move_to(&mut app, 100.0, 50.0);
    click(&mut app);
    // No scrollbar while the text fits.
    let thumb = Color::srgba(1.0, 1.0, 1.0, 0.4);
    assert!(boxes_with(&mut app, thumb).is_empty());
    let window = window(&mut app);
    let press = |app: &mut App, key: Key, text: Option<&str>| {
        app.world_mut().write_message(KeyboardInput {
            key_code: KeyCode::KeyA,
            logical_key: key,
            state: ButtonState::Pressed,
            text: text.map(Into::into),
            repeat: false,
            window,
        });
        step(app);
    };
    // Many more lines than fit.
    for _ in 0..12 {
        press(&mut app, Key::Character("a".into()), Some("a"));
        press(&mut app, Key::Enter, None);
    }
    press(&mut app, Key::Character("z".into()), Some("z"));

    let (text, node, at, clip) = app
        .world_mut()
        .query::<(
            &Text,
            &ComputedNode,
            &bevy::ui::UiGlobalTransform,
            &bevy::ui::CalculatedClip,
        )>()
        .iter(app.world())
        .find(|(t, ..)| t.0.ends_with("z|"))
        .map(|(t, n, g, c)| {
            // The innermost clip, back in world space.
            let r = c.rects().and_then(|r| r.last()).expect("a clip rect");
            let to_world = r.world_to_clip_local.inverse();
            let clip = Rect::from_corners(
                to_world.transform_point2(r.rect.min),
                to_world.transform_point2(r.rect.max),
            );
            (t.0.clone(), n.size, g.translation, clip)
        })
        .expect("the text area's text, clipped");
    assert_eq!(text.lines().count(), 13);
    // The text is clipped to the text area, and scrolled so that its last
    // line, where the cursor is, is at the bottom of it.
    assert_eq!(clip, Rect::new(0.0, 0.0, 200.0, 100.0));
    assert!(node.y > 100.0);
    assert_eq!(at.y + node.y / 2.0, 100.0);

    // A scrollbar along the right edge, with its thumb at the bottom.
    step(&mut app);
    let thumbs = boxes_with(&mut app, thumb);
    assert_eq!(thumbs.len(), 1);
    let (center, size) = thumbs[0];
    assert_eq!(center.x, 197.0);
    assert_eq!(center.y + size.y / 2.0, 100.0);
}

#[test]
fn text_areas_stop_following_with_scroll_follow_false() {
    use bevy::input::keyboard::{Key, KeyboardInput};
    let mut app = app();
    spawn(
        &mut app,
        r#"
layout text-input {
  position: absolute;
  multiline: true;
  scroll-follow: false;
  width: 200px;
  height: 100px;
  font-size: 16px;
}
"#,
    );
    move_to(&mut app, 100.0, 50.0);
    click(&mut app);
    let window = window(&mut app);
    for key in (0..12).flat_map(|_| [Key::Character("a".into()), Key::Enter]) {
        let text = (key != Key::Enter).then(|| "a".into());
        app.world_mut().write_message(KeyboardInput {
            key_code: KeyCode::KeyA,
            logical_key: key,
            state: ButtonState::Pressed,
            text,
            repeat: false,
            window,
        });
        step(&mut app);
    }
    // Still scrolls, but stays at the top.
    assert_eq!(scroll_y(&mut app), 0.0);
}

#[test]
fn scroll_lock_follows_only_while_at_the_edge() {
    use bevy::input::mouse::{MouseScrollUnit, MouseWheel};
    let mut app = app();
    spawn(
        &mut app,
        r#"
var lines = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
layout div {
  position: absolute;
  width: 200px;
  height: 100px;
  flex-direction: column;
  overflow-y: scroll;
  scroll-lock: bottom;
  with div for local l of $lines { height: 20px; flex-shrink: 0; }
}
"#,
    );
    step(&mut app);
    assert_eq!(scroll_y(&mut app), 100.0);
    let tree = app
        .world_mut()
        .query_filtered::<Entity, With<NekoUITree>>()
        .single(app.world())
        .unwrap();
    let push = |app: &mut App| {
        app.world_mut()
            .get_mut::<NekoUITree>(tree)
            .unwrap()
            .push_var("lines", 0);
        step(app);
        step(app);
    };
    move_to(&mut app, 100.0, 50.0);
    let window = window(&mut app);
    let wheel = |app: &mut App, y: f32| {
        app.world_mut().write_message(MouseWheel {
            unit: MouseScrollUnit::Pixel,
            x: 0.0,
            y,
            window,
            phase: bevy::input::touch::TouchPhase::Moved,
        });
        step(app);
    };

    // At the bottom: new lines keep it there.
    push(&mut app);
    assert_eq!(scroll_y(&mut app), 120.0);

    // Scrolled up to read: new lines leave it there.
    wheel(&mut app, 60.0);
    assert_eq!(scroll_y(&mut app), 60.0);
    push(&mut app);
    assert_eq!(scroll_y(&mut app), 60.0);

    // Back at the bottom: locked again.
    wheel(&mut app, -1000.0);
    assert_eq!(scroll_y(&mut app), 140.0);
    push(&mut app);
    assert_eq!(scroll_y(&mut app), 160.0);
}

/// The center and size of the only text with the given content.
fn text_box(app: &mut App, text: &str) -> (Vec2, Vec2) {
    let found: Vec<(Vec2, Vec2)> = app
        .world_mut()
        .query::<(&Text, &ComputedNode, &bevy::ui::UiGlobalTransform)>()
        .iter(app.world())
        .filter(|(t, ..)| t.0 == text)
        .map(|(_, n, g)| (g.translation, n.size))
        .collect();
    assert_eq!(found.len(), 1, "expected one text `{text}`");
    found[0]
}

#[test]
fn tree_view_arrow_toggle() {
    let mut app = app();
    let builtin = std::fs::read_to_string("src/widgets/tree-view.neko_ui").unwrap();
    spawn(
        &mut app,
        &format!(
            r#"{builtin}
layout tree-view {{
  position: absolute;
  name: "tree";
  item: {{ label: "Root", children: [{{ label: "Leaf" }}] }};
  arrow-toggle: true;
}}
"#
        ),
    );
    // Pressing the line selects it, but does not open it.
    let ev = click_text(&mut app, "Root");
    assert_eq!(ev.len(), 1, "{ev:?}");
    assert!(!has_text(&mut app, "Leaf"));

    // Pressing the arrow, left of the label, opens it without selecting.
    let (at, size) = text_box(&mut app, "Root");
    let arrow = Vec2::new(at.x - size.x / 2.0 - 6.0 - 8.0, at.y);
    move_to(&mut app, arrow.x as f64, arrow.y as f64);
    let ev = click(&mut app);
    assert!(ev.is_empty(), "{ev:?}");
    assert!(has_text(&mut app, "Leaf"));

    // And closes it again.
    move_to(&mut app, arrow.x as f64, arrow.y as f64);
    click(&mut app);
    assert!(!has_text(&mut app, "Leaf"));
}
