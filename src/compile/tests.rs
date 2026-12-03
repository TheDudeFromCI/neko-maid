use super::*;
use crate::lang::parse;

fn compile_src(src: &str) -> Result<Program, NekoError> {
    compile(&parse(src).expect("parse error"))
}

fn err(src: &str) -> String {
    match compile_src(src) {
        Ok(_) => panic!("expected a compile error"),
        Err(e) => e.message,
    }
}

#[test]
fn full_example_compiles() {
    let src = r#"
var scale = 1.0;
var status-effects = [];
var god-mode = false;

style p { color: black; }
style div {
  with * !tooltip {
    with span +name-slot { font-size: 20px; }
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

def effect {
  input name = "Unknown Effect";
  input color = #00AA33;
  layout p {
    text: $name;
    color: $color;
  }
}

style effect if $god-mode { color: blue; }

def card {
  layout div {
    with div { output head; }
    with div { output body; }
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
  local fs = 12px * $scale;
  local big-enough = $scale > 1.5;
  class big if $big-enough;
  font-size: $fs;

  layout h1 {
    text: "My Header";
    color: blue;
  }

  with card {
    with p in head { text: "Head"; }
    with p in body { text: "Body"; }
  }

  with effect
      for local e of $status-effects
      if not $god-mode {
    text: $e.name;
  }

  on change($god-mode) if $god-mode {
    play spin for 1.5s then play none;
  }
}

layout button {
  on down { emit "pressed"; }
}

layout slider {
  on changed { emit "selected " + $value; }
}

layout p {
  on event local e if starts_with($e, "found") {
    text: $e;
  }
}
"#;
    let p = compile_src(src).unwrap();
    assert_eq!(p.globals.len(), 3);
    assert_eq!(p.widgets.len(), 3);
    assert_eq!(p.roots.len(), 4);
    assert_eq!(p.animations.len(), 1);

    // `text` on h1 is an input, `color` is forwarded.
    let root = &p.nodes[p.roots[0] as usize].elem;
    let h1 = root
        .children
        .iter()
        .find_map(|c| match c {
            ChildItem::Node(n) if matches!(p.nodes[*n as usize].elem.kind, ElemKind::Widget(0)) => {
                Some(&p.nodes[*n as usize].elem)
            }
            _ => None,
        })
        .unwrap();
    assert_eq!(h1.inputs.len(), 1);
    assert_eq!(h1.fields.len(), 1);
    assert_eq!(h1.fields[0].0, props::COLOR);

    // The style on `effect` binds the `color` input.
    let s = p.styles.iter().find(|s| s.widget == Some(1)).unwrap();
    assert_eq!(s.input_of, vec![Some(1)]);
}

#[test]
fn constants_are_folded() {
    let p = compile_src("layout div { width: 10px * 2 + 5; }").unwrap();
    let elem = &p.nodes[0].elem;
    assert_eq!(elem.fields[0].1, ExprSrc::Const(Value::Pixels(25.0)));
}

#[test]
fn locals_can_be_declared_in_any_order() {
    let p = compile_src(
        "var a = $b + 1; var b = 2; layout div { local y = $x * 2; local x = $a; width: $y; }",
    )
    .unwrap();
    assert_eq!(p.frames[0].init_order, vec![1, 0]);
}

#[test]
fn errors() {
    assert!(err("layout div { width: $nope; }").contains("unknown variable `$nope`"));
    assert!(err("layout nope;").contains("unknown widget `nope`"));
    assert!(err("layout div { on submit { emit 1; } }").contains("never fires"));
    assert!(err("layout button { on changed { emit 1; } }").contains("never fires"));
    assert!(err("layout button { on wiggle { emit 1; } }").contains("unknown trigger"));
    assert!(err("def a { layout b; } def b { layout a; }").contains("cannot contain themselves"));
    assert!(err("def a { layout div; } layout a { with p; }").contains("no default output"));
    assert!(
        err("def a { layout div { output x; } } layout a { with p in y; }")
            .contains("no output named `y`")
    );
    assert!(err("layout div { with p in head; }").contains("custom widgets"));
    assert!(err("layout div { output; }").contains("widget definitions"));
    assert!(err("layout div { local a = $b; local b = $a; }").contains("depends on itself"));
    assert!(err("layout div { width: nope(1); }").contains("unknown function"));
    assert!(err("layout div { width: max(); }").contains("arguments"));
    assert!(err("def a { style p { color: red; } layout div; }").contains("styles cannot"));
    assert!(err("def a { layout div; layout div; }").contains("exactly one layout"));
    assert!(err("def a { layout div if true; }").contains("root layout"));
    assert!(err("layout div { on load { play nope; } }").contains("unknown animation"));
    assert!(err("layout div { on class-added { } }").contains("class name"));
    assert!(err("layout div { width: 5px + 5%; }").contains("cannot apply"));
    assert!(err("var a = 1; var a = 2;").contains("already defined"));
    assert!(err("def div { layout p; }").contains("native widget"));
    assert!(err("layout div { local value = 1; local value = 2; }").contains("already defined"));
    assert!(err("layout div { text: $value; }").contains("slider"));
    assert!(
        err("def a { input size = 1; layout div; } layout a { size: 2 inherit; }")
            .contains("cannot be marked")
    );
    assert!(
        err("def a { input size = 1; layout div; } style a { size: 2 inherit; }")
            .contains("cannot be marked")
    );
    assert!(err("layout div { on animation-end(nope) { } }").contains("unknown animation"));
    assert!(
        err("animation a { keyframes { 0 { width: 5px target; } } }").contains("keyframes cannot")
    );
    assert!(err("layout div { on property-changed { } }").contains("property name"));
}

#[test]
fn widget_outputs_can_be_forwarded() {
    compile_src(
        r#"
def centered { layout div { output; } }
def card {
  layout centered {
    with div {
      with div { output header; }
      with div { output body; }
    }
  }
}
def wrapper { layout card { with p in header; output; } }
"#,
    )
    .unwrap_err();

    compile_src(
        r#"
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
"#,
    )
    .unwrap();
}

#[test]
fn styles_are_flattened_and_indexed() {
    let p = compile_src(
        r#"
style div {
  width: 1px;
  with * !tooltip {
    with span +name-slot { font-size: 20px; }
  }
}
style p +a { color: red; }
"#,
    )
    .unwrap();
    assert_eq!(p.styles.len(), 3);
    assert_eq!(p.styles[1].chain.len(), 3);
    assert_eq!(p.max_selector_depth, 3);
    let a = p.classes.iter().position(|c| &**c == "a").unwrap();
    assert!(p.selector_classes[a]);
}

#[test]
fn top_level_locals_are_read_only_globals() {
    let p = compile_src("var score = 0; local double = 2 * $score; local magic-number = 3; layout p { text: $double + $magic-number; }")
        .unwrap();
    assert_eq!(p.globals.len(), 3);
    assert_eq!(p.globals().collect::<Vec<_>>(), vec!["score"]);
    assert!(!p.global_index.contains_key("double"));
    assert!(err("var a = 1; local a = 2;").contains("already defined"));
    assert!(err("local a = $b; local b = $a;").contains("depends on itself"));
}

#[test]
fn play_speed_must_not_be_negative() {
    let anim = "animation a { keyframes { 0 { rotation: 0; } } }";
    assert!(
        err(&format!(
            "{anim} layout div {{ on load {{ play a at -1; }} }}"
        ))
        .contains("speed")
    );
    assert!(
        err(&format!(
            "{anim} layout div {{ on load {{ play a at fast; }} }}"
        ))
        .contains("speed")
    );
    compile_src(&format!(
        "{anim} var s = 2; layout div {{ on load {{ play a at $s; }} }}"
    ))
    .unwrap();
}

#[test]
fn play_loop_count_must_not_be_negative() {
    let anim = "animation a { keyframes { 0 { rotation: 0; } } }";
    assert!(
        err(&format!(
            "{anim} layout div {{ on load {{ play a loop -1; }} }}"
        ))
        .contains("loop")
    );
    compile_src(&format!(
        "{anim} layout div {{ on load {{ play a loop 2; }} }}"
    ))
    .unwrap();
}

#[test]
fn keyframes_are_normalized() {
    let positions = |src: &str| {
        compile_src(src).unwrap().animations[0]
            .keyframes
            .iter()
            .map(|k| k.0)
            .collect::<Vec<_>>()
    };
    let kf = |keys: &str| {
        let frames: String = keys
            .split(' ')
            .map(|k| format!("{k} {{ rotation: 0; }} "))
            .collect();
        format!("animation a {{ keyframes {{ {frames} }} }}")
    };
    assert_eq!(positions(&kf("0 5 10")), vec![0.0, 0.5, 1.0]);
    assert_eq!(positions(&kf("10 0 5")), vec![0.0, 0.5, 1.0]);
    assert_eq!(positions(&kf("0 0.25 1")), vec![0.0, 0.25, 1.0]);
    assert_eq!(positions(&kf("0% 50% 100%")), vec![0.0, 0.5, 1.0]);
    // Percentages are not normalized.
    assert_eq!(positions(&kf("50% 100%")), vec![0.5, 1.0]);
    assert_eq!(positions(&kf("25% 75%")), vec![0.25, 0.75]);
    // Plain numbers are normalized among themselves.
    assert_eq!(positions(&kf("2 4 50%")), vec![0.0, 0.5, 1.0]);
    assert_eq!(positions(&kf("100 200 300 500")), vec![0.0, 0.25, 0.5, 1.0]);
    assert_eq!(positions(&kf("7")), vec![0.0]);
}

#[test]
fn css_aliases() {
    let prog = compile(
        &parse("layout p { position: absolute; text-align: center; border-top-left-radius: 2px; }")
            .unwrap(),
    )
    .unwrap();
    let fields: Vec<_> = prog.nodes[0].elem.fields.iter().map(|(p, _)| *p).collect();
    assert_eq!(
        fields,
        vec![
            props::POSITION_TYPE,
            props::BORDER_RADIUS_TOP_LEFT,
            props::JUSTIFY
        ]
    );
}

#[test]
fn inherit_flags() {
    let prog = compile(
        &parse(
            "style div { color: red inherit; } layout div { opacity: 0.5 inherit; width: 5px; }",
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(prog.nodes[0].elem.inherit, vec![props::OPACITY]);
    assert_eq!(prog.styles[0].inherit, vec![props::COLOR]);
    assert!(prog.inherit_props[props::OPACITY.0 as usize]);
    assert!(prog.inherit_props[props::COLOR.0 as usize]);
    assert!(!prog.inherit_props[props::WIDTH.0 as usize]);
}

#[test]
fn meta_properties() {
    assert!(props::is_meta("meta-anything"));
    assert!(!props::is_meta("metal"));
    let prog = compile(&parse("layout div { meta-x: 1; }").unwrap()).unwrap();
    let (id, _) = &prog.nodes[0].elem.fields[0];
    assert_eq!(&*prog.props[id.0 as usize], "meta-x");
}

fn variants(src: &str) -> Vec<(Args, Arc<Program>)> {
    compile_variants(&parse(src).expect("parse")).expect("compile")
}

fn variant_err(src: &str) -> String {
    compile_variants(&parse(src).expect("parse"))
        .expect_err("should fail")
        .message
}

#[test]
fn compile_args_are_declared() {
    let args =
        declared_args(&parse("arg theme of [\"light\", \"dark\"]; arg debug;").unwrap()).unwrap();
    assert_eq!(
        args,
        vec![
            (
                Arc::from("theme"),
                vec![Value::from("light"), Value::from("dark")]
            ),
            (
                Arc::from("debug"),
                vec![Value::Bool(false), Value::Bool(true)]
            ),
        ]
    );
}

#[test]
fn every_combination_is_compiled() {
    let v = variants(
        r#"
arg theme of ["light", "dark"];
arg size of [1, 2, 3];
layout p { text: @theme + " " + @size; }
"#,
    );
    let combos: Vec<String> = v
        .iter()
        .map(|(a, _)| {
            a.iter()
                .map(|(_, v)| v.to_display_string())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect();
    // The first variant has every arg at its default.
    assert_eq!(
        combos,
        [
            "light 1", "light 2", "light 3", "dark 1", "dark 2", "dark 3"
        ]
    );
    // Args are constants, so the text is folded into each program.
    let text = |p: &Program| p.nodes[0].elem.fields[0].1.clone();
    assert_eq!(text(&v[4].1), ExprSrc::Const(Value::from("dark 2")));
}

#[test]
fn identical_variants_share_a_program() {
    let v = variants("arg unused; layout div;");
    assert_eq!(v.len(), 2);
    assert!(Arc::ptr_eq(&v[0].1, &v[1].1));
}

#[test]
fn conditional_definitions_may_share_names() {
    let v = variants(
        r#"
arg theme of ["arcade", "glass"];
local ink = if @theme == "arcade" then #ff00ff else #222222;
def button-face if @theme == "arcade" { layout p { text: "ARCADE"; } }
def button-face if @theme == "glass" { layout p { text: "glass"; } }
animation pop if @theme == "arcade" { keyframes { 0 { scale: 2; } } }
animation pop if @theme == "glass" { keyframes { 0 { scale: 1.1; } } }
style p if @theme == "glass" { color: $ink; }
layout button-face;
"#,
    );
    let (arcade, glass) = (&v[0].1, &v[1].1);
    let text = |p: &Program| p.widgets[0].root.fields[0].1.clone();
    assert_eq!(text(arcade), ExprSrc::Const(Value::from("ARCADE")));
    assert_eq!(text(glass), ExprSrc::Const(Value::from("glass")));
    assert_eq!(arcade.animations.len(), 1);
    // The style is left out when its condition is false.
    assert!(arcade.styles.is_empty());
    assert_eq!(glass.styles.len(), 1);
}

#[test]
fn compile_arg_errors() {
    assert!(
        variant_err("var x = 1; def a if $x == 1 { layout div; }").contains("compile-time args")
    );
    assert!(variant_err("layout p { text: @nope; }").contains("unknown compile-time arg `@nope`"));
    assert!(variant_err("arg a of [1, 2]; arg a of [1, 3];").contains("different values"));
    assert!(variant_err("arg a of [];").contains("at least one value"));
    assert!(variant_err("arg a of [1, 1];").contains("twice"));
    assert!(variant_err("var x = 1; arg a of [$x];").contains("constant list"));
    // Errors name the combination that failed.
    let e = variant_err(
        r#"
arg theme of ["ok", "broken"];
def w if @theme == "ok" { layout div; }
layout w;
"#,
    );
    assert!(
        e.contains("unknown widget `w`") && e.contains("@theme = \"broken\""),
        "{e}"
    );
    // 2^7 = 128 combinations is too many.
    let many = (0..7).map(|i| format!("arg a{i};")).collect::<String>();
    assert!(variant_err(&many).contains("too many combinations"));
}

#[test]
fn element_ids() {
    let prog =
        compile(&parse("def w { layout div; } layout div { id a; with w { id b; } }").unwrap())
            .unwrap();
    let root = &prog.nodes[prog.roots[0] as usize].elem;
    assert_eq!(root.id.as_deref(), Some("a"));
    assert!(err("layout div { id a; } layout p { id a; }").contains("already used"));
    assert!(err("layout div { with p for local i of 0..3 { id a; } }").contains("`for` loops"));
    assert!(
        err("layout div { with div for local i of 0..3 { with p { id a; } } }")
            .contains("`for` loops")
    );
    assert!(err("def w { layout div { id a; } } layout w;").contains("widget definitions"));
    assert!(err("layout div { id a; id b; }").contains("only have one"));
    // Different branches of a compile-time arg may reuse an id.
    compile_variants(
        &parse("arg t; def w if @t { layout div { with p; } } def w if not @t { layout p; } layout w { id x; }")
            .unwrap(),
    )
    .unwrap();
}

#[test]
fn widget_state_errors() {
    assert!(err("layout div { state a = 1; }").contains("top of a `def`"));
    assert!(err("def w { input a = 1; state a = 2; layout div; }").contains("already defined"));
    assert!(err("def w { state a = $a; layout div; }").contains("depends on itself"));
    // `set` changes states and global `var`s, and nothing else.
    compile_src("var g = 1; def w { layout div { on load { set g = 2; } } }").unwrap();
    compile_src("var g = 1; layout div { on load { set g = 2; } }").unwrap();
    assert!(err("layout div { on load { set g = 2; } }").contains("unknown variable `$g`"));
    assert!(err("local g = 1; layout div { on load { set g = 2; } }").contains("is a `local`"));
    assert!(
        err("def w { input i = 1; layout div { on load { set i = 2; } } }")
            .contains("cannot be changed")
    );
    assert!(
        err("layout div { local l = 1; on load { set l = 2; } }").contains("cannot be changed")
    );
    assert!(
        err("layout div for local x of [1] { on load { set x = 2; } }")
            .contains("cannot be changed")
    );
    // Children given to a widget cannot reach its states.
    assert!(
        err("def w { state s = 1; layout div { output; } } layout w { with div { on load { set s = 2; } } }")
            .contains("unknown variable `$s`")
    );
}
