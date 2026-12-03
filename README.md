<p align="center">
  <img src="docs/logo/option-1-maid-cat.svg" alt="NekoMaid logo option 1" width="160">
  <img src="docs/logo/option-2-code-cat.svg" alt="NekoMaid logo option 2" width="160">
  <img src="docs/logo/option-3-window-cat.svg" alt="NekoMaid logo option 3" width="160">
</p>
<p align="center"><sub>Logo candidates: 1 · Maid Cat &nbsp;|&nbsp; 2 · Code Cat &nbsp;|&nbsp; 3 · Window Cat</sub></p>

<h1 align="center">NekoMaid</h1>

<div align="center">

![Build Status](https://img.shields.io/github/actions/workflow/status/TheDudeFromCI/neko-maid/ci.yml)
![Downloads](https://img.shields.io/crates/d/neko-maid)
![Version](https://img.shields.io/crates/v/neko-maid)
![License](https://img.shields.io/crates/l/neko-maid)
![Stars](https://img.shields.io/github/stars/TheDudeFromCI/neko-maid?style=flat)
![Contributors](https://img.shields.io/github/contributors/TheDudeFromCI/neko-maid)

</div>

<p align="center">
<i>This Bevy crate provides a HTML/CSS-inspired asset language for creating UI in the Bevy game engine. Supports hot-reloading, dynamic layouts, and global style guides.</i>
</p>

---

## Overview

**Please note that this library is still in Alpha. Expect inconsistent API changes and delayed releases as the library continues to work towards a more stable state.**

`NekoMaid` is a Bevy plugin for building UI from hot-reloadable `.neko_ui`
files. The engine supplies raw data through variables and events, and the
`.neko_ui` files turn that data into visuals, keeping UI design out of the
game code.

```nekomaid
var status-effects = [];
var god-mode = false;

style p {
  font-size: 20px;
}

def effect {
  input name = "Unknown Effect";
  input color = #00AA33;

  layout p {
    text: $name;
    color: $color;
  }
}

layout div {
  width: 50%;
  margin: auto;

  with effect
      for local e of $status-effects
      if not $god-mode {
    name: $e.name;
  }

  with button {
    on click { emit "toggle god mode"; }
    with p { text: if $god-mode then "Mortal" else "God Mode"; }
  }
}
```

```rust
use bevy::prelude::*;
use neko_maid::prelude::*;

fn setup(asset_server: Res<AssetServer>, mut commands: Commands) {
    commands.spawn(Camera2d);
    commands.spawn(NekoUITree::new(asset_server.load("status.neko_ui")));
}

fn on_ui_event(mut events: MessageReader<NekoEvent>, mut trees: Query<&mut NekoUITree>) {
    for event in events.read() {
        let mut tree = trees.get_mut(event.tree).unwrap();
        let god_mode = tree.get_var("god-mode").is_some_and(Value::truthy);
        tree.set_var("god-mode", !god_mode);
    }
}
```

See [docs/Syntax.md](docs/Syntax.md) for the full language reference, and the
[examples](examples) folder for runnable examples:

```bash
cargo run --example hello
cargo run --example menu
cargo run --example status_effects
cargo run --example animations
cargo run --example inputs
cargo run --example board
cargo run --example slots
cargo run --example stress
cargo run --example world_ui
cargo run --example locale
cargo run --example themes
cargo run --example widgets
```

### Features

- Layouts, nested elements and global style guides with class selectors.
- Global variables set from the engine, and by the UI with `set`, plus local
  variables and expressions with lists, dicts, math, conditions and builtin
  functions.
- Reusable widgets with inputs, named outputs, and `state` that the
  widget's own `on` blocks can change with `set`, and that follows the
  variables given to it, so the engine can change it too.
- `if` conditions and `for` loops on elements, conditional classes and
  conditional styles.
- Native widgets: `div`, `p`, `span`, `img`, `button`, `slider`,
  `text-input` (single line or `multiline`) and `checkbox`.
- Built-in widgets, ready to import: `progress-bar`, `loading-spinner`,
  `tooltip`, `number-spinner`, `selector`, `dropdown`, `tree-view` and
  `scroll-pane` (`import "neko://dropdown";`).
- Widgets can use themselves, to draw nested data of any depth.
- Scroll panes with scrollbars, scrolled by mouse wheel, by the scrollbars
  and, with `drag-scroll: true`, by dragging.
- Pointer handling as in HTML: every element can be hovered and clicked,
  elements drawn on top block what is below, and transparent containers let
  the pointer through.
- Events in both directions: `emit` sends events to the engine, and `on
  event` reacts to events from the engine or the UI.
- `on` blocks for user interactions (`on click`, `on hover`, `on changed`,
  ...) and for presses elsewhere (`on down-outside`), to close menus and
  popups.
- Keyframe animations started by triggers (`load`, `event`, `changed`,
  `push`, `class-added`, `class-removed`, `animation-end`), which can emit
  events from keyframes and with `then emit`.
- Inherited properties: `opacity: $fade inherit;` passes a value down to
  every descendant that does not set its own.
- Targets: `width: $hp * 100% target;` sets where a property should be, and
  animations move it there with the `current` and `target` keywords.
- Several animations per element, on separate tracks.
- Metadata properties (`meta-*`) that are never drawn but can be animated,
  for example to make numbers count instead of jumping.
- Named elements (`id volume;`) that keep their state when they are
  removed and created again, or when the UI is rebuilt.
- Compile-time args (`arg theme of ["light", "dark"];`, `@theme`) with
  conditional imports, widgets and animations. Every combination is compiled
  when the file loads, so switching themes is instant.
- Common CSS property names, like `position`, `text-align` and
  `border-width`.
- UI floating in the 3D world, such as name plates and health bars, with
  `Neko3dUITree`.
- Hot reloading, including imported files. Variables set by the engine are
  kept across reloads.
- Fast updates: files are compiled into a dependency graph, so changing a
  variable only re-evaluates what depends on it.

### Goals

#### Primary Goals

- [x] Load UI Layouts from File
- [x] Load UI Style Guides from File
- [x] Hot-Reloading
- [x] Custom Widget Support
- [x] Global Theme

#### Secondary Goals

- [x] Widget state (`state` and `set`)

#### Widgets

- [x] Checkbox
- [x] Slider
- [x] Text Input
- [x] Text Area (`multiline: true`)
- [x] Scroll Pane (built-in, with scrollbars, opt-in drag scrolling)
- [x] Progress Bar (built-in)
- [x] Loading Spinner (built-in)
- [x] Tooltips (built-in)
- [x] Dropdown Menu (built-in)
- [x] Selector (built-in)
- [x] Number Spinner (built-in)
- [x] Tree View (built-in)
- [ ] 3D Element View
- [ ] File Selector (an optional Rust feature, with a matching widget)

## Installation

*(coming soon)*

This crate can be installed using:

```bash
cargo add neko-maid
```

### Version Support

| Bevy Version | NekoMaid Version |
| -----------: | ---------------: |
|         0.17 |            0.1.0 |
