use std::sync::Arc;

use pretty_assertions::assert_eq;

use super::arena::Id;
use super::*;
use crate::compile::compile;
use crate::compile::props::{self, InteractionKind, native_class};
use crate::lang::parse;

fn rt(src: &str) -> Runtime {
    let program = compile(&parse(src).expect("parse")).expect("compile");
    Runtime::new(Arc::new(program))
}

/// All elements in realized depth-first order.
fn elems(rt: &Runtime) -> Vec<Id> {
    fn walk(rt: &Runtime, items: &[FragItem], out: &mut Vec<Id>) {
        for i in items {
            match i {
                FragItem::Elem(e) => {
                    out.push(*e);
                    walk(rt, &rt.elems[*e].children, out);
                }
                FragItem::Frag(f) => walk(rt, &rt.frags[*f].items, out),
            }
        }
    }
    let mut out = Vec::new();
    walk(rt, &rt.root_children, &mut out);
    out
}

fn prop_id(rt: &Runtime, name: &str) -> PropId {
    PropId(
        rt.program
            .props
            .iter()
            .position(|p| &**p == name)
            .expect("prop") as u16,
    )
}

fn get(rt: &Runtime, e: Id, name: &str) -> Value {
    rt.resolve(e, prop_id(rt, name))
        .cloned()
        .unwrap_or_default()
}

/// The `text` of every element that has one.
fn texts(rt: &Runtime) -> Vec<String> {
    elems(rt)
        .into_iter()
        .filter_map(|e| rt.resolve(e, props::TEXT).map(Value::to_display_string))
        .collect()
}

fn set(rt: &mut Runtime, name: &str, v: impl Into<Value>) {
    let slot = rt.program.global_index[name];
    rt.set_global(slot, v.into());
    rt.update(0.0);
}

fn find_text(rt: &Runtime, text: &str) -> Id {
    elems(rt)
        .into_iter()
        .find(|e| {
            rt.resolve(*e, props::TEXT)
                .map(Value::to_display_string)
                .as_deref()
                == Some(text)
        })
        .expect("element with text")
}

#[test]
fn style_precedence() {
    let r = rt(r#"
style p { color: black; }
layout p { text: "A"; }
layout p { color: red; text: "B"; }
style p { color: green; }
layout p { text: "C"; }
"#);
    let e = elems(&r);
    // Styles apply regardless of order relative to layouts; later styles win.
    assert_eq!(get(&r, e[0], "color"), Value::from("green"));
    assert_eq!(get(&r, e[1], "color"), Value::from("red"));
    assert_eq!(get(&r, e[2], "color"), Value::from("green"));
}

#[test]
fn globals_propagate_through_locals() {
    let mut r = rt(r#"
var scale = 1.0;
var other = 0;
layout p {
  local fs = 12px * $scale;
  font-size: $fs;
}
layout p { text: "unrelated"; width: $other; }
"#);
    let e = elems(&r);
    assert_eq!(get(&r, e[0], "font-size"), Value::Pixels(12.0));
    r.take_dirty();

    set(&mut r, "scale", 2.0);
    assert_eq!(get(&r, e[0], "font-size"), Value::Pixels(24.0));
    let dirty = r.take_dirty();
    assert_eq!(dirty.len(), 1);
    assert_eq!(dirty[0].0, e[0]);
    assert_eq!(dirty[0].1.as_slice(), &[props::FONT_SIZE]);

    // Setting the same value does nothing.
    set(&mut r, "scale", 2.0);
    assert!(r.take_dirty().is_empty());
}

#[test]
fn widgets_inputs_and_forwarding() {
    let r = rt(r#"
def h1 {
  input text = "Header";
  local math = 1 + 2;
  layout p {
    font-size: 24px;
    color: black;
    text: $text + " " + $math;
  }
}
layout div {
  layout h1 { text: "My Header"; color: blue; margin: auto; }
  with h1;
}
"#);
    assert_eq!(texts(&r), vec!["My Header 3", "Header 3"]);
    let e = elems(&r);
    assert_eq!(get(&r, e[1], "color"), Value::from("blue"));
    assert_eq!(get(&r, e[1], "margin"), Value::from("auto"));
    assert_eq!(get(&r, e[1], "font-size"), Value::Pixels(24.0));
    assert_eq!(get(&r, e[2], "color"), Value::from("black"));
}

#[test]
fn nested_widget_forwarding() {
    let r = rt(r#"
def inner {
  input label = "inner";
  layout p { text: $label; }
}
def outer {
  input title = "outer";
  layout inner { label: $title + "!"; }
}
layout outer { title: "hi"; }
layout outer { label: "direct"; }
"#);
    // Forwarded fields reach inputs of nested widgets and take priority.
    assert_eq!(texts(&r), vec!["hi!", "direct"]);
}

#[test]
fn outputs() {
    let r = rt(r#"
def card {
  layout div {
    with div { with p { text: "["; } output head; with p { text: "]"; } }
    with div { output body; }
  }
}
def tagline { layout div { output; } }
layout card {
  with p in body { text: "body"; }
  with p in head { text: "head"; }
}
layout tagline { with p { text: "tag"; } }
"#);
    assert_eq!(texts(&r), vec!["[", "head", "]", "body", "tag"]);
}

#[test]
fn outputs_through_nested_widgets() {
    let r = rt(r#"
def centered { layout div { output; } }
def card {
  layout centered {
    with div {
      with div { output header; }
      output;
    }
  }
}
layout card {
  with p in header { text: "a"; }
  with p { text: "b"; }
}
"#);
    assert_eq!(texts(&r), vec!["a", "b"]);
    // centered div > div > (div > p a, p b)
    let e = elems(&r);
    assert_eq!(e.len(), 5);
    assert_eq!(r.elems[e[4]].parent, Some(e[1]));
    assert_eq!(r.elems[e[3]].parent, Some(e[2]));
}

#[test]
fn loops_and_conditions() {
    let mut r = rt(r#"
var status-effects = [];
var god-mode = false;

def effect {
  input name = "Unknown Effect";
  input color = #00AA33;
  layout p { text: $name; color: $color; }
}

layout div {
  with effect
      for local e of $status-effects
      if not $god-mode {
    name: $e.name;
  }
  with effect if $god-mode {
    name: "God Mode";
    color: white;
  }
}

style effect if $god-mode { color: blue; }
"#);
    assert!(texts(&r).is_empty());

    let poison = Value::dict([("name", "Poison")]);
    let burn = Value::dict([("name", "Burn")]);
    set(&mut r, "status-effects", Value::list([poison.clone()]));
    assert_eq!(texts(&r), vec!["Poison"]);
    assert!(r.children_dirty.iter().any(|p| p.is_some()));

    set(
        &mut r,
        "status-effects",
        Value::list([poison.clone(), burn.clone()]),
    );
    assert_eq!(texts(&r), vec!["Poison", "Burn"]);
    let burn_elem = find_text(&r, "Burn");
    assert_eq!(
        get(&r, burn_elem, "color"),
        Value::Color(bevy::color::Srgba::hex("00AA33").unwrap().into())
    );

    // Updating an item in place keeps the element.
    set(
        &mut r,
        "status-effects",
        Value::list([burn.clone(), burn.clone()]),
    );
    assert_eq!(texts(&r), vec!["Burn", "Burn"]);
    assert!(elems(&r).contains(&burn_elem));

    set(&mut r, "god-mode", true);
    assert_eq!(texts(&r), vec!["God Mode"]);
    // The usage sets `color: white` which beats the style.
    let god = find_text(&r, "God Mode");
    assert_eq!(get(&r, god, "color"), Value::from("white"));

    set(&mut r, "god-mode", false);
    set(&mut r, "status-effects", Value::list(Vec::<Value>::new()));
    assert!(texts(&r).is_empty());
    assert_eq!(elems(&r).len(), 1);
}

#[test]
fn styles_bind_widget_inputs() {
    let mut r = rt(r#"
var god-mode = false;
def effect {
  input color = red;
  layout p { color: $color; text: "x"; }
}
layout effect;
style effect if $god-mode { color: blue; }
"#);
    let e = elems(&r)[0];
    assert_eq!(get(&r, e, "color"), Value::from("red"));
    set(&mut r, "god-mode", true);
    assert_eq!(get(&r, e, "color"), Value::from("blue"));
    set(&mut r, "god-mode", false);
    assert_eq!(get(&r, e, "color"), Value::from("red"));
}

#[test]
fn class_hierarchies() {
    let r = rt(r#"
style div {
  with * !tooltip {
    with p +name-slot {
      font-size: 20px;
    }
  }
}
layout div {
  class enemy-stats;
  with div {
    class header;
    with div {
      class tooltip;
      with p { class name-slot; text: "tooltip"; }
    }
    with div {
      with p { class name-slot; text: "Slime"; }
    }
  }
  with div {
    with p { class name-slot; text: "too shallow"; }
  }
}
"#);
    let slime = find_text(&r, "Slime");
    let tooltip = find_text(&r, "tooltip");
    assert_eq!(get(&r, slime, "font-size"), Value::Pixels(20.0));
    assert_eq!(get(&r, tooltip, "font-size"), Value::Null);
    // `div > * > p`: the shallow p's parent has no tooltip class and its
    // grandparent is a div, so it matches too.
    let shallow = find_text(&r, "too shallow");
    assert_eq!(get(&r, shallow, "font-size"), Value::Pixels(20.0));
}

#[test]
fn conditional_classes() {
    let mut r = rt(r#"
var scale = 1.0;
style div +big { width: 100px; }
style div +big { with p { color: red; } }
layout div {
  local big-enough = $scale > 1.5;
  class big if $big-enough;
  with p { text: "x"; }
}
"#);
    let e = elems(&r);
    assert_eq!(get(&r, e[0], "width"), Value::Null);
    set(&mut r, "scale", 2.0);
    assert_eq!(get(&r, e[0], "width"), Value::Pixels(100.0));
    assert_eq!(get(&r, e[1], "color"), Value::from("red"));
    set(&mut r, "scale", 1.0);
    assert_eq!(get(&r, e[1], "color"), Value::Null);
}

#[test]
fn native_classes_and_emits() {
    let mut r = rt(r#"
style button +hover { background-color: gray; }
style button +down { background-color: black; }
layout button {
  on down { emit "button pressed"; }
  with p { text: "click"; }
}
layout p {
  on event local e if starts_with($e, "button") {
    text: "got " + $e;
  }
}
"#);
    let e = elems(&r);
    let button = e[0];
    r.set_native_class(button, native_class::HOVER, true);
    r.update(0.0);
    assert_eq!(get(&r, button, "background-color"), Value::from("gray"));
    r.set_native_class(button, native_class::DOWN, true);
    r.interact(button, InteractionKind::Down);
    r.update(0.0);
    assert_eq!(get(&r, button, "background-color"), Value::from("black"));
    assert_eq!(r.outgoing.len(), 1);
    assert_eq!(r.outgoing[0].value, Value::from("button pressed"));
    assert_eq!(get(&r, e[2], "text"), Value::from("got button pressed"));

    // Events from the engine also reach handlers.
    r.emit(Value::from("other"));
    r.update(0.0);
    assert_eq!(get(&r, e[2], "text"), Value::from("got button pressed"));
    r.emit(Value::from("button 2"));
    r.update(0.0);
    assert_eq!(get(&r, e[2], "text"), Value::from("got button 2"));
}

#[test]
fn disabled_elements() {
    let mut r = rt(r#"
var locked = true;
style button +disabled { background-color: gray; }
layout button { disabled: $locked; on click { emit "x"; } }
"#);
    let b = elems(&r)[0];
    assert!(!r.is_enabled(b));
    assert_eq!(get(&r, b, "background-color"), Value::from("gray"));
    set(&mut r, "locked", false);
    assert!(r.is_enabled(b));
    assert_eq!(get(&r, b, "background-color"), Value::Null);
}

#[test]
fn slider_values() {
    let mut r = rt(r#"
var volume = 0.25;
layout slider {
  value: $volume;
  on changed { emit "selected " + $value; }
  with p { text: "Volume: " + $value; }
}
"#);
    let e = elems(&r);
    assert_eq!(r.intrinsic(e[0]), Some(&Value::Number(0.25)));
    assert_eq!(texts(&r), vec!["Volume: 0.25"]);

    r.set_intrinsic(e[0], Value::Number(0.5));
    r.update(0.0);
    assert_eq!(texts(&r), vec!["Volume: 0.5"]);
    assert_eq!(r.outgoing[0].value, Value::from("selected 0.5"));

    // The engine can still drive the value.
    set(&mut r, "volume", 0.75);
    assert_eq!(texts(&r), vec!["Volume: 0.75"]);
}

#[test]
fn triggers() {
    let mut r = rt(r#"
var star = false;
var log = [];
animation rainbow { keyframes { 0 { color: red; } } }
animation idle { keyframes { 0 { color: white; } } }
layout p {
  text: "a";
  on load { play idle; }
  on change($star) if $star { play rainbow; }
  on change($star) if not $star { play idle; }
}
layout p {
  text: "b";
  on push($log) local item { text: "last: " + $item; }
}
"#);
    let e = elems(&r);
    assert_eq!(get(&r, e[0], "color"), Value::from("white"));
    set(&mut r, "star", true);
    assert_eq!(get(&r, e[0], "color"), Value::from("red"));
    set(&mut r, "star", false);
    assert_eq!(get(&r, e[0], "color"), Value::from("white"));

    set(&mut r, "log", Value::list([1]));
    assert_eq!(get(&r, e[1], "text"), Value::from("last: 1"));
    set(&mut r, "log", Value::list([1, 2]));
    assert_eq!(get(&r, e[1], "text"), Value::from("last: 2"));
    set(&mut r, "log", Value::list([5]));
    assert_eq!(get(&r, e[1], "text"), Value::from("last: 2"));
}

#[test]
fn class_triggers() {
    let mut r = rt(r#"
layout button {
  on class-added(hover) { text: "hovered"; }
  on class-removed(hover) { text: "left"; }
}
"#);
    let b = elems(&r)[0];
    r.set_native_class(b, native_class::HOVER, true);
    r.update(0.0);
    assert_eq!(get(&r, b, "text"), Value::from("hovered"));
    r.set_native_class(b, native_class::HOVER, false);
    r.update(0.0);
    assert_eq!(get(&r, b, "text"), Value::from("left"));
}

#[test]
fn animations() {
    let mut r = rt(r#"
layout div {
  on load {
    play spin for 1.5s then play none;
  }
}
animation spin {
  time: 1s;
  loop: true;
  keyframes {
    0 { rotation: 0; }
    1 { rotation: 360; }
  }
}
"#);
    let e = elems(&r)[0];
    assert_eq!(get(&r, e, "rotation"), Value::Number(0.0));
    r.update(0.25);
    assert_eq!(get(&r, e, "rotation"), Value::Number(90.0));
    r.update(1.0);
    assert_eq!(get(&r, e, "rotation"), Value::Number(90.0));
    r.update(0.5);
    assert_eq!(get(&r, e, "rotation"), Value::Null);
    assert!(r.animating.is_empty());
}

#[test]
fn non_looping_animations_hold() {
    let mut r = rt(r#"
animation fade { time: 1s; ease: linear; keyframes { 0 { opacity: 0; } 1 { opacity: 1; } } }
layout div { on load { play fade; } }
"#);
    let e = elems(&r)[0];
    r.update(0.5);
    assert_eq!(get(&r, e, "opacity"), Value::Number(0.5));
    r.update(1.0);
    assert_eq!(get(&r, e, "opacity"), Value::Number(1.0));
    r.update(1.0);
    assert_eq!(get(&r, e, "opacity"), Value::Number(1.0));
    assert!(r.animating.is_empty());
}

#[test]
fn engine_overrides_computed_globals() {
    let mut r = rt("var a = 1; var b = $a * 2; layout p { text: $b; }");
    assert_eq!(texts(&r), vec!["2"]);
    set(&mut r, "a", 5);
    assert_eq!(texts(&r), vec!["10"]);
    set(&mut r, "b", 7);
    assert_eq!(texts(&r), vec!["7"]);
    set(&mut r, "a", 6);
    assert_eq!(texts(&r), vec!["7"]);
}

#[test]
fn large_lists_only_touch_changed_items() {
    let mut r = rt(r#"
var items = [];
var unrelated = 0;
layout div {
  with p for local i of $items { text: $i; }
}
"#);
    set(&mut r, "items", Value::list(0..1000));
    assert_eq!(elems(&r).len(), 1001);
    r.take_dirty();
    r.spawned.clear();

    let mut v: Vec<Value> = (0..1000).map(Value::from).collect();
    v[500] = Value::from("changed");
    set(&mut r, "items", Value::list(v.clone()));
    let dirty = r.take_dirty();
    assert_eq!(dirty.len(), 1);
    assert!(r.spawned.is_empty());

    v.push(Value::from("new"));
    set(&mut r, "items", Value::list(v));
    assert_eq!(r.spawned.len(), 1);

    set(&mut r, "unrelated", 5);
    assert!(r.take_dirty().len() <= 1);
}

#[test]
fn destroyed_elements_release_cells() {
    let mut r = rt(r#"
var show = true;
var n = 1;
def w { input x = 0; layout div { with p { local y = $x + $n; text: $y; } } }
layout w if $show { x: $n; }
"#);
    let cells = r.cells.len();
    set(&mut r, "show", false);
    assert!(r.cells.len() < cells);
    assert_eq!(elems(&r).len(), 0);
    set(&mut r, "n", 2);
    set(&mut r, "show", true);
    assert_eq!(texts(&r), vec!["4"]);
    assert_eq!(r.cells.len(), cells);
}

#[test]
fn null_means_unset() {
    let mut r = rt(r#"
var selected = false;
style p { color: gray; }
def tag {
  input color = green;
  layout p { color: $color; }
}
layout p { color: if $selected then red else null; }
layout tag { color: null; }
"#);
    let e = elems(&r);
    assert_eq!(get(&r, e[0], "color"), Value::from("gray"));
    assert_eq!(get(&r, e[1], "color"), Value::from("green"));
    set(&mut r, "selected", true);
    assert_eq!(get(&r, e[0], "color"), Value::from("red"));
}

#[test]
fn top_level_locals_follow_globals() {
    let mut r = rt(r#"
var score = 0;
local double = 2 * $score;
local magic-number = 3;
layout p { text: $double + $magic-number; }
"#);
    assert_eq!(texts(&r), vec!["3"]);
    set(&mut r, "score", 5);
    assert_eq!(texts(&r), vec!["13"]);
}

#[test]
fn play_speed() {
    let mut r = rt(r#"
animation spinner {
  time: 1s;
  loop: true;
  keyframes { 0 { rotation: 0; } 1 { rotation: 360; } }
}
animation fade-in { time: 1s; keyframes { 0 { opacity: 0; } 1 { opacity: 1; } } }
animation pulse { keyframes { 0 { scale: 2; } } }
layout div { on load { play spinner for 1.5s at 1.5; } }
layout div { on load { play fade-in at 0.5 then play pulse; } }
"#);
    let e = elems(&r);

    // 0.5 real seconds at 1.5x is 0.75 of a cycle.
    r.update(0.5);
    assert_eq!(get(&r, e[0], "rotation"), Value::Number(270.0));
    // At half speed, the 1 second fade is only a quarter done.
    assert_eq!(get(&r, e[1], "opacity"), Value::Number(0.25));

    // `for` counts real seconds, not animation time.
    r.update(0.9);
    assert!(get(&r, e[0], "rotation") != Value::Null);
    r.update(0.1);
    assert_eq!(get(&r, e[0], "rotation"), Value::Null);

    // The fade takes 2 real seconds, then `pulse` starts.
    assert_eq!(get(&r, e[1], "scale"), Value::Null);
    r.update(0.5);
    assert_eq!(get(&r, e[1], "scale"), Value::Number(2.0));
}

#[test]
fn play_loop_count() {
    let mut r = rt(r#"
animation pulse { time: 1s; keyframes { 0 { scale: 1; } 1 { scale: 2; } } }
animation spin { time: 1s; loop: true; keyframes { 0 { rotation: 0; } 1 { rotation: 360; } } }
animation idle { keyframes { 0 { scale: 5; } } }
layout div { on load { play pulse loop 2 then play idle; } }
layout div { on load { play spin loop 1 at 2 then play idle; } }
layout div { on load { play pulse loop 2 for 3s then play idle; } }
"#);
    let e = elems(&r);

    // A non-looping animation repeats for the given number of cycles.
    r.update(1.5);
    assert_eq!(get(&r, e[0], "scale"), Value::Number(1.5));
    // A looping animation stops after its cycles. (At 2x speed, 1 cycle is 0.5s.)
    assert_eq!(get(&r, e[1], "scale"), Value::Number(5.0));
    assert_eq!(get(&r, e[1], "rotation"), Value::Null);

    r.update(0.6);
    assert_eq!(get(&r, e[0], "scale"), Value::Number(5.0));

    // With `for`, the last frame is held until the time runs out.
    assert_eq!(get(&r, e[2], "scale"), Value::Number(2.0));
    r.update(1.0);
    assert_eq!(get(&r, e[2], "scale"), Value::Number(5.0));
}

#[test]
fn normalized_keyframes_animate() {
    let mut r = rt(r#"
animation grow { time: 1s; keyframes { 0 { width: 0px; } 5 { width: 50px; } 10 { width: 200px; } } }
layout div { on load { play grow; } }
"#);
    let e = elems(&r)[0];
    r.update(0.25);
    assert_eq!(get(&r, e, "width"), Value::Pixels(25.0));
    r.update(0.5);
    assert_eq!(get(&r, e, "width"), Value::Pixels(125.0));
}

fn outgoing(r: &mut Runtime) -> Vec<Value> {
    std::mem::take(&mut r.outgoing)
        .into_iter()
        .map(|e| e.value)
        .collect()
}

#[test]
fn inherited_fields() {
    let mut r = rt(r#"
var fade = 0.5;
layout div {
  opacity: $fade inherit;
  color: red;
  with p { text: "child"; }
  with div {
    opacity: 1;
    with p { text: "grandchild"; }
  }
}
"#);
    let e = elems(&r);
    let (root, child, mid, grandchild) = (e[0], e[1], e[2], e[3]);
    assert_eq!(get(&r, root, "opacity"), Value::Number(0.5));
    assert_eq!(get(&r, child, "opacity"), Value::Number(0.5));
    // An element's own value wins, but does not stop the value from reaching
    // its descendants.
    assert_eq!(get(&r, mid, "opacity"), Value::Number(1.0));
    assert_eq!(get(&r, grandchild, "opacity"), Value::Number(0.5));
    // Properties without `inherit` are not passed down.
    assert_eq!(get(&r, child, "color"), Value::Null);

    // Changing the value marks the descendants for re-rendering.
    r.take_dirty();
    set(&mut r, "fade", 0.25);
    assert_eq!(get(&r, grandchild, "opacity"), Value::Number(0.25));
    let dirty = r.take_dirty();
    for e in [root, child, mid, grandchild] {
        let props = &dirty.iter().find(|(id, _)| *id == e).expect("dirty").1;
        assert!(props.contains(&props::OPACITY));
    }
}

#[test]
fn inherited_styles_triggers_and_animations() {
    let mut r = rt(r#"
var big = false;
style div +themed { color: blue inherit; }
animation fade { time: 1s; keyframes { 0 { opacity: 0 inherit; } 1 { opacity: 1 inherit; } } }
layout div {
  class themed;
  on load { play fade; }
  on change($big) { font-size: 30px inherit; }
  with p { text: "a"; }
  with p if $big { text: "b"; }
}
"#);
    let e = elems(&r);
    let child = e[1];
    assert_eq!(get(&r, child, "color"), Value::from("blue"));
    r.update(0.5);
    assert_eq!(get(&r, child, "opacity"), Value::Number(0.5));
    assert_eq!(get(&r, child, "font-size"), Value::Null);

    // Elements created later pick up the inherited values too.
    r.take_dirty();
    set(&mut r, "big", true);
    let b = find_text(&r, "b");
    assert_eq!(get(&r, child, "font-size"), Value::Pixels(30.0));
    assert_eq!(get(&r, b, "font-size"), Value::Pixels(30.0));
    let dirty = r.take_dirty();
    let props = &dirty.iter().find(|(id, _)| *id == b).expect("dirty").1;
    assert!(props.contains(&props::OPACITY));
    assert!(props.contains(&props::FONT_SIZE));
    assert!(props.contains(&props::COLOR));
}

#[test]
fn css_aliases_resolve() {
    let r = rt("layout div { position: absolute; border-width: 2px; background: red; }");
    let e = elems(&r)[0];
    assert_eq!(
        r.resolve(e, props::POSITION_TYPE),
        Some(&Value::from("absolute"))
    );
    assert_eq!(
        r.resolve(e, props::BORDER_THICKNESS),
        Some(&Value::Pixels(2.0))
    );
    assert_eq!(
        r.resolve(e, props::BACKGROUND_COLOR),
        Some(&Value::from("red"))
    );
}

#[test]
fn animation_end_and_then_emit() {
    let mut r = rt(r#"
animation a { time: 1s; keyframes { 0 { scale: 1; } 1 { scale: 2; } } }
animation b { time: 1s; keyframes { 0 { scale: 3; } } }
animation spin { time: 1s; loop: true; keyframes { 0 { rotation: 0; } } }
layout div {
  on load { play a then emit "a done" then play b then emit "b done"; }
  on animation-end local name { emit "ended " + $name; }
  on animation-end(b) { emit "b ended"; }
}
layout div {
  on load { play spin for 1.5s then emit "spun"; }
  on animation-end { emit "spin ended"; }
}
"#);
    assert_eq!(outgoing(&mut r), Vec::<Value>::new());
    r.update(1.0);
    assert_eq!(
        outgoing(&mut r),
        vec![Value::from("a done"), Value::from("ended a")]
    );
    r.update(0.6);
    assert_eq!(
        outgoing(&mut r),
        vec![Value::from("spun"), Value::from("spin ended")]
    );
    r.update(0.5);
    assert_eq!(
        outgoing(&mut r),
        vec![
            Value::from("b done"),
            Value::from("ended b"),
            Value::from("b ended")
        ]
    );
    // Nothing more once everything has ended.
    r.update(5.0);
    assert_eq!(outgoing(&mut r), Vec::<Value>::new());
}

#[test]
fn keyframe_emits() {
    let mut r = rt(r#"
var who = "x";
animation step {
  time: 1s;
  keyframes {
    0 { emit "start"; }
    50% { scale: 2; emit "half " + $who; }
    100% { scale: 1; emit "end"; }
  }
}
animation loop {
  time: 1s;
  loop: true;
  keyframes { 0 { emit "tick"; } 1 { scale: 1; } }
}
layout div { on load { play step; } }
layout div { on load { play loop loop 3; } }
"#);
    assert_eq!(
        outgoing(&mut r),
        vec![Value::from("start"), Value::from("tick")]
    );
    r.update(0.6);
    assert_eq!(outgoing(&mut r), vec![Value::from("half x")]);
    r.update(0.6);
    assert_eq!(
        outgoing(&mut r),
        vec![Value::from("end"), Value::from("tick")]
    );
    // Several cycles in one update still emit once per cycle, and not past
    // the last cycle.
    r.update(10.0);
    assert_eq!(outgoing(&mut r), vec![Value::from("tick")]);
}

#[test]
fn target_values_wait_for_animations() {
    let mut r = rt(r#"
var w = 10px;
animation settle {
  time: 1s;
  keyframes { 0 { width: current; } 1 { width: target; } }
}
layout div {
  width: $w target;
  on target-changed(width) local v { play settle; emit "now " + $v; }
}
"#);
    let e = elems(&r)[0];
    // A new element shows its target.
    assert_eq!(get(&r, e, "width"), Value::Pixels(10.0));
    assert_eq!(outgoing(&mut r), Vec::<Value>::new());

    // Changing the target alone does not move the shown value; the trigger
    // plays an animation that does.
    let slot = r.program.global_index["w"];
    r.set_global(slot, Value::Pixels(50.0));
    r.settle();
    assert_eq!(get(&r, e, "width"), Value::Pixels(10.0));
    assert_eq!(
        r.resolve_target(e, props::WIDTH),
        Some(&Value::Pixels(50.0))
    );
    assert_eq!(outgoing(&mut r), vec![Value::from("now 50px")]);
    r.update(0.5);
    assert_eq!(get(&r, e, "width"), Value::Pixels(30.0));

    // `target` is read live, so the end point follows the target.
    let slot = r.program.global_index["w"];
    r.set_global(slot, Value::Pixels(90.0));
    r.settle();
    // ...and the trigger restarted the animation from what was shown.
    r.update(0.5);
    assert_eq!(get(&r, e, "width"), Value::Pixels(60.0));
    r.update(0.5);
    assert_eq!(get(&r, e, "width"), Value::Pixels(90.0));

    // Animations do not fire `target-changed`.
    outgoing(&mut r);
    r.update(1.0);
    assert_eq!(outgoing(&mut r), Vec::<Value>::new());

    // After `play none`, the last animated value stays.
    set(&mut r, "w", Value::Pixels(5.0));
    r.update(0.5);
    assert_eq!(get(&r, e, "width"), Value::Pixels(47.5));
}

#[test]
fn plain_values_set_current_and_target() {
    let mut r = rt(r#"
var w = 10px;
layout div {
  width: $w target;
  on event local e if $e == "set" { width: 30px; }
  on event local e if $e == "aim" { width: 70px target; }
}
"#);
    let e = elems(&r)[0];
    r.emit(Value::from("set"));
    r.update(0.0);
    assert_eq!(get(&r, e, "width"), Value::Pixels(30.0));
    assert_eq!(
        r.resolve_target(e, props::WIDTH),
        Some(&Value::Pixels(30.0))
    );
    r.emit(Value::from("aim"));
    r.update(0.0);
    assert_eq!(get(&r, e, "width"), Value::Pixels(30.0));
    assert_eq!(
        r.resolve_target(e, props::WIDTH),
        Some(&Value::Pixels(70.0))
    );
}

#[test]
fn keyframes_read_other_targets() {
    let mut r = rt(r#"
animation fit {
  time: 1s;
  keyframes { 0 { height: target.width * 0.5; } 1 { height: target.width * 0.5; } }
}
layout div { width: 80px; on load { play fit; } }
"#);
    let e = elems(&r)[0];
    r.update(0.25);
    assert_eq!(get(&r, e, "height"), Value::Pixels(40.0));
}

#[test]
fn tracks_play_together() {
    let mut r = rt(r#"
animation spin { time: 1s; loop: true; keyframes { 0 { rotation: 0; } 1 { rotation: 360; } } }
animation grow { time: 1s; keyframes { 0 { scale: 1; } 1 { scale: 2; } } }
animation big { time: 1s; keyframes { 0 { scale: 5; } } }
layout div {
  on load { play spin; play grow; }
  on event local e if $e == "big" { play big; }
  on event local e if $e == "stop" { play none; }
}
"#);
    let e = elems(&r)[0];
    r.update(0.5);
    // Two animations on different properties run at the same time.
    assert_eq!(get(&r, e, "rotation"), Value::Number(180.0));
    assert_eq!(get(&r, e, "scale"), Value::Number(1.5));

    // The latest `play` wins a shared property, and the other keeps going.
    r.emit(Value::from("big"));
    r.update(0.25);
    assert_eq!(get(&r, e, "scale"), Value::Number(5.0));
    assert_eq!(get(&r, e, "rotation"), Value::Number(270.0));
    // `grow` finished and is fully covered by `big`, so it is gone.
    r.update(1.0);
    assert_eq!(r.elems[e].tracks.len(), 2);

    r.emit(Value::from("stop"));
    r.update(0.0);
    assert_eq!(get(&r, e, "scale"), Value::Null);
    assert_eq!(get(&r, e, "rotation"), Value::Null);
    assert!(r.elems[e].tracks.is_empty());
}

#[test]
fn replaying_moves_to_the_latest_track() {
    let mut r = rt(r#"
animation a { time: 10s; keyframes { 0 { width: 1px; } 1 { width: 1px; } } }
animation b { time: 5s; keyframes { 0 { width: 2px; } 1 { width: 2px; } } }
layout div {
  on event local e if $e == "a" { play a; }
  on event local e if $e == "b" { play b; }
}
"#);
    let e = elems(&r)[0];
    r.emit(Value::from("a"));
    r.emit(Value::from("b"));
    r.update(0.0);
    assert_eq!(get(&r, e, "width"), Value::Pixels(2.0));
    r.update(3.0);
    assert_eq!(get(&r, e, "width"), Value::Pixels(2.0));
    r.emit(Value::from("a"));
    r.update(0.0);
    assert_eq!(get(&r, e, "width"), Value::Pixels(1.0));
    // `b` still runs underneath until it ends, then is dropped.
    r.update(3.0);
    assert_eq!(get(&r, e, "width"), Value::Pixels(1.0));
    assert_eq!(r.elems[e].tracks.len(), 1);
}

#[test]
fn and_starts_animations_together() {
    let mut r = rt(r#"
animation pulse { time: 2s; keyframes { 0 { scale: 2; } 1 { scale: 2; } } }
animation glow { time: 1s; keyframes { 0 { color: red; } 1 { color: red; } } }
animation fade-out { time: 1s; keyframes { 0 { opacity: 0.5; } 1 { opacity: 0.5; } } }
layout div {
  on load { play pulse and play glow then play fade-out then emit "done"; }
}
"#);
    let e = elems(&r)[0];
    assert_eq!(get(&r, e, "scale"), Value::Number(2.0));
    assert_eq!(get(&r, e, "color"), Value::from("red"));
    assert_eq!(get(&r, e, "opacity"), Value::Null);
    // `then` waits for `glow`, the last animation of the group, not `pulse`.
    r.update(1.0);
    assert_eq!(get(&r, e, "opacity"), Value::Number(0.5));
    assert_eq!(get(&r, e, "scale"), Value::Number(2.0));
    // `fade-out` replaced `glow`'s track; `pulse` keeps going.
    assert_eq!(get(&r, e, "color"), Value::Null);
    r.update(1.0);
    assert_eq!(outgoing(&mut r), vec![Value::from("done")]);
}

#[test]
fn property_and_target_changed() {
    let mut r = rt(r#"
var w = 10px;
var t = 10px;
animation move { time: 1s; keyframes { 0 { width: 0px; } 1 { width: 100px; } } }
layout div {
  width: $w;
  on property-changed(width) local v { emit "shown " + $v; }
  on target-changed(width) local v { emit "target " + $v; }
  on event local e if $e == "move" { play move; }
}
layout div {
  width: $t target;
  on property-changed(width) local v { emit "b shown " + $v; }
  on target-changed(width) local v { emit "b target " + $v; }
}
"#);
    // Nothing fires for the starting values.
    assert_eq!(outgoing(&mut r), Vec::<Value>::new());

    // A plain value changes both.
    set(&mut r, "w", Value::Pixels(20.0));
    assert_eq!(
        outgoing(&mut r),
        vec![Value::from("shown 20px"), Value::from("target 20px")]
    );

    // Animations change only the shown value.
    r.emit(Value::from("move"));
    r.update(0.0);
    assert_eq!(outgoing(&mut r), vec![Value::from("shown 0px")]);
    r.update(0.5);
    let out = outgoing(&mut r);
    assert_eq!(out, vec![Value::from("shown 50px")]);
    assert!(
        !out.iter()
            .any(|v| v.to_display_string().starts_with("target"))
    );

    // A value marked `target` changes only the target.
    set(&mut r, "t", Value::Pixels(30.0));
    assert_eq!(outgoing(&mut r), vec![Value::from("b target 30px")]);
}

#[test]
fn play_continue_keeps_running_animations() {
    let mut r = rt(r#"
var hp = 100px;
animation trail {
  time: 1s;
  keyframes { 0 { width: current; } 40% { width: current; } 100% { width: target; } }
}
layout div {
  width: $hp target;
  on target-changed(width) { play trail continue; }
}
"#);
    let e = elems(&r)[0];
    // A hit, then regeneration on every frame.
    set(&mut r, "hp", Value::Pixels(50.0));
    let mut hp = 50.0;
    for _ in 0..30 {
        hp += 0.1;
        let slot = r.program.global_index["hp"];
        r.set_global(slot, Value::Pixels(hp));
        r.update(1.0 / 60.0);
    }
    // Half a second in, the trail is past its hold and on the way down.
    let Value::Pixels(w) = get(&r, e, "width") else {
        panic!()
    };
    assert!(w < 100.0 && w > hp, "{w}");
    for _ in 0..30 {
        hp += 0.1;
        let slot = r.program.global_index["hp"];
        r.set_global(slot, Value::Pixels(hp));
        r.update(1.0 / 60.0);
    }
    // One second in, it reached the target, which kept moving. (Further
    // changes start a new run, which holds before sliding again.)
    let Value::Pixels(w) = get(&r, e, "width") else {
        panic!()
    };
    assert!((w - hp).abs() < 0.5, "{w} vs {hp}");
}

#[test]
fn property_trigger_loops_are_cut_off() {
    let mut r = rt(r#"
animation wobble { time: 1s; keyframes { 0 { width: 0px; } 1 { width: 10px; } } }
layout div { on load { play wobble; } on property-changed(width) { play wobble; } }
"#);
    // Each frame restarts the animation; the update must still end.
    r.update(0.1);
    r.update(0.1);
    let _ = elems(&r);
}

#[test]
fn animation_stop_fires_for_every_reason() {
    let mut r = rt(r#"
animation a { time: 1s; keyframes { 0 { scale: 1; } 1 { scale: 2; } } }
animation spin { time: 1s; loop: true; keyframes { 0 { rotation: 0; } 1 { rotation: 360; } } }
layout div {
  on event local e if $e == "a" { play a; }
  on event local e if $e == "spin" { play spin; }
  on event local e if $e == "none" { play none; }
  on animation-stop local n { emit "stop " + $n; }
  on animation-end local n { emit "end " + $n; }
  on animation-stop(spin) { emit "spin stopped"; }
}
"#);
    let send = |r: &mut Runtime, e: &str, dt: f32| {
        r.emit(Value::from(e));
        r.update(dt);
        outgoing(r)
            .into_iter()
            .filter(|v| !v.to_display_string().starts_with(e))
            .collect::<Vec<_>>()
    };

    // Running to the end fires both, once.
    assert_eq!(send(&mut r, "a", 0.0), Vec::<Value>::new());
    r.update(1.0);
    assert_eq!(
        outgoing(&mut r),
        vec![Value::from("end a"), Value::from("stop a")]
    );
    r.update(1.0);
    assert_eq!(outgoing(&mut r), Vec::<Value>::new());

    // Restarting a running animation stops the old run.
    send(&mut r, "a", 0.5);
    assert_eq!(send(&mut r, "a", 0.0), vec![Value::from("stop a")]);

    // `play none` stops everything still running, but not finished
    // animations, which already stopped.
    send(&mut r, "spin", 0.0);
    r.update(1.0);
    outgoing(&mut r);
    assert_eq!(
        send(&mut r, "none", 0.0),
        vec![Value::from("stop spin"), Value::from("spin stopped")]
    );
}

#[test]
fn continue_takes_over_the_chain() {
    let mut r = rt(r#"
animation a { time: 1s; keyframes { 0 { scale: 1; } 1 { scale: 2; } } }
layout div {
  on load { play a then emit "first"; }
  on event local e if $e == "keep" { play a continue; }
  on event local e if $e == "swap" { play a continue then emit "second"; }
}
"#);
    r.emit(Value::from("keep"));
    r.update(0.25);
    r.emit(Value::from("swap"));
    r.update(0.25);
    outgoing(&mut r);
    r.update(0.5);
    // Not restarted, and the latest chain replaced the first one.
    assert_eq!(outgoing(&mut r), vec![Value::from("second")]);
}

#[test]
fn meta_properties_count_text() {
    let mut r = rt(r#"
var hp = 100;
animation count { time: 1s; keyframes { 0 { meta-hp: current; } 1 { meta-hp: target; } } }
layout p {
  text: $hp;
  meta-hp: $hp target;
  on target-changed(meta-hp) { play count continue; }
  on property-changed(meta-hp) local v { text: round($v); }
}
"#);
    assert_eq!(texts(&r), vec!["100"]);
    set(&mut r, "hp", 60);
    r.update(0.5);
    assert_eq!(texts(&r), vec!["80"]);
    r.update(0.5);
    assert_eq!(texts(&r), vec!["60"]);
}

#[test]
fn named_elements_keep_their_state() {
    let mut r = rt(r#"
var shown = true;
var w = 10px;
animation grow { time: 1s; keyframes { 0 { width: current; } 1 { width: target; } } }
layout div {
  with slider if $shown {
    id volume;
    min: 0;
    max: 1;
    value: 0.5;
    width: $w target;
    on event local e if $e == "red" { background-color: red; }
    on event local e if $e == "grow" { play grow; }
  }
  with slider if $shown {
    min: 0;
    max: 1;
    value: 0.5;
  }
}
"#);
    let find = |r: &Runtime, named: bool| {
        elems(r)
            .into_iter()
            .find(|e| r.elems[*e].native == NativeKind::Slider && r.elems[*e].id.is_some() == named)
            .unwrap()
    };
    let (named, plain) = (find(&r, true), find(&r, false));
    r.set_intrinsic(named, Value::Number(0.9));
    r.set_intrinsic(plain, Value::Number(0.9));
    r.emit(Value::from("red"));
    set(&mut r, "w", Value::Pixels(50.0));
    r.emit(Value::from("grow"));
    r.update(0.0);
    r.update(0.5);
    assert_eq!(get(&r, named, "width"), Value::Pixels(30.0));

    // Hidden and shown again: the named slider comes back as it was.
    set(&mut r, "shown", false);
    set(&mut r, "shown", true);
    let (named, plain) = (find(&r, true), find(&r, false));
    assert_eq!(r.intrinsic(named), Some(&Value::Number(0.9)));
    assert_eq!(get(&r, named, "background-color"), Value::from("red"));
    // The animation is gone, but the shown value of the target property is
    // kept, instead of starting over at its target.
    assert_eq!(get(&r, named, "width"), Value::Pixels(30.0));
    // Unnamed elements start over.
    assert_eq!(r.intrinsic(plain), Some(&Value::Number(0.5)));
}

#[test]
fn recursive_widgets() {
    let mut r = rt(r#"
        var tree = {
            name: "root",
            children: [
                { name: "a", children: [{ name: "a1", children: [] }] },
                { name: "b", children: [] },
            ],
        };
        def node {
            input item = null;
            layout div {
                with p { text: $item.name; }
                with node for local c of $item.children { item: $c; }
            }
        }
        layout node { item: $tree; }
    "#);
    assert_eq!(texts(&r), ["root", "a", "a1", "b"]);

    let leaf = Value::dict([
        ("name", Value::from("y")),
        ("children", Value::from(Vec::<Value>::new())),
    ]);
    let root = Value::dict([
        ("name", Value::from("x")),
        ("children", Value::from(vec![leaf])),
    ]);
    set(&mut r, "tree", root);
    r.settle();
    assert_eq!(texts(&r), ["x", "y"]);
}

#[test]
fn endless_widget_recursion_stops() {
    let r = rt(r#"
        def node { layout div { with node; } }
        layout node;
    "#);
    assert_eq!(elems(&r).len(), MAX_WIDGET_DEPTH as usize);
    assert!(r.reported.iter().any(|m| m.contains("nested more than")));

    // A condition that is always true does not stop it either.
    let r = rt(r#"
        var on = true;
        def node { layout div { with node if $on; } }
        layout node;
    "#);
    assert_eq!(elems(&r).len(), MAX_WIDGET_DEPTH as usize);
}

const SPINNER: &str = r#"
def number-spinner {
  input start = 0;
  state count = $start;

  layout div {
    with button {
      on click { set count = $count - 1; }
      with p { text: "-"; }
    }
    with p { text: $count; }
    with button {
      on click { set count = $count + 1; emit $count; }
      with p { text: "+"; }
    }
  }
}
"#;

/// Clicks a button, as the input system does.
fn press(r: &mut Runtime, button: Id) {
    r.set_native_class(button, native_class::DOWN, true);
    r.interact(button, InteractionKind::Down);
    r.update(0.0);
    r.set_native_class(button, native_class::DOWN, false);
    r.interact(button, InteractionKind::Up);
    r.interact(button, InteractionKind::Click);
    r.update(0.0);
}

fn buttons(r: &Runtime) -> Vec<Id> {
    elems(r)
        .into_iter()
        .filter(|e| r.elems[*e].native == NativeKind::Button)
        .collect()
}

#[test]
fn widget_state_is_set_by_on_blocks() {
    let mut r = rt(&format!(
        "{SPINNER} layout div {{ with number-spinner {{ start: 5; }} with number-spinner; }}"
    ));
    assert_eq!(texts(&r), ["-", "5", "+", "-", "0", "+"]);
    let b = buttons(&r);
    press(&mut r, b[1]);
    press(&mut r, b[1]);
    press(&mut r, b[0]);
    // Each instance has its own state.
    press(&mut r, b[2]);
    assert_eq!(texts(&r), ["-", "6", "+", "-", "-1", "+"]);
    // Actions after `set` see the new value.
    let events: Vec<Value> = r.outgoing.drain(..).map(|e| e.value).collect();
    assert_eq!(events, [Value::from(6), Value::from(7)]);
}

#[test]
fn widget_state_follows_its_expression() {
    let mut r = rt(&format!(
        "{SPINNER} var s = 1; layout number-spinner {{ start: $s; }}"
    ));
    assert_eq!(texts(&r), ["-", "1", "+"]);
    let b = buttons(&r);
    press(&mut r, b[1]);
    assert_eq!(texts(&r), ["-", "2", "+"]);
    // A change to its expression wins over `set`...
    set(&mut r, "s", 10);
    assert_eq!(texts(&r), ["-", "10", "+"]);
    // ...until the next `set`.
    press(&mut r, b[0]);
    assert_eq!(texts(&r), ["-", "9", "+"]);
    // Setting the expression to the value it already had changes nothing.
    set(&mut r, "s", 10);
    assert_eq!(texts(&r), ["-", "9", "+"]);
}

#[test]
fn widget_state_triggers_changed() {
    let mut r = rt(r#"
def toggle {
  state on = false;
  layout button {
    class active if $on;
    on click { set on = not $on; }
    on changed($on) local v { emit "toggled " + $v; }
    with p if $on { text: "on"; }
  }
}
layout toggle;
"#);
    let b = buttons(&r)[0];
    press(&mut r, b);
    assert_eq!(texts(&r), ["on"]);
    press(&mut r, b);
    assert!(texts(&r).is_empty());
    let events: Vec<Value> = r.outgoing.drain(..).map(|e| e.value).collect();
    assert_eq!(
        events,
        [Value::from("toggled true"), Value::from("toggled false")]
    );
}

#[test]
fn named_widgets_keep_their_state() {
    let src = format!(
        "{SPINNER} var shown = true; layout div {{
            with number-spinner if $shown {{ id lives; }}
            with number-spinner if $shown;
        }}"
    );
    let mut r = rt(&src);
    let b = buttons(&r);
    press(&mut r, b[1]);
    press(&mut r, b[3]);
    assert_eq!(texts(&r), ["-", "1", "+", "-", "1", "+"]);
    set(&mut r, "shown", false);
    set(&mut r, "shown", true);
    assert_eq!(texts(&r), ["-", "1", "+", "-", "0", "+"]);

    // Also across rebuilds, such as hot reloads.
    let saved = r.take_saved();
    let program = compile(&parse(&src).unwrap()).unwrap();
    let r = Runtime::with_saved(Arc::new(program), saved);
    assert_eq!(texts(&r), ["-", "1", "+", "-", "0", "+"]);
}

#[test]
fn endless_state_loops_stop() {
    let mut r = rt(r#"
def counter {
  state n = 0;
  layout p {
    text: $n;
    on changed($n) { set n = $n + 1; }
    on load { set n = 1; }
  }
}
layout counter;
"#);
    r.update(0.0);
    assert!(r.reported.iter().any(|m| m.contains("`set`s in one frame")));
}

#[test]
fn interaction_triggers_run_any_action() {
    let mut r = rt(r#"
layout slider {
  on hover { background-color: red; }
  on changed local v if $v > 0.5 { emit "high " + $v; }
}
"#);
    let s = elems(&r)[0];
    r.interact(s, InteractionKind::Hover);
    r.update(0.0);
    assert_eq!(get(&r, s, "background-color"), Value::from("red"));
    r.set_intrinsic(s, Value::Number(0.2));
    r.set_intrinsic(s, Value::Number(0.75));
    r.update(0.0);
    let events: Vec<Value> = r.outgoing.drain(..).map(|e| e.value).collect();
    assert_eq!(events, [Value::from("high 0.75")]);
}

#[test]
fn docs_collapsible_example() {
    let mut r = rt(r#"
animation turn {
  time: 0.15s;
  ease: ease-out;
  keyframes {
    0 { rotation: current; }
    1 { rotation: target; }
  }
}
animation fade-in {
  time: 0.2s;
  keyframes {
    0 { opacity: 0 inherit; translate-y: -6px; }
    1 { opacity: 1 inherit; translate-y: 0px; }
  }
}
def collapsible {
  input title = "";
  input open = false;
  state expanded = $open;
  layout div {
    flex-direction: column;
    with button {
      on click { set expanded = not $expanded; }
      with p {
        text: ">";
        rotation: if $expanded then 90 else 0 target;
        on target-changed(rotation) { play turn continue; }
      }
      with p { text: $title; }
    }
    with div if $expanded {
      on load { play fade-in; }
      output;
    }
  }
}
layout collapsible {
  title: "Settings";
  with p { text: "Volume"; }
}
"#);
    assert_eq!(texts(&r), [">", "Settings"]);
    let b = buttons(&r)[0];
    press(&mut r, b);
    assert_eq!(texts(&r), [">", "Settings", "Volume"]);
    let arrow = elems(&r)[2];
    r.update(0.075);
    let half = get(&r, arrow, "rotation").as_f64().unwrap();
    assert!(half > 0.0 && half < 90.0, "{half}");
    r.update(0.2);
    assert_eq!(get(&r, arrow, "rotation"), Value::from(90));
    press(&mut r, b);
    assert_eq!(texts(&r), [">", "Settings"]);
}

#[test]
fn docs_menu_example() {
    let mut r = rt(r#"
def menu {
  state open = false;
  layout div {
    on down-outside { set open = false; }
    with button {
      on click { set open = not $open; }
      with p { text: "Menu"; }
    }
    with div if $open {
      position: absolute;
      top: 100%;
      global-z-index: 100;
      output;
    }
  }
}
layout menu { with p { text: "Item"; } }
"#);
    let b = buttons(&r)[0];
    press(&mut r, b);
    assert_eq!(texts(&r), ["Menu", "Item"]);
    r.down_outside(|_| false);
    r.update(0.0);
    assert_eq!(texts(&r), ["Menu"]);
}

#[test]
fn endless_mutual_widget_recursion_stops() {
    let r = rt(r#"
        def a { layout div { with b; } }
        def b { layout div { with a; } }
        layout a;
    "#);
    assert_eq!(elems(&r).len(), MAX_WIDGET_DEPTH as usize);
    assert!(
        r.reported
            .iter()
            .any(|m| m.contains("nested more than") && m.contains("`a`")),
        "{:?}",
        r.reported
    );

    // Data-driven mutual recursion still works, and stops with the data.
    let r = rt(r#"
        var tree = { name: "1", kids: [{ name: "2", kids: [{ name: "3", kids: [] }] }] };
        def a {
            input item = null;
            layout div {
                with p { text: "a" + $item.name; }
                with b for local k of $item.kids { item: $k; }
            }
        }
        def b {
            input item = null;
            layout div {
                with p { text: "b" + $item.name; }
                with a for local k of $item.kids { item: $k; }
            }
        }
        layout a { item: $tree; }
    "#);
    assert_eq!(texts(&r), ["a1", "b2", "a3"]);
    assert!(r.reported.is_empty());
}

#[test]
fn set_changes_global_vars() {
    let mut r = rt(r#"
var dirty = false;

def custom-checkbox {
  input value = false;
  layout checkbox {
    value: $value;
    on change { set dirty = true; }
  }
}

layout div {
  with custom-checkbox;
  with custom-checkbox;
  with custom-checkbox;
  with p { text: if $dirty then "unsaved" else "saved"; }
}
"#);
    let boxes: Vec<Id> = elems(&r)
        .into_iter()
        .filter(|e| r.elems[*e].native == NativeKind::Checkbox)
        .collect();
    assert_eq!(boxes.len(), 3);
    assert_eq!(texts(&r), ["saved"]);

    // Any of the checkboxes marks the settings as changed.
    r.set_intrinsic(boxes[1], Value::Bool(true));
    r.update(0.0);
    assert_eq!(texts(&r), ["unsaved"]);
    assert_eq!(
        r.get_global(r.program.global_index["dirty"]),
        Some(&Value::Bool(true))
    );

    // The engine saves and resets it; the last change wins.
    set(&mut r, "dirty", false);
    assert_eq!(texts(&r), ["saved"]);
    r.set_intrinsic(boxes[2], Value::Bool(true));
    r.update(0.0);
    assert_eq!(texts(&r), ["unsaved"]);
}

#[test]
fn set_prefers_a_widget_state_over_a_global() {
    let mut r = rt(r#"
var count = 100;
def counter {
  state count = 0;
  layout button {
    on click { set count = $count + 1; }
    with p { text: $count; }
  }
}
layout div {
  with counter;
  with p { text: $count; }
}
"#);
    let b = buttons(&r)[0];
    press(&mut r, b);
    assert_eq!(texts(&r), ["1", "100"]);
}

#[test]
fn docs_volume_sliders_example() {
    let mut r = rt(r#"
var music = 0.5;
var sfx = 0.5;
def volume-slider { layout slider { min: 0; max: 1; } }
layout div {
  with volume-slider { value: $music; on changed local v { set music = $v; } }
  with volume-slider { value: $sfx;   on changed local v { set sfx = $v; } }
}
"#);
    let sliders = elems(&r);
    let (music, sfx) = (sliders[1], sliders[2]);
    r.set_intrinsic(sfx, Value::Number(0.25));
    r.update(0.0);
    let get_var = |r: &Runtime, n: &str| r.get_global(r.program.global_index[n]).cloned();
    assert_eq!(get_var(&r, "sfx"), Some(Value::Number(0.25)));
    assert_eq!(get_var(&r, "music"), Some(Value::Number(0.5)));
    r.set_intrinsic(music, Value::Number(1.0));
    r.update(0.0);
    assert_eq!(get_var(&r, "music"), Some(Value::Number(1.0)));
}
