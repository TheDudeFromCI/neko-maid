//! Rough performance checks. Run with:
//! `cargo test --release --test perf -- --ignored --nocapture`

use std::time::Instant;

use bevy::asset::AssetPlugin;
use bevy::prelude::*;
use neko_maid::prelude::*;

fn app_with(src: &str, vars: &[(&str, Value)]) -> (App, Entity) {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default(), NekoMaidPlugin));
    let asset = NekoMaidUI::from_source(src).unwrap();
    let handle = app
        .world_mut()
        .resource_mut::<Assets<NekoMaidUI>>()
        .add(asset);
    let mut tree = NekoUITree::new(handle);
    for (k, v) in vars {
        tree = tree.with_var(k, v.clone());
    }
    let e = app.world_mut().spawn(tree).id();
    app.update();
    app.update();
    (app, e)
}

fn bench(name: &str, app: &mut App, tree: Entity, mut f: impl FnMut(&mut NekoUITree, usize)) {
    // Baseline: an update with no changes.
    let n = 200;
    let t = Instant::now();
    for _ in 0..n {
        app.update();
    }
    let idle = t.elapsed() / n as u32;

    let t = Instant::now();
    for i in 0..n {
        f(&mut app.world_mut().get_mut::<NekoUITree>(tree).unwrap(), i);
        app.update();
    }
    let busy = t.elapsed() / n as u32;
    println!("{name}: {busy:?} per frame (idle frame: {idle:?})");
}

const STRESS: &str = r##"
var color = #ffffff;
var num = 20;
var count = 2000;
var unrelated = 0;
style p +bouncy { font-size: $num; }
style div +rainbow { background-color: $color; }
def item {
  input label = "x";
  layout div { class rainbow; padding: 2px; with p { class bouncy; text: $label; } }
}
layout div {
  with item for local i of 0..$count { label: "#" + $i; }
  with p { text: $unrelated; }
}
"##;

#[test]
#[ignore]
fn perf() {
    let (mut app, tree) = app_with(STRESS, &[]);
    let mut q = app.world_mut().query::<&NekoElement>();
    println!("elements: {}", q.iter(app.world()).count());

    bench("unrelated var (1 element)", &mut app, tree, |t, i| {
        t.set_var("unrelated", i)
    });
    bench("style var used by 2000 elements", &mut app, tree, |t, i| {
        t.set_var("num", 10 + (i % 10))
    });
    bench("two style vars x 2000 elements", &mut app, tree, |t, i| {
        t.set_var("num", 10 + (i % 10));
        t.set_var("color", Color::hsl(i as f32, 0.5, 0.5));
    });
    bench("event with no handlers", &mut app, tree, |t, i| t.emit(i));

    let (mut app, tree) = app_with(
        r#"
var items = [];
layout div {
  with p for local it of $items { text: $it.name; }
  with p { on event local e if starts_with($e, "found") { text: $e; } }
}
"#,
        &[(
            "items",
            Value::list((0..2000).map(|i| Value::dict([("name", Value::from(i))]))),
        )],
    );
    let base: Vec<Value> = (0..2000)
        .map(|i| Value::dict([("name", Value::from(i))]))
        .collect();
    bench(
        "replace 1 item of a 2000 item list",
        &mut app,
        tree,
        |t, i| {
            let mut v = base.clone();
            v[i % 2000] = Value::dict([("name", Value::from("changed"))]);
            t.set_var("items", Value::list(v));
        },
    );
    bench("event with a handler", &mut app, tree, |t, i| {
        t.emit(format!("found {i}"))
    });

    let t = Instant::now();
    let (_app, _tree) = app_with(STRESS, &[]);
    println!("build 2000 widgets (6000 entities): {:?}", t.elapsed());

    // Every frame is busy here, so the idle frame is the interesting number.
    let (mut app, tree) = app_with(
        r#"
animation spin { time: 1s; loop: true; keyframes { 0 { rotation: 0; } 1 { rotation: 360; } } }
animation pulse { time: 0.5s; loop: true; keyframes { 0 { scale: 1; } 0.5 { scale: 1.2; } 1 { scale: 1; } } }
layout div {
  with div for local i of 0..2000 { width: 4px; height: 4px; on load { play spin and play pulse; } }
}
"#,
        &[],
    );
    bench(
        "2000 elements x 2 looping animations",
        &mut app,
        tree,
        |_, _| {},
    );

    let (mut app, tree) = app_with(
        r#"
var w = 0;
animation settle { time: 0.5s; keyframes { 0 { width: current; } 1 { width: target; } } }
layout div {
  with div for local i of 0..2000 {
    height: 4px;
    width: $w * 1px target;
    on target-changed(width) { play settle continue; }
  }
}
"#,
        &[],
    );
    bench(
        "2000 target bars, target changing every frame",
        &mut app,
        tree,
        |t, i| t.set_var("w", i as f32),
    );
}
