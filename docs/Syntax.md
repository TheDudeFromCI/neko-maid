# NekoMaid UI Syntax

NekoMaid files (`.neko_ui`) describe a UI as a tree of elements. The engine
feeds data in through **global variables** and **events**, and the UI sends
data back through **emitted events**. All UI design stays in the `.neko_ui`
files, which are hot reloaded while the game runs.

Files are read from top to bottom. When two definitions conflict, the later
one wins.

- [Comments](#comments)
- [Values](#values)
- [Expressions](#expressions)
- [Variables](#variables)
- [Layouts](#layouts)
- [Styles](#styles)
- [Inheritance](#inheritance)
- [Named elements](#named-elements)
- [Classes](#classes)
- [Widgets](#widgets)
- [Conditions and Loops](#conditions-and-loops)
- [Native Widgets](#native-widgets)
- [Events](#events)
- [Triggers](#triggers)
- [Animations](#animations)
- [Targets](#targets)
- [Imports](#imports)
- [Built-in widgets](#built-in-widgets)
- [Compile-time args](#compile-time-args)
- [Properties](#properties)
- [Scrolling](#scrolling)
- [Functions](#functions)
- [Using NekoMaid from Rust](#using-nekomaid-from-rust)

## Comments

```nekomaid
// A line comment.

/* A block
   comment. */
```

## Values

| Type    | Examples                                  | Notes                                                       |
| ------- | ----------------------------------------- | ----------------------------------------------------------- |
| Number  | `12`, `0.13`, `-42.0`, `90deg`            | A decimal point must be preceded by a digit (`.1` is invalid). `deg` is just a number. |
| Pixels  | `50px`                                    |                                                             |
| Percent | `75.3%`                                   |                                                             |
| Time    | `1.5s`, `250ms`                           | Stored as a number of seconds.                              |
| Boolean | `true`, `false`                           |                                                             |
| Null    | `null`                                    | The absence of a value. Assigning `null` to a property leaves it unset. |
| Color   | `#abc`, `#abcd`, `#01ab23`, `#ab12cd34`   | 3, 4, 6 or 8 hex digits. CSS color names like `red` also work wherever a color is expected. |
| String  | `"Hello"`, `'single'`, `` `tick` ``, `auto` | Supports `\n`, `\t`, `\"` and `\\` escapes. A bare identifier is a string. |
| List    | `[1, "apple", 23px, [`nested`, #abc],]`   | Trailing commas are allowed.                                |
| Dict    | `{ color: #fff, width: 50%, "a key": 1 }` | Keys are identifiers or strings.                            |

Bare identifiers are strings, which is what makes `flex-direction: column;`
work. The words `true`, `false`, `null`, `not`, `and`, `or`, `is`, `if`,
`then` and `else` are reserved in expressions.

## Expressions

Anywhere a value is expected, an expression may be used.

```nekomaid
$scale * 12px                 // 12px when $scale is 1
"selected " + $value          // string concatenation
$enemies[0].name              // list and dict access
if $hp < 10 then red else white
not $god-mode and len($status-effects) > 0
0..5                          // [0, 1, 2, 3, 4]
1..=5                         // [1, 2, 3, 4, 5]
starts_with($e, "found")      // function call
```

Operators, from lowest to highest precedence:

| Operators                                  | Description                                   |
| ------------------------------------------ | --------------------------------------------- |
| `or`, `\|\|`                               | Logical or                                    |
| `and`, `&&`                                | Logical and                                   |
| `not`                                      | Logical not                                   |
| `==`, `is`, `!=`, `<`, `<=`, `>`, `>=`     | Comparison                                    |
| `..`, `..=`                                | Ranges, producing a list of numbers           |
| `+`, `-`                                   | Addition, subtraction, string and list concatenation |
| `*`, `/`, `%`                              | Multiplication, division, remainder           |
| `-`, `+`, `!`                              | Negation, logical not                         |
| `^`, `**`                                  | Power (right associative)                     |
| `.name`, `[index]`, `f(...)`               | Field access, indexing, function calls        |

Units follow simple rules: `px + px` is `px`, `px * number` is `px`,
`px / px` is a plain number, and a plain number combined with a unit takes
that unit. Mixing `px` and `%` is an error. Lists can be indexed with negative
numbers to count from the end, and reading a missing field or index gives
`null`.

Constant expressions are computed once when the file is loaded, and errors in
them are reported as compile errors.

## Variables

Variables are referenced with `$`. Variable names may contain dashes, so
write `$a - $b` with spaces. Most variables are read only: only global `var`s
and widget [`state`s](#state) can be changed, with `set` in `on` blocks.

### Global variables

Global variables receive data from the engine, which can change them at any
time. The value given is the default.

```nekomaid
var scale = 1.0;
var player = { name: "Neko", hp: 10 };
var doubled = $scale * 2;   // recomputed when $scale changes, unless it is set
```

The UI can change them too, with `set <name> = <value>;` in an `on` block,
anywhere in the file, including inside widgets. Whichever changed a variable
last wins, the engine or `set`, and the value is kept when the file is hot
reloaded. This is useful for state the whole UI shares, such as whether any
setting changed since the last save:

```nekomaid
var dirty = false;

def setting-checkbox {
  layout checkbox {
    on changed { set dirty = true; }
  }
}

layout div {
  with setting-checkbox;
  with setting-checkbox;
  with p { text: if $dirty then "Unsaved changes" else "Saved"; }
}
```

```rust
// After saving, the engine marks the settings as saved again. The next
// change to any checkbox sets it back to true.
tree.set_var("dirty", false);
```

A widget that sets a global needs the file it is used in to declare it,
just like a widget that reads one. When each use of a widget should change a
different variable, such as the music and the sound effects volume, set it
where the widget is used instead:

```nekomaid
var music = 0.5;
var sfx = 0.5;

def volume-slider { layout slider { min: 0; max: 1; } }

layout div {
  with volume-slider { value: $music; on changed local v { set music = $v; } }
  with volume-slider { value: $sfx;   on changed local v { set sfx = $v; } }
}
```

The engine does not hear about changes made with `set`. Read them with
`NekoUITree::get_var` when needed, or `emit` an event as well.

### Top level local variables

A `local` declared at the top level is a global that the engine cannot
change. Use it for derived values and constants shared by the whole file.

```nekomaid
var score = 0;

// Locals cannot be edited, so double is always twice the value of score.
local double = 2 * $score;

// Acts like a constant.
local magic-number = 3;
```

The engine can read these with `NekoUITree::get_var`, but `set_var` ignores
them with a warning. Like `var`, they are brought in by imports.

### Local variables

Local variables transform data. They can be declared in layouts, widgets and
styles, and are visible to everything inside the block, including children.
They can be declared in any order.

```nekomaid
layout p {
  local fs = 12px * $scale;
  font-size: $fs;

  // Variables cannot be reassigned.
  // fs = 14px;
}
```

## Layouts

Layout blocks draw elements to the screen.

```nekomaid
// Draw a red box.
layout div {
  background-color: red;
  width: 100px;
  height: 75%;
}
```

Elements are nested with `with` (or `layout`) to form hierarchies. A `;` can
replace an empty body.

```nekomaid
layout div {
  with p {
    text: "Hello, world.";
  }
  with div;
}
```

Property assignments use `name: value;`. If a property is assigned twice in a
block, the last assignment wins. Assigning `null` leaves the property unset,
so styles or defaults apply instead:

```nekomaid
layout p {
  color: if $selected then red else null;
}
```

## Styles

Style blocks set default property values for every element that matches
their selector.

```nekomaid
style p {
  color: black;
}

layout p {
  // Colored black.
  text: "A";
}

layout p {
  // Fields on the element always override styles.
  color: red;
  text: "B";
}
```

Styles apply to all elements regardless of where the layout is in the file.
When several styles set the same property, the one defined later in the file
wins, even if an earlier selector has more class conditions. For example,
the primary button below is gray because both styles match and the gray
rule comes last. Move the `button +primary` rule after `button` to give
primary buttons a blue background.

```nekomaid
style button +primary { background-color: blue; }
style button { background-color: gray; }

layout button { class primary; }
```

Property values in styles can use global variables and the style's own
`local` variables.

Properties are resolved in this order, highest priority first:

1. Values from a running animation. (The latest `play` wins.)
2. Values set by `on` blocks.
3. Fields of the element.
4. Matching styles, later ones first.
5. A value inherited from an ancestor. (See [Inheritance](#inheritance).)
6. The property's default.

A value marked `target` is not shown directly; see [Targets](#targets).

### Selectors

A selector is a widget name (or `*` for any widget), followed by required
classes (`+class`) and forbidden classes (`!class`). Nested `with` blocks
match direct children.

```nekomaid
// Any div
style div {
  // ...with any child that does not have the tooltip class...
  with * !tooltip {
    // ...whose child is a span with the name-slot class.
    with span +name-slot {
      font-size: 20px;
    }
  }
}
```

Styles can match custom widgets by name. Fields that are inputs of the
widget set the input. Other fields apply to the widget's root element.

### Conditional styles

```nekomaid
style effect if $god-mode {
  color: blue;
}
```

## Inheritance

Add `inherit` after a value to pass it down to every descendant that does not
set the property itself, directly or through a style.

```nekomaid
var fade = 1;

layout div {
  // The whole panel fades together.
  opacity: $fade inherit;

  with p { text: "Faded with the panel."; }
  with p {
    // Its own value wins.
    opacity: 1;
    text: "Always opaque.";
  }
}
```

`inherit` works anywhere a property is set: on elements, in styles, in `on`
blocks and in animation keyframes. An animation that sets a property with
`inherit` in any of its keyframes passes the animated value down.

```nekomaid
style div +dark-theme { color: white inherit; }

animation fade-out {
  time: 0.3s;
  keyframes {
    0 { opacity: 1 inherit; }
    1 { opacity: 0 inherit; }
  }
}
```

An element without its own value takes the value of the nearest ancestor
whose own value is marked `inherit`. Ancestors that set the property without
`inherit` are skipped, so in the example above, children of the "Always
opaque" paragraph would still fade with the panel. To change the value for a
whole branch, set it with `inherit` on the branch's root.

Widget inputs cannot be inherited. Inheritance follows the elements as they
are drawn, so children placed into a widget's output inherit from the
widget's elements around them.

## Named elements

`id` gives an element a unique name. A named element keeps its state when it
is removed and created again, whether by an `if` or by rebuilding the UI, such
as after changing a [compile-time arg](#compile-time-args) or a hot reload.

```nekomaid
layout div {
  with slider if $settings-open {
    id volume;
    min: 0;
    max: 100;
  }
}
```

What is kept:

- The `$value` of sliders, text inputs and checkboxes. It wins over the
  `value` property until that property changes.
- Properties set by `on` blocks.
- The shown values of properties marked [`target`](#targets).
- Keyboard focus across rebuilds, if the same id still belongs to an enabled
  text input in the same UI tree.

Running animations are not kept, and `on load` runs again. Ids must be unique
in a file, but different branches of a compile-time arg may reuse one. Since
there can be many of them, elements inside `for` loops and inside widget
definitions cannot have an id; give the id where the widget is used instead:

```nekomaid
with volume-slider { id music-volume; }
```

## Classes

Elements can have any number of classes. A class can be conditional.

```nekomaid
layout div {
  class enemy-stats;
  class flashing;

  local big-enough = $scale > 1.5;
  class big if $big-enough;
}
```

Elements also receive **native classes** automatically:

| Class      | When                                           |
| ---------- | ---------------------------------------------- |
| `hover`    | The pointer is over the element.               |
| `down`     | The pointer is pressed on the element.         |
| `focused`  | The element has keyboard focus (text inputs).  |
| `disabled` | The element's `disabled` property is true.     |

```nekomaid
style button +hover { background-color: #945710; }
style button +down { background-color: #8f7a65; }
style div +card +hover { border-color: white; }
```

### The pointer

As in HTML, the pointer is over the topmost element under it and all of that
element's ancestors. So a `div` stays hovered while the pointer is over a
button inside of it, and the button works as usual. A click on the button is
also a click on the `div`. Elements drawn over others, such as a dialog over
the rest of the UI, hide what is below them from the pointer, but never hide
their own ancestors, even when a descendant is drawn outside of its parent.

Only elements that draw something (a background color, an image or text),
react to the pointer (interactive widgets, and elements with a `hover` or
`down` style or an [interaction trigger](#triggers)), or scroll can be under
the pointer. Transparent containers, such as a full screen layout, let the
pointer through to whatever is below them. To make an invisible element catch
the pointer, such as a backdrop that closes a dialog, give it an `on click`
block or a nearly transparent background.

`pointer-events: none` lets the pointer through an element that would
otherwise catch it, such as a status label drawn over the game or a tooltip:

```nekomaid
layout div {
  class status-pill;
  pointer-events: none;   // the pointer reaches the board below
  background-color: #000000aa;
  with p { text: "Your turn"; }
}
```

As in CSS, the value applies to the element's descendants too, unless one of
them sets `pointer-events: auto` to catch the pointer again. Elements that
let the pointer through are never under it: they do not get the `hover` and
`down` classes, do not run interaction triggers, do not scroll, and do not
hide what is below them, whether NekoMaid elements, other Bevy UI, or the
world through Bevy picking. A click on them counts as a click outside of them
for `down-outside`. An ancestor that catches the pointer still counts as under
it while the pointer is over a descendant with `pointer-events: auto`.

From Rust, these elements have the `NekoPointerTransparent` component and no
`RelativeCursorPosition`. The `UnderPointer` resource lists the elements under
the pointer, so `under.is_empty()` tells whether the pointer is over the UI.
The built-in [`tooltip`](#built-in-widgets) uses `pointer-events: none`.

## Widgets

Widgets are reusable element hierarchies. They are not drawn directly; they
are constructors that can be used anywhere in place of a native element.

```nekomaid
def h1 {
  // Inputs are parameters. The value is the default.
  input text = "Header";

  // Locals can be used too.
  local math = 1 + 2;

  // Styles cannot be defined in widgets.

  // Widgets must have exactly one layout.
  layout p {
    font-size: 24px;
    text: $text;   // Inputs are used like any other variable.
  }
}

layout div {
  with h1 {
    // Inputs are assigned like any other field.
    text: "My Header";

    // Other fields are forwarded to the root element of the widget, and
    // override the widget's own fields.
    color: blue;
    margin: auto;
  }
}
```

Classes, `emit` statements and `on` blocks on a widget are also forwarded to
its root element. A widget's root layout can itself be another custom widget,
and forwarded fields can set that widget's inputs.

Inside of a widget, only globals, the widget's inputs and its locals are
visible. Variables from where the widget is used are not.

A widget can use itself, for example to draw nested data of any depth. Put
the inner use behind a `for` or `if` that eventually stops it:

```nekomaid
def outline-item {
  input item = null;

  layout div {
    with p { text: $item.name; }
    // Stops at items without children.
    with outline-item for local child of $item.children { item: $child; }
  }
}
```

Widgets nested more than 64 levels deep are not created, and a warning is
logged, so a widget that uses itself without stopping does not hang the game.

### State

A `state` is a variable of each use of a widget, that `on` blocks inside the
widget can change with `set`. It lets the elements of a widget act
together, such as buttons that change a number shown next to them:

```nekomaid
def number-spinner {
  input value = 0;
  state count = $value;

  layout div {
    with button {
      on click { set count = $count - 1; }
      with p { text: "-"; }
    }
    with p { text: $count; }
    with button {
      on click { set count = $count + 1; }
      with p { text: "+"; }
    }
  }
}

layout div {
  with number-spinner { value: 5; }
  with number-spinner;   // has its own count, starting at 0
}
```

States are declared at the top of a `def`, next to its inputs, and every use
of the widget has its own. Only `on` blocks inside the widget's `def` can
`set` its states. When a state and a global variable have the same name,
`$name` and `set name` inside the widget mean the state. Children given to the
widget from outside cannot see or set them, just like its inputs and locals.

#### Where the value comes from

The expression after `=` is not just a starting value: the state follows it.
A state has a value from two places, and the one that changed last wins:

1. Its expression. When the widget is created, and whenever the expression's
   value changes, the state takes that value.
2. `set`. It changes the state until the expression changes again.

This is the same rule as the `value` property of sliders, text inputs and
checkboxes.

It matters because an input is not a constant: where the widget is used, an
input can be given any expression, including global variables that the
engine changes. So the engine can control a widget, while the user can still
change it:

```nekomaid
var players = 2;

layout div {
  // Starts at 2. The buttons change it, and so does the engine.
  with number-spinner { value: $players; }
}
```

```rust
// Shows 4 right away, whatever the user had set it to.
tree.set_var("players", 4);
```

Setting the variable to the value it already has changes nothing, so the
user's choice is kept until the engine actually sends something new. To
keep the engine up to date, `emit` the new value whenever the user changes it,
and store it in the variable:

```nekomaid
def number-spinner {
  input value = 0;
  state count = $value;

  layout div {
    with button {
      on click {
        set count = $count + 1;
        emit { players: $count };   // `$count` is already the new value
      }
      with p { text: "+"; }
    }
    with p { text: $count; }
  }
}
```

```rust
fn on_ui_event(mut events: MessageReader<NekoEvent>, mut trees: Query<&mut NekoUITree>) {
    for event in events.read() {
        if let Some(players) = event.value.get("players") {
            trees.get_mut(event.tree).unwrap().set_var("players", players.clone());
        }
    }
}
```

#### Reacting to state

Anything that reads a state updates when it changes: properties, classes,
`if` and `for`, and `on changed($state)`. Actions after a `set` in the same
`on` block already see the new value. This makes states work well with
[targets](#targets) and animations. A section that opens and closes, with an
arrow that turns and a body that fades in:

```nekomaid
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
        // The arrow turns to where it should be, instead of jumping.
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
  with p { text: "Volume, controls, ..."; }
}
```

#### Keeping state

A widget used with an `id` keeps its states when it is removed and created
again, or when the UI is rebuilt, like the other [named element](#named-elements)
state. More than 4096 `set`s in one frame, as when an `on changed` sets the
state it watches, stop with a warning.

## Conditions and Loops

`with` (and top level `layout`) accepts `in`, `for` and `if` modifiers.

```nekomaid
var status-effects = [];
var god-mode = false;

def effect {
  input name = "Unknown Effect";
  input color = #00AA33;

  layout p {
    text: $name;
    color: $color;
  }
}

layout div {
  // One element per item. The `if` is checked for each item.
  with effect
      for local e of $status-effects
      if not $god-mode {
    name: $e.name;
  }

  with effect
      if $god-mode {
    name: "God Mode";
    color: white;
  }

  // Ranges work too.
  with p for local i of 0..3 {
    text: "Row " + $i;
  }
}
```

Loops update in place: when the list changes, existing elements are reused
and only the items that changed are re-evaluated. Elements are added or
removed at the end of the list.

## Native Widgets

| Widget       | Description                                                                             |
| ------------ | --------------------------------------------------------------------------------------- |
| `div`        | A container.                                                                            |
| `p`          | A block of text.                                                                        |
| `span`       | A text span. Must be a child of a `p`.                                                  |
| `img`        | An image.                                                                               |
| `button`     | A clickable container.                                                                  |
| `slider`     | A horizontal slider. `$value` is a number between `min` and `max`.                      |
| `text-input` | A text field. `$value` is the text. Single line unless `multiline` is true.            |
| `checkbox`   | A toggle. `$value` is a boolean.                                                        |

`slider`, `text-input` and `checkbox` expose their current state as the
`$value` variable inside their body and children. Setting the `value`
property changes it from the outside (for example, from a global variable),
and the user can change it through interaction.

A `text-input` with `multiline: true` is a text area: Enter starts a new
line, text wraps at the input's width (set `line-break` to change how), and
Ctrl+Enter (Cmd+Enter on macOS) submits. In a single line input, Enter
submits. Text that does not fit scrolls, keeping the end of the text, where
the cursor is, in view, unless the text area's `overflow` is set. (It acts
as if `scroll-follow: bottom` were set; `scroll-follow: false` stops it.)
It also shows a thin scrollbar while the text does not fit; set
`scrollbar-width` to change its width, or to 0 to hide it.

```nekomaid
layout slider {
  min: 0;
  max: 100;
  step: 1;
  value: $volume;

  with p { text: $value; }
}

layout checkbox {
  class checked if $value;
}
```

## Events

Events are values sent between the engine and the UI. They can be any type.

### Emitting events from the UI

`emit <value> [if <condition>];` inside an `on` block sends an event. Most
often, the block is one of the [interaction triggers](#triggers), which run
when the user does something to the element. Disabled elements do not react
to interactions.

```nekomaid
layout button {
  on click { emit "button pressed"; }
}

layout slider {
  on changed { emit "selected " + $value; }
}
```

Emitted events are sent to the engine as `NekoEvent` messages, and also
trigger the UI's own `on event` blocks.

### Receiving events

The engine can emit events to the UI with `NekoUITree::emit`. They trigger
`on event` blocks:

```nekomaid
layout p {
  on event local e
      if starts_with($e, "found") {
    text: $e;
    play fade-in;
  }
}
```

## Triggers

`on` blocks run actions when something happens.

```nekomaid
on <trigger> [local <name>] [if <condition>] {
  <property>: <value>;
  play <animation> [for <time>] [at <speed>] [loop <count>] [continue] [and play ...] [then play ... | then emit ...];
  emit <value> [if <condition>];
  set <variable> = <value>;       // a global `var`, or a `state` of the widget
}
```

| Trigger              | Fires when                                     | `local` value         |
| -------------------- | ---------------------------------------------- | --------------------- |
| `load`               | The element is created.                        | `null`                |
| `event`              | An event is emitted.                           | The event             |
| `class-added(name)`  | The class is added to the element.             | The class name        |
| `class-removed(name)`| The class is removed from the element.         | The class name        |
| `changed(expr)`      | The value of the expression changes. Also `change(expr)`. | The new value |
| `push(expr)`         | The list gets longer.                          | The last item         |
| `animation-end`      | An animation of the element ends. Also `animation-end(name)` for one animation. | The animation name |
| `animation-stop`     | An animation of the element stops for any reason: it ends, or it is stopped by `play none` or by being played again. Also `animation-stop(name)`. | The animation name |
| `property-changed(name)` | The property's shown value changes, including by animations. | The new value |
| `target-changed(name)` | The property's [target](#targets) changes. Animations do not change targets. | The new target |

The user's interactions with an element are triggers too. Their `local` is the
element's `$value`, for elements that have one, and `null` otherwise.

| Trigger   | Fires when                                                         | Works on |
| --------- | ------------------------------------------------------------------ | -------- |
| `down`    | The pointer was pressed on the element. Also `press`.               | Any element |
| `up`      | The pointer was released after pressing the element. Also `release`. | Any element |
| `click`   | The pointer was pressed and released over the element.             | Any element |
| `hover`   | The pointer entered the element. Also `enter`.                     | Any element |
| `leave`   | The pointer left the element.                                      | Any element |
| `changed` | The user changed the element's `$value`. (Without parentheses; `changed(expr)` watches an expression.) | `slider`, `text-input`, `checkbox` |
| `submit`  | Enter was pressed in a text input. Ctrl+Enter in a multiline one.  | `text-input` |
| `focus`   | The element gained keyboard focus.                                 | `text-input` |
| `blur`    | The element lost keyboard focus.                                   | `text-input` |
| `down-outside` | The pointer was pressed anywhere outside of the element and its descendants, even descendants drawn outside of its bounds. Also `press-outside`. | Any element |

`down-outside` closes menus and popups when the user presses elsewhere:

```nekomaid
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
      global-z-index: 100;   // drawn over the rest of the UI
      output;
    }
  }
}
```

Property assignments inside an `on` block are evaluated once when the trigger
fires, and override the element's fields until they are set again.

```nekomaid
layout div {
  on load {
    play idle;
  }

  on change($star) if $star {
    play rainbow;
  }

  on change($star) if not $star {
    play idle;
  }
}
```

## Animations

```nekomaid
layout div {
  on load {
    play spin
      for 1.5s
      then play none;
  }
}

animation spin {
  time: 0.25s;     // The duration of one cycle. Default: 1s.
  loop: true;      // Default: false.
  ease: linear;    // linear, ease-in, ease-out or ease-in-out.

  keyframes {
    0 {
      rotation: 0;
    }
    1 {
      rotation: 360;
    }
  }
}
```

Keyframe positions are plain numbers or percentages. Plain numbers can use
any scale: they are normalized so the smallest is the start of the animation
and the largest is the end, so `0, 5, 10` is the same as `0, 0.5, 1`.
Percentages are used as-is and must be between `0%` and `100%`, so
`50%, 100%` holds the first value for the first half of the animation.
Keyframes may be written in any order. Numbers, pixels,
percentages and colors are interpolated; other values switch at the keyframe.
Animated values override every other source of a property.

Each `play` starts the animation on a new track, so an element can run
several animations at once. When two tracks animate the same property, the
most recent `play` wins. Playing an animation that is already running
restarts it on a new track, so it wins over everything playing before it.
`play none` stops every track and restores the element's
normal property values. A finished animation holds its last frame until
another `play` covers it or `play none` stops it.

```nekomaid
on load { play spin; play pulse; }   // both run
```

`and` starts several animations at once, and a `then` after them waits for
the last one:

```nekomaid
play pulse and play glow then play fade-out;   // fade-out starts when glow ends
```

The options of `play` can be given in any order:

- `for <time>` plays for a number of real (wall clock) seconds, then moves
  on to `then`.
- `at <speed>` multiplies the animation's speed: `at 2` is twice as fast and
  `at 0.5` half as fast. It does not change how long `for` lasts.
- `loop <count>` plays exactly that many cycles, even if the animation does
  not normally loop.
- `continue` leaves the animation alone if it is already running, instead
  of restarting it. A `then` chain written with it replaces the running
  animation's chain; without one, the running animation keeps its own. A
  finished animation that holds its last frame starts again.

How long an animation plays before `then`:

| Animation            | With `for`                                        | Without `for`                          |
| -------------------- | ------------------------------------------------- | -------------------------------------- |
| Looping              | Plays as many cycles as fit in the time.          | Plays forever and never reaches `then`. |
| Not looping          | Plays once, then holds its last frame until the time runs out. | Plays once.                |
| With `loop <count>`  | Plays its cycles, then holds its last frame until the time runs out. | Plays its cycles.   |

An animation with nothing after it holds its last frame once it ends.

```nekomaid
play spinner for 1.5s at 1.5;
play fade-in at 0.5 then play pulse;
play pulse loop 2 then play idle;
```

### Events from animations

Animations can tell the engine, and the UI's own `on event` blocks, how far
along they are, in three ways.

`then emit` emits an event when the step before it ends. It can be
followed by more steps.

```nekomaid
play pop-out then emit "closed";
play shake then emit "shaken" if $loud then play idle;
```

`emit` inside a keyframe emits an event each time the animation reaches that
keyframe, including on every cycle of a looping animation. Positions count
eased time, so an emit fires together with the keyframe values it is written
with. Keyframe emits can use global variables.

```nekomaid
animation attack {
  time: 0.6s;
  keyframes {
    0 { translate-x: 0px; }
    40% { translate-x: 30px; emit "hit"; }
    100% { translate-x: 0px; }
  }
}
```

`on animation-end` runs when an animation of the element ends: when it
finishes its cycles, or when its `for` time runs out. It does not run for
looping animations without `for` or `loop`, or for animations that are
stopped early. Use `animation-end(name)` to react to a single animation;
`local` gives the name of the animation that ended.

`on animation-stop` runs whenever an animation stops for any reason: when it
ends (right after `animation-end`), when `play none` stops it, or when playing
it again restarts it. It runs once per run; an animation that ended and holds
its last frame does not stop again later.

```nekomaid
layout div {
  on load { play pop-in; }
  on animation-end(pop-in) { play idle; }
  on animation-end local name { emit "finished " + $name; }
}
```

## Targets

Marking a value with `target` sets where a property *should* be without
changing what is shown. Only animations move the shown value, so changes can
be animated with keyframes that read `current` and `target`:

```nekomaid
var hp = 1;

animation settle {
  time: 0.3s;
  ease: ease-out;
  keyframes {
    0 { width: current; }
    1 { width: target; }
  }
}

layout div {
  width: $hp * 100% target;
  on target-changed(width) { play settle; }
}
```

- A plain value (without `target`) sets both the shown value and the target,
  as usual.
- A value marked `target` only sets the target. Changing it never changes the
  shown value outside of an animation; nothing moves until an animation does.
- A property with no shown value yet, such as on a new element, starts out
  showing its target.
- When an animation lets go of a property whose value is marked `target`, the
  last animated value stays shown.

Inside keyframes:

| Keyword          | Value                                                              |
| ---------------- | ------------------------------------------------------------------ |
| `current`        | The value shown when the animation started.                        |
| `target`         | The property's target, read on every frame, so the animation follows it when it changes. |
| `current.<name>` | The shown value of another property when the animation started.    |
| `target.<name>`  | The target of another property, read on every frame.               |

```nekomaid
animation keep-shape {
  keyframes { 0 { height: target.width * 75%; } }
}
```

`on target-changed(name)` fires when a property's target changes, whether by
a plain value or one marked `target`, and `on property-changed(name)` when its
shown value changes, including on every frame an animation moves it. A plain
value changes both. Their `local` is the new value.

When a target changes often, such as a health bar that regenerates a little
every frame, use `play ... continue` so the animation is not restarted on
every change. Since `target` is read on every frame, the running animation
still ends at the latest target:

```nekomaid
animation trail {
  time: 0.8s;
  keyframes {
    0 { width: current; }
    40% { width: current; }   // hold for a moment, then slide
    100% { width: target; }
  }
}

layout div {
  width: $hp * 100% target;
  on target-changed(width) { play trail continue; }
}
```

Avoid playing an animation from `property-changed` of a property that the
animation itself moves: it would restart on every frame. NekoMaid stops such
loops and reports them.

The `target` flag can be combined with `inherit`, in either
order; children inherit the shown value.

## Imports

```nekomaid
import "theme";              // loads theme.neko_ui next to this file
import "widgets/buttons.neko_ui";
```

Imports bring in the global variables, styles, widgets and animations of
another file, as if they were written where the `import` is. Layouts of the
imported file are not drawn. When an imported file changes, files importing
it are reloaded.

## Built-in widgets

NekoMaid comes with ready-made widgets, written in NekoMaid itself. Import
them with the `neko://` prefix:

```nekomaid
import "neko://progress-bar";
import "neko://loading-spinner";
import "neko://tooltip";
import "neko://dropdown";

layout div {
  with progress-bar { value: $loaded; }   // 0 to 1, slides to new values
  with loading-spinner { size: 48px; color: #49f; }
  with button {
    with p { text: "Save"; }
    with tooltip { text: "Saves the game."; }
  }
  with dropdown {
    name: "resolution";
    options: ["1280x720", "1920x1080"];
    value: "1920x1080";
  }
}
```

| Import                    | Widget            | Inputs                                         |
| ------------------------- | ----------------- | ---------------------------------------------- |
| `neko://progress-bar`     | `progress-bar`    | `value` (0 to 1), `color`. Children are drawn centered on top of the bar. |
| `neko://loading-spinner`  | `loading-spinner` | `size`, `thickness`, `color`, `speed` (turns per second). |
| `neko://tooltip`          | `tooltip`         | `text`. Shown while the pointer is over its parent, which must be a `button`, `slider`, `text-input` or `checkbox`. Add the `neko-tooltip-below` class to show it below the parent. Children are drawn below the text. The pointer passes through it (`pointer-events: none`). |
| `neko://number-spinner`   | `number-spinner`  | `name`, `value`, `min`, `max`, `step`, `decimals`. A number with `-` and `+` buttons. |
| `neko://selector`         | `selector`        | `name`, `options`, `value`, `labels`. A row of options, one of which is selected. |
| `neko://dropdown`         | `dropdown`        | `name`, `options`, `value`, `labels`, `placeholder`. A button that opens a list of options. |
| `neko://scroll-pane`      | `scroll-pane`     | `vertical`, `horizontal`, `drag`, `follow` and `lock` (`top`, `bottom` or `null`, see `scroll-follow` and `scroll-lock`). A box whose content scrolls, with scrollbars. Its content keeps its size instead of shrinking to fit. |
| `neko://tree-view`        | `tree-view`       | `name`, `item`, `open`, `arrow-toggle` (only the arrow opens and closes branches; the rest of the line only selects). Items are dicts with a `label`, an optional `value` and optional `children`; branches open and close when pressed. |

The number spinner, selector, dropdown and tree view keep their value in a
[state](#state), and emit `{ name: <name>, value: <value> }` when the user
changes it (the tree view, when an item is pressed). Their `value` input
(`open` for the tree view) follows its expression, so
`with dropdown { value: $resolution; }` lets the engine change the choice
with `set_var`. `options` is a list of values, and
`labels` an optional dict of the text to show for each value, by value.
Give them an `id` to keep their value when the UI is rebuilt.

Their styles use classes that start with `neko-`, such as
`div +neko-progress-fill`. Styles written after the import win, so they can
be restyled freely. That also means a general style such as
`style button { ... }` written after the import overrides theirs too, so
prefer styles with a class of your own. See `src/widgets` for their source, and the `widgets`
example.

## Compile-time args

Compile-time args are settings that change how a file is compiled, such as
the theme or whether to show debug tools. Each arg lists the values it can
take; the first one is the default.

```nekomaid
arg theme of ["light", "dark", "sepia"];
arg debug;                       // the same as `arg debug of [false, true];`
```

Args are read with `@name`, anywhere an expression is allowed. Unlike
variables, they are constants: `if @theme == "dark" then ... else ...` and
`with div if @debug` are decided when the file is compiled.

```nekomaid
style p { color: if @theme == "dark" then white else black; }

layout div {
  with p if @debug { text: "FPS: " + $fps; }
}
```

Imports, widgets and animations can be included only for some values. Only
the active ones are part of the compiled UI, so different branches can define
the same names:

```nekomaid
import "themes/light" if @theme == "light";
import "themes/dark" if @theme == "dark";

def badge if @theme == "sepia" {
  layout p { text: "Old times"; }
}
```

These conditions, and the values of an arg, can only use compile-time args
and constants, not variables.

When a file loads, it is compiled once for every combination of its args, so
mistakes in any combination are reported right away. The engine picks the
combination for each tree:

```rust
NekoUITree::new(asset_server.load("menu.neko_ui")).with_arg("theme", "dark");
tree.set_arg("theme", "sepia");
```

Changing an arg rebuilds the UI from the already compiled version, which is
nearly free. Variables set by the engine are kept, but the state of elements
starts over: the contents of text inputs and sliders that are not bound to a
variable, running animations, and values set by `on` blocks. Store settings in
variables to keep them. A value that the file does not list is ignored with a
warning.

Every combination costs compile time and memory: more than 24 combinations
log a warning, and more than 99 are an error. Args declared in imported files
count too, and an arg declared in several files must list the same values
everywhere.

## Properties

Lengths accept pixels (`10px` or `10`), percentages (`50%`) and `auto`.

Common CSS names work too, and mean the same as their NekoMaid names:

| CSS name                                   | NekoMaid name                         |
| ------------------------------------------ | ------------------------------------- |
| `position`                                 | `position-type`                       |
| `text-align`                               | `justify`                             |
| `background`                               | `background-color`                    |
| `border-width`                             | `border-thickness`                    |
| `border-<side>-width`                      | `border-thickness-<side>`             |
| `border-<side>-color`                      | `border-color-<side>`                 |
| `border-<top/bottom>-<left/right>-radius`  | `border-radius-<top/bottom>-<left/right>` |

**Layout:** `display` (flex, grid, block, none), `box-sizing`,
`position-type` (relative, absolute), `overflow`, `overflow-x`, `overflow-y`
(visible, clip, hidden, scroll), `scrollbar-width`, `overflow-clip-margin`,
`overflow-clip-margin-box`, `left`, `top`, `right`, `bottom`, `width`,
`height`, `min-width`, `min-height`, `max-width`, `max-height`,
`aspect-ratio`, `z-index`, `global-z-index`, `visibility` (visible, hidden,
inherited), `pointer-events` (auto, none; see [the pointer](#the-pointer)).

`z-index` only orders an element among its siblings. `global-z-index` draws
the element, and its descendants, over or under the rest of the UI instead,
ordered by the value, such as for dropdown lists and dialogs. It also decides
which element is [under the pointer](#the-pointer). Leave it unset to keep the
element in its parent's order.

**Spacing:** `margin`, `padding` and `border-thickness`, plus their `-top`,
`-left`, `-right` and `-bottom` variants. `gap`, `row-gap`, `column-gap`.

**Flex and grid:** `flex-direction`, `flex-wrap`, `flex-grow`,
`flex-shrink`, `flex-basis`, `align-items`, `justify-items`, `align-self`,
`justify-self`, `align-content`, `justify-content`, `grid-auto-flow`.

**Colors and borders:** `background-color`, `border-color` (and `-top`,
`-left`, `-right`, `-bottom`), `border-radius` (and `-top-left`,
`-top-right`, `-bottom-left`, `-bottom-right`), `opacity` (0 to 1; multiplies
the element's own colors; add [`inherit`](#inheritance) to fade children too).

**Transform:** `rotation` (degrees), `scale`, `scale-x`, `scale-y`,
`translate-x`, `translate-y`.

**Text (`p`, `span`, `text-input`):** `text`, `color`, `font` (an asset
path), `font-size`, `line-height`, `font-smoothing` (none, antialiased),
`justify` (left, right, center, justified or justify), `line-break` (word, char,
word-or-char, nowrap).

**Images (`img`):** `src`, `tint`, `flip-x`, `flip-y`, `mode` (auto,
stretch, sliced, tiled), `slice-size` (and `-top`, `-left`, `-right`,
`-bottom`), `center-scale-mode`, `center-scale-stretch`, `sides-scale-mode`,
`sides-scale-stretch`, `max-corner-scale`, `tile-x`, `tile-y`,
`stretch-value`. `src` accepts an asset path string or a Bevy `Handle<Image>`
supplied by Rust. A missing or `null` source shows a transparent image.

**Interactive widgets:** `disabled`, `value`, `min`, `max`, `step`
(sliders), `thumb-color`, `thumb-size`, `thumb-radius` (sliders),
`placeholder`, `placeholder-color`, `max-length`, `multiline` (text inputs).

**Scrolling:** `drag-scroll`, `scrollbar-color`, `scrollbar-thumb-color`,
`scroll-follow`, `scroll-lock` (see [Scrolling](#scrolling)).

### Metadata properties

Properties whose names start with `meta-` are never drawn, and no built-in
property will ever use the prefix. Otherwise they work like any other
property: they can be set on elements, in styles and in `on` blocks, marked
`inherit` or `target`, animated and interpolated, and watched with
`property-changed` and `target-changed`.

They are useful for animating values that cannot be animated directly. Text,
for example, cannot be interpolated, but a number can:

```nekomaid
animation count {
  time: 0.5s;
  ease: ease-out;
  keyframes {
    0 { meta-hp: current; }
    1 { meta-hp: target; }
  }
}

layout p {
  text: $hp;                        // until the first change
  meta-hp: $hp target;
  on target-changed(meta-hp) { play count continue; }
  on property-changed(meta-hp) local shown { text: round($shown) + " HP"; }
}
```

Metadata properties can be read in keyframes (`current.meta-hp`,
`target.meta-hp`) and through the `local` of `property-changed` and
`target-changed`, but not in other expressions.

## Scrolling

An element with `overflow`, `overflow-x` or `overflow-y` set to `scroll`
clips its children and scrolls them with the mouse wheel. Hold Shift to
scroll sideways; an element that only scrolls sideways also scrolls sideways
with a plain wheel. The innermost element under the pointer scrolls first,
and once it reaches its end, the wheel scrolls the one around it.

Add `drag-scroll: true` to also scroll by pressing and dragging, as on a
touch screen. Dragging a slider inside of it moves the slider instead, and a
press that turned into a drag is not a click.

An element with an [`id`](#named-elements) keeps its scroll position when it
is removed and created again, or when the UI is rebuilt.

`scrollbar-width` (in pixels) adds room for scrollbars to the padding along
the edges that scroll, and draws them there. `scrollbar-color` colors the track, which
is transparent by default, and `scrollbar-thumb-color` the part that shows
where the view is. Dragging the thumb scrolls, and pressing the track moves
the thumb there. A scrollbar hides while everything fits.

```nekomaid
style div +log {
  height: 300px;
  flex-direction: column;
  overflow-y: scroll;
  scrollbar-width: 8;
  scrollbar-color: #ffffff14;
  scrollbar-thumb-color: #ffffff66;
}
```

`scroll-follow` scrolls to an edge whenever the content grows along it:
`bottom` for a log or chat whose newest lines come last, `top` for a list
whose newest items come first, and `left` or `right` for content that grows
sideways. It also starts there. `false` or `none` turns it off.

`scroll-lock` takes the same edges, but only follows while the view is
already at that edge, within a few pixels. A user who scrolled away to read
older lines is left where they are, and following starts again once they
scroll back to the edge. It suits chat logs. When both are set,
`scroll-lock` wins.

```nekomaid
layout div {
  height: 300px;
  flex-direction: column;
  overflow-y: scroll;
  scroll-follow: bottom;
  with p for local line of $chat { text: $line; }
}
```

The built-in [`scroll-pane`](#built-in-widgets) widget comes with all of this
set up.

```nekomaid
layout div {
  height: 300px;
  flex-direction: column;
  overflow-y: scroll;
  drag-scroll: true;

  with p for local line of $log { text: $line; }
}
```

## Functions

| Function | Description |
| -------- | ----------- |
| `len(x)` | Length of a string, list or dict. |
| `str(x)`, `num(x)`, `type(x)` | Convert to a string or number, or get the type name. |
| `default(x, fallback)` | `fallback` if `x` is null. |
| `upper(s)`, `lower(s)`, `trim(s)` | String case and whitespace. |
| `starts_with(s, p)`, `ends_with(s, p)`, `contains(x, item)` | Searching strings, lists and dict keys. |
| `replace(s, from, to)`, `split(s, sep)`, `join(list, sep)` | String manipulation. |
| `slice(x, start, end)`, `reverse(x)` | Sub-lists and sub-strings. |
| `keys(d)`, `values(d)` | Dict contents. |
| `fixed(n, digits)` | Formats a number with a fixed number of decimals. |
| `min(...)`, `max(...)`, `clamp(x, lo, hi)`, `abs`, `floor`, `ceil`, `round`, `sqrt` | Math. Units are kept. |
| `sin(deg)`, `cos(deg)`, `lerp(a, b, t)` | More math. |
| `px(n)`, `percent(n)` | Unit conversion. |
| `rgb(r, g, b)`, `rgba(r, g, b, a)`, `hsl(h, s, l)`, `hsla(h, s, l, a)` | Colors. `r`, `g`, `b` are 0-255, `a`, `s`, `l` are 0-1. |
| `alpha(color, a)`, `mix(a, b, t)` | Color manipulation. |

## Using NekoMaid from Rust

```rust
use bevy::prelude::*;
use neko_maid::prelude::*;

fn main() {
    App::new()
        .add_plugins(DefaultPlugins)
        .add_plugins(NekoMaidPlugin)
        .add_systems(Startup, setup)
        .add_systems(Update, (update_ui, read_events.after(neko_maid::NekoMaidSystems)))
        .run();
}

fn setup(asset_server: Res<AssetServer>, mut commands: Commands) {
    commands.spawn(Camera2d);
    commands.spawn(NekoUITree::new(asset_server.load("menu.neko_ui")).with_var("scale", 1.0));
}

fn update_ui(mut trees: Query<&mut NekoUITree>, time: Res<Time>) {
    for mut tree in &mut trees {
        // Cheap: only what depends on `$time` is updated.
        tree.set_var("time", time.elapsed_secs());
    }
}

fn read_events(mut events: MessageReader<NekoEvent>, mut trees: Query<&mut NekoUITree>) {
    for event in events.read() {
        info!("The UI said {}", event.value);
        if let Ok(mut tree) = trees.get_mut(event.tree) {
            tree.emit("found the event!"); // triggers `on event` in the UI
        }
    }
}
```

`Value` converts from numbers, strings, booleans, colors, image handles and
vectors. `Value::list`, `Value::dict`, `Value::px` and `Value::percent` build
the rest.
`NekoUITree::push_var` appends to a list variable, firing `on push` triggers.

### UI in the 3D world

`Neko3dUITree` draws a UI file in the 3D world, such as a health bar above an
entity's head. The UI file is written exactly like any other.

```rust
fn setup(asset_server: Res<AssetServer>, mut commands: Commands) {
    let goblin = commands.spawn((Mesh3d(/* ... */), Transform::default())).id();
    commands.spawn(
        Neko3dUITree::new(asset_server.load("hp_bar.neko_ui"))
            .following(goblin)              // or `.at(position)`
            .with_offset(Vec3::Y * 1.5)     // world space offset from the anchor
            .with_units_per_pixel(0.01)     // a 200px wide UI is 2 world units wide
            .with_scale_limits(0.5, 2.0)    // optional
            .with_var("name", "Goblin"),
    );
}
```

The UI is a billboard: it always faces the camera, and is moved and scaled
each frame to match its anchor's position, distance and the camera's field of
view. By default the bottom center of the UI sits on the anchor; change it
with `with_pivot`. The UI is drawn above the 3D scene and below screen space
UI, with closer trees above farther ones, and is hidden while its anchor is
behind the camera. A tree following an entity is despawned with it.

Spawning a `Neko3dUITree` also adds a `NekoUITree` to the same entity, so
variables and events work as usual through `Query<&mut NekoUITree>`. The UI is
projected with the active `Camera3d` with the highest order, excluding
`Neko3dView` cameras, unless one is set with `with_camera`.

Bevy's `overflow` clipping does not take the 3D UI's scale into account, so
avoid relying on clipping inside a 3D tree. See the `world_ui` example.

### 3D objects inside the UI

`Neko3dView` renders meshes to a transparent texture, so a template can
display a live 3D preview with an ordinary `img` element.

```rust
let view = Neko3dView::new(&mut images, UVec2::splat(256), 1);
commands.spawn((view.camera(), Transform::from_xyz(0.0, 0.0, 4.0)));
commands.spawn((Mesh3d(mesh), MeshMaterial3d(material), view.layers()));
commands.spawn(NekoUITree::new(asset_server.load("preview.neko_ui"))
    .with_var("preview", view.image()));
```

```nekomaid
var preview = null;
layout img {
  src: $preview;
  width: 160px;
  height: 160px;
}
```

Give each independent view a distinct nonzero render layer. Add `view.layers()`
to every mesh and light that belongs to it, including renderable children.
World cameras on layer 0 will only see objects on layer 0. If your world
cameras use custom layers, reserve separate layers for the views.

You can pass a list of handles and display them with `with img for local ...`.
Each view has its own camera and texture. Choose a texture size appropriate
for the display size and despawn a view's camera and scene entities when you
no longer need them.

For static thumbnails, use a fresh `Neko3dView` and call `spawn_once` with
the temporary scene's meshes and lights. The camera renders once the target,
visible meshes and their pipelines are ready. After the GPU completes the
frame, NekoMaid despawns the camera and scene and sends `Neko3dViewReady`.
Keep its `image` as an `img` source and reuse the layer for the next item.
The message identifies the capture by the `scene` entity returned by
`spawn_once`. Despawning that entity before completion cancels the capture.
For scenes spawned asynchronously, attach the completed hierarchy to the
temporary scene before render extraction. See `cargo run --example view_3d`
for an animated preview alongside two thumbnails that reuse the same layer.

### Performance

NekoMaid compiles each file into a dependency graph. Variable references are
resolved when the file loads, constant expressions are pre-computed, and
styles are indexed by widget name. At runtime, changing a variable only
re-evaluates the expressions that depend on it, in dependency order, and
stops wherever a value did not actually change. Only the Bevy components of
properties that changed are written. Setting a variable to its current value
costs nothing, and events only visit elements with `on event` blocks.
