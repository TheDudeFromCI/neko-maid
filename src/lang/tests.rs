use pretty_assertions::assert_eq;

use super::ast::*;
use super::*;
use crate::value::Value;

fn lit(e: &Expr) -> &Value {
    match &e.kind {
        ExprKind::Lit(v) => v,
        k => panic!("expected literal, found {k:?}"),
    }
}

#[test]
fn literals() {
    assert_eq!(lit(&parse_expr("12").unwrap()), &Value::Number(12.0));
    assert_eq!(lit(&parse_expr("50px").unwrap()), &Value::Pixels(50.0));
    assert_eq!(lit(&parse_expr("75.3%").unwrap()), &Value::Percent(75.3));
    assert_eq!(lit(&parse_expr("1.5s").unwrap()), &Value::Number(1.5));
    assert_eq!(lit(&parse_expr("250ms").unwrap()), &Value::Number(0.25));
    assert_eq!(lit(&parse_expr("true").unwrap()), &Value::Bool(true));
    assert_eq!(lit(&parse_expr("null").unwrap()), &Value::Null);
    assert_eq!(
        lit(&parse_expr("'single'").unwrap()),
        &Value::from("single")
    );
    assert_eq!(lit(&parse_expr("`tick`").unwrap()), &Value::from("tick"));
    assert_eq!(lit(&parse_expr(r#""a\"b""#).unwrap()), &Value::from("a\"b"));
    assert_eq!(lit(&parse_expr("auto").unwrap()), &Value::from("auto"));
    assert_eq!(
        lit(&parse_expr("#abc").unwrap()),
        &Value::Color(bevy::color::Srgba::hex("aabbcc").unwrap().into())
    );
}

#[test]
fn bad_literals() {
    assert!(parse_expr("#abcde").is_err());
    assert!(parse_expr("5em").is_err());
    assert!(parse_expr("\"unterminated").is_err());
}

#[test]
fn precedence() {
    let e = parse_expr("1 + 2 * 3").unwrap();
    let ExprKind::Binary(BinaryOp::Add, _, rhs) = e.kind else {
        panic!()
    };
    assert!(matches!(rhs.kind, ExprKind::Binary(BinaryOp::Mul, _, _)));

    let e = parse_expr("not $a and $b").unwrap();
    assert!(matches!(e.kind, ExprKind::Binary(BinaryOp::And, _, _)));

    let e = parse_expr("not $a == $b").unwrap();
    let ExprKind::Unary(UnaryOp::Not, inner) = e.kind else {
        panic!()
    };
    assert!(matches!(inner.kind, ExprKind::Binary(BinaryOp::Eq, _, _)));

    let e = parse_expr("2 ^ 3 ^ 2").unwrap();
    let ExprKind::Binary(BinaryOp::Pow, _, rhs) = e.kind else {
        panic!()
    };
    assert!(matches!(rhs.kind, ExprKind::Binary(BinaryOp::Pow, _, _)));
}

#[test]
fn complex_expressions() {
    parse_expr("[1, 'apple', 23px, [`another list`, #abc],]").unwrap();
    parse_expr("{ color: #fff, width: 50%, 'quoted key': 1 }").unwrap();
    parse_expr("if $a > 1 then \"big\" else \"small\"").unwrap();
    parse_expr("$enemies[0].name").unwrap();
    parse_expr("starts_with($e, \"found\")").unwrap();
    parse_expr("0..10").unwrap();
    parse_expr("12px * $scale").unwrap();
}

#[test]
fn spec_examples_parse() {
    let src = r#"
// Draw a red box.
layout div {
  background-color: red;
  width: 100px;
  height: 75%;
}

var scale = 1.0;

layout p {
  local fs = 12px * $scale;
  font-size: $fs;
}

style div {
  with * !tooltip {
    with span +name-slot {
      font-size: 20px;
    }
  }
}

def h1 {
  input text = "Header";
  local math = 1 + 2;
  layout p {
    font-size: 24px;
    text: $text;
  }
}

layout div {
  layout h1 {
    text: "My Header";
    color: blue;
    margin: auto;
  }
}

def card {
  layout div {
    with div { output head; }
    with div { output body; }
  }
}

layout card {
  with p in head {}
}

var status-effects = [];
var god-mode = false;

layout div {
  with effect
      for local e of $status-effects
      if not $god-mode {
    text: $e.name;
  }
}

style effect if $god-mode {
  color: blue;
}

layout div {
  local big-enough = $scale > 1.5;
  class big if $big-enough;
}

layout img {
  src: "assets/spinner.png";
  on load {
    play spin
      for 1.5s
      then play none;
  }
}

animation spin {
  time: 0.25s;
  loop: true;
  keyframes {
    0 { rotation: 0; }
    1 { rotation: 360; }
  }
}

layout div {
  on change($star) if $star {
    play rainbow;
  }
}

layout button {
  on down { emit "button pressed"; }
}

layout slider {
  on changed { emit "selected " + $value; }
}

layout toast {
  on event local e
      if starts_with($e, "found") {
    text: $e;
    play fade-in;
  }
}
"#;
    let module = parse(src).unwrap();
    assert_eq!(module.items.len(), 19);
}

#[test]
fn layout_modifiers() {
    let m = parse("layout div { with p in head for local e of $list if $e > 1; }").unwrap();
    let Item::Layout(l) = &m.items[0] else {
        panic!()
    };
    let BodyItem::Child(c) = &l.body[0] else {
        panic!()
    };
    assert_eq!(c.output.as_ref().unwrap().name, "head");
    assert_eq!(c.for_each.as_ref().unwrap().0.name, "e");
    assert!(c.condition.is_some());
}

/// The `then play` step after a play statement.
fn then_play(p: &PlayStmt) -> &PlayStmt {
    match p.then.as_deref() {
        Some(Then::Play(p)) => p,
        other => panic!("expected `then play`, found {other:?}"),
    }
}

#[test]
fn play_chain() {
    let m = parse("layout div { on load { play a for 1s then play b for 2s then play none; } }")
        .unwrap();
    let Item::Layout(l) = &m.items[0] else {
        panic!()
    };
    let BodyItem::On(t) = &l.body[0] else {
        panic!()
    };
    let Action::Play(p) = &t.actions[0] else {
        panic!()
    };
    assert_eq!(p.animation.name, "a");
    let b = then_play(p);
    assert_eq!(b.animation.name, "b");
    assert_eq!(then_play(b).animation.name, "none");
}

#[test]
fn errors_have_positions() {
    let err = parse("layout div {\n  width 100px;\n}").unwrap_err();
    assert_eq!(err.span.line, 2);

    let err = parse("var x: 5;").unwrap_err();
    assert!(err.message.contains("`=`"), "{}", err.message);

    let err = parse("input x = 5;").unwrap_err();
    assert!(err.message.contains("def"), "{}", err.message);
}

#[test]
fn comments() {
    parse("/* block\n comment */ layout div; // line comment").unwrap();
}

#[test]
fn top_level_locals() {
    let m = parse("var score = 0; local double = 2 * $score; local magic-number = 3;").unwrap();
    assert!(matches!(m.items[1], Item::Local(_)));
    assert!(matches!(m.items[2], Item::Local(_)));
}

#[test]
fn play_speed() {
    let m = parse(
        "layout div { on load { play spinner for 1.5s at 1.5; play fade-in at 0.5 then play pulse; } }",
    )
    .unwrap();
    let Item::Layout(l) = &m.items[0] else {
        panic!()
    };
    let BodyItem::On(t) = &l.body[0] else {
        panic!()
    };
    let Action::Play(a) = &t.actions[0] else {
        panic!()
    };
    assert!(a.duration.is_some() && a.speed.is_some());
    let Action::Play(b) = &t.actions[1] else {
        panic!()
    };
    assert!(b.duration.is_none() && b.speed.is_some());
    assert!(then_play(b).speed.is_none());

    // Either order works, but not twice.
    parse("layout div { on load { play a at 2 for 1s; } }").unwrap();
    assert!(parse("layout div { on load { play a at 2 at 3; } }").is_err());
}

#[test]
fn play_loop_count() {
    let m = parse("layout div { on load { play pulse loop 2 then play idle; } }").unwrap();
    let Item::Layout(l) = &m.items[0] else {
        panic!()
    };
    let BodyItem::On(t) = &l.body[0] else {
        panic!()
    };
    let Action::Play(p) = &t.actions[0] else {
        panic!()
    };
    assert!(p.loops.is_some());
    assert_eq!(then_play(p).animation.name, "idle");
    parse("layout div { on load { play a loop 3 at 2 for 5s; } }").unwrap();
    assert!(parse("layout div { on load { play a loop 1 loop 2; } }").is_err());
}

#[test]
fn keyframe_percentages_must_be_in_range() {
    let err = parse("animation a { keyframes { 150% { rotation: 0; } } }").unwrap_err();
    assert!(err.message.contains("0% and 100%"), "{}", err.message);
    parse("animation a { keyframes { 0 { rotation: 0; } 150 { rotation: 1; } } }").unwrap();
}

#[test]
fn inherit_keyword() {
    let m = parse(
        "style p { color: red inherit; } layout div { opacity: $v * 2 inherit; width: 5px; on load { color: blue inherit; } }",
    )
    .unwrap();
    let Item::Style(st) = &m.items[0] else {
        panic!()
    };
    let StyleItem::Prop(p) = &st.body[0] else {
        panic!()
    };
    assert!(p.inherit);
    let Item::Layout(l) = &m.items[1] else {
        panic!()
    };
    let (BodyItem::Prop(a), BodyItem::Prop(b)) = (&l.body[0], &l.body[1]) else {
        panic!()
    };
    assert!(a.inherit && matches!(a.value.kind, ExprKind::Binary(..)));
    assert!(!b.inherit);
    let BodyItem::On(t) = &l.body[2] else {
        panic!()
    };
    assert!(matches!(&t.actions[0], Action::Set(p) if p.inherit));
}

#[test]
fn then_emit_and_keyframe_emits() {
    let m = parse(
        r#"
animation a { keyframes { 0 { emit "start"; } 50% { scale: 2; emit $x if $y; } } }
layout div { on load { play a then emit "done" if true then play b then emit 1; } }
"#,
    )
    .unwrap();
    let Item::Animation(a) = &m.items[0] else {
        panic!()
    };
    assert_eq!(a.keyframes[0].emits.len(), 1);
    assert_eq!(a.keyframes[1].props.len(), 1);
    assert!(a.keyframes[1].emits[0].condition.is_some());

    let Item::Layout(l) = &m.items[1] else {
        panic!()
    };
    let BodyItem::On(t) = &l.body[0] else {
        panic!()
    };
    let Action::Play(p) = &t.actions[0] else {
        panic!()
    };
    let Some(Then::Emit(e, Some(next))) = p.then.as_deref() else {
        panic!()
    };
    assert!(e.condition.is_some());
    let Then::Play(b) = &**next else { panic!() };
    assert_eq!(b.animation.name, "b");
    assert!(matches!(b.then.as_deref(), Some(Then::Emit(_, None))));
}

#[test]
fn then_needs_play_or_emit() {
    let err = parse("layout div { on load { play none then wiggle; } }").unwrap_err();
    assert!(err.message.contains("`play` or `emit`"), "{}", err.message);
}

#[test]
fn and_groups() {
    let m = parse("layout div { on load { play a and play b then play c and play d; } }").unwrap();
    let Item::Layout(l) = &m.items[0] else {
        panic!()
    };
    let BodyItem::On(t) = &l.body[0] else {
        panic!()
    };
    let Action::Play(a) = &t.actions[0] else {
        panic!()
    };
    // `then` belongs to the last animation of the group.
    assert!(a.then.is_none());
    let b = a.and.as_deref().unwrap();
    assert_eq!(b.animation.name, "b");
    let c = then_play(b);
    assert_eq!(c.animation.name, "c");
    assert_eq!(c.and.as_deref().unwrap().animation.name, "d");
    assert!(parse("layout div { on load { play a and emit 1; } }").is_err());
}

#[test]
fn play_continue_in_any_order() {
    parse("layout div { on load { play a continue for 1s at 2; play b at 2 continue; } }").unwrap();
    assert!(parse("layout div { on load { play a continue continue; } }").is_err());
}

#[test]
fn compile_args_parse() {
    let m = parse(
        r#"
arg theme of ["a", "b"];
arg debug;
import "x" if @theme == "a";
def w if @debug { layout div; }
animation a if not @debug { keyframes { 0 { scale: 1; } } }
"#,
    )
    .unwrap();
    assert!(matches!(&m.items[0], Item::Arg(a) if a.values.is_some()));
    assert!(matches!(&m.items[1], Item::Arg(a) if a.values.is_none()));
    assert!(matches!(&m.items[2], Item::Import(_, Some(_), _)));
    assert!(matches!(&m.items[3], Item::Def(d) if d.condition.is_some()));
    assert!(matches!(&m.items[4], Item::Animation(a) if a.condition.is_some()));
    assert!(parse("layout p { text: @; }").is_err());
}

#[test]
fn widget_state() {
    let m = parse("def w { state n = 0; layout button { on load { set n = $n + 1; } } }").unwrap();
    let Item::Def(d) = &m.items[0] else { panic!() };
    assert!(matches!(d.body[0], BodyItem::State(_)));
    let BodyItem::Child(root) = &d.body[1] else {
        panic!()
    };
    let BodyItem::On(t) = &root.body[0] else {
        panic!()
    };
    assert!(matches!(&t.actions[0], Action::SetState(name, _) if name.name == "n"));

    // A property named `set` is still a property.
    parse("layout div { on load { set: 1; } }").unwrap();

    let err = parse("layout button { emit 1 on click; }").unwrap_err();
    assert!(err.message.contains("`on` block"), "{}", err.message);

    let err = parse("state x = 5;").unwrap_err();
    assert!(err.message.contains("def"), "{}", err.message);
    let err = parse("layout div { on load { set n: 1; } }").unwrap_err();
    assert!(err.message.contains("`=`"), "{}", err.message);
}
