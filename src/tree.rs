//! The public components and messages of NekoMaid.

use std::sync::Arc;

#[cfg(feature = "picking")]
use bevy::picking::Pickable;
use bevy::platform::collections::HashMap;
use bevy::prelude::*;

use crate::asset::NekoMaidUI;
use crate::compile::Program;
use crate::runtime::arena::Id;
use crate::runtime::{ElemState, Runtime};
use crate::value::Value;

/// The root of a NekoMaid UI tree.
///
/// Spawn this component with a handle to a `.neko_ui` asset to render it.
/// Global variables declared with `var` can be changed at any time with
/// [`NekoUITree::set_var`]; only the parts of the UI that depend on the
/// variable are updated.
///
/// ```no_run
/// # use bevy::prelude::*;
/// # use neko_maid::prelude::*;
/// fn setup(asset_server: Res<AssetServer>, mut commands: Commands) {
///     commands.spawn(Camera2d);
///     commands.spawn(
///         NekoUITree::new(asset_server.load("menu.neko_ui"))
///             .with_var("player-name", "Neko")
///             .with_var("health", 0.8),
///     );
/// }
///
/// fn update(mut trees: Query<&mut NekoUITree>, time: Res<Time>) {
///     for mut tree in &mut trees {
///         tree.set_var("time", time.elapsed_secs());
///     }
/// }
/// ```
///
/// The root node only holds the tree's elements: it is not drawn and, with
/// the `picking` feature, does not block picking, so a tree never hides the
/// world or other UI behind it from the mouse. Its elements are pickable as
/// usual.
#[derive(Component)]
#[cfg_attr(feature = "picking", require(Node, Pickable = Pickable::IGNORE))]
#[cfg_attr(not(feature = "picking"), require(Node))]
pub struct NekoUITree {
    /// The UI asset.
    asset: Handle<NekoMaidUI>,
    /// The running tree, once the asset is loaded.
    pub(crate) runtime: Option<Runtime>,
    /// Whether the tree must be rebuilt from its asset.
    pub(crate) needs_build: bool,
    /// Values set by the engine, by global slot of the current program. Kept
    /// so they survive hot reloads.
    engine_vars: Vec<Option<Value>>,
    /// Values set before the asset was loaded.
    pending_vars: HashMap<String, Value>,
    /// Events emitted before the asset was loaded.
    pending_events: Vec<Value>,
    /// The requested compile-time args.
    pub(crate) args: Vec<(String, Value)>,
    /// The compile-time args of the current program.
    pub(crate) built_args: Vec<(String, Value)>,
    /// The state of named elements, kept while there is no runtime.
    saved_elems: HashMap<Arc<str>, ElemState>,
}

impl NekoUITree {
    /// Creates a new tree for the given asset.
    pub fn new(asset: Handle<NekoMaidUI>) -> Self {
        Self {
            asset,
            runtime: None,
            needs_build: true,
            engine_vars: Vec::new(),
            pending_vars: HashMap::new(),
            pending_events: Vec::new(),
            args: Vec::new(),
            built_args: Vec::new(),
            saved_elems: HashMap::new(),
        }
    }

    /// Sets a compile-time arg, builder style.
    pub fn with_arg(mut self, name: &str, value: impl Into<Value>) -> Self {
        self.set_arg(name, value);
        self
    }

    /// Sets a compile-time arg declared with `arg`, such as the theme.
    ///
    /// Every combination of args is compiled when the asset loads, so this
    /// only picks another compiled program and rebuilds the UI from it.
    /// Engine-set variables and named element state are kept across the
    /// rebuild. A value that the UI does not allow is ignored with a warning.
    pub fn set_arg(&mut self, name: &str, value: impl Into<Value>) {
        let value = value.into();
        match self.args.iter_mut().find(|(n, _)| n == name) {
            Some((_, v)) if *v == value => return,
            Some((_, v)) => *v = value,
            None => self.args.push((name.to_string(), value)),
        }
        self.needs_build = true;
    }

    /// Returns the value of a compile-time arg set with
    /// [`NekoUITree::set_arg`]. Args that were never set use the default
    /// from the UI file.
    pub fn arg(&self, name: &str) -> Option<&Value> {
        self.args.iter().find(|(n, _)| n == name).map(|(_, v)| v)
    }

    /// Sets a global variable, builder style.
    pub fn with_var(mut self, name: &str, value: impl Into<Value>) -> Self {
        self.set_var(name, value);
        self
    }

    /// Returns the asset handle of this tree.
    pub fn asset(&self) -> &Handle<NekoMaidUI> {
        &self.asset
    }

    /// Returns whether the UI has been built.
    pub fn is_loaded(&self) -> bool {
        self.runtime.is_some()
    }

    /// Sets a global variable declared with `var`.
    ///
    /// Setting a variable to the value it already has is free. Otherwise, only
    /// the expressions, conditions, loops and properties that depend on the
    /// variable are re-evaluated on the next update.
    pub fn set_var(&mut self, name: &str, value: impl Into<Value>) {
        let value = value.into();
        let Some(rt) = &mut self.runtime else {
            self.pending_vars.insert(name.to_string(), value);
            return;
        };
        let Some(&slot) = rt.program.global_index.get(name) else {
            if rt.program.globals.iter().any(|g| &**g == name) {
                warn_once!(
                    "NekoMaid: `{name}` is declared with `local` and cannot be changed by the engine; use `var` instead"
                );
            } else {
                warn_once!("NekoMaid: the UI does not declare a global variable named `{name}`");
            }
            return;
        };
        if let Some(v) = self.engine_vars.get_mut(slot as usize) {
            *v = Some(value.clone());
        }
        rt.set_global(slot, value);
    }

    /// Gets the current value of a global variable. This includes top level
    /// `local` variables, which can be read but not set.
    pub fn get_var(&self, name: &str) -> Option<&Value> {
        match &self.runtime {
            Some(rt) => {
                let slot = rt.program.globals.iter().position(|g| &**g == name)?;
                rt.get_global(slot as u16)
            }
            None => self.pending_vars.get(name),
        }
    }

    /// Appends an item to a list variable, firing `on push` triggers.
    pub fn push_var(&mut self, name: &str, item: impl Into<Value>) {
        let mut list = match self.get_var(name) {
            Some(Value::List(l)) => l.clone(),
            _ => Arc::new(Vec::new()),
        };
        Arc::make_mut(&mut list).push(item.into());
        self.set_var(name, Value::List(list));
    }

    /// Emits an event to the UI, triggering its `on event` blocks.
    pub fn emit(&mut self, value: impl Into<Value>) {
        let value = value.into();
        match &mut self.runtime {
            Some(rt) => rt.emit(value),
            None => self.pending_events.push(value),
        }
    }

    /// Forces the tree to be rebuilt from its asset.
    pub fn rebuild(&mut self) {
        self.needs_build = true;
    }

    /// Returns the compiled program, once loaded.
    pub fn program(&self) -> Option<&Arc<Program>> {
        self.runtime.as_ref().map(|rt| &rt.program)
    }

    /// Returns the `$value` of an interactive element in this tree.
    pub fn element_value(&self, element: &NekoElement) -> Option<&Value> {
        self.runtime.as_ref()?.intrinsic(element.id)
    }

    /// Sets the `$value` of an interactive element in this tree, as if the
    /// user had changed it. Its `on changed` blocks run.
    pub fn set_element_value(&mut self, element: &NekoElement, value: impl Into<Value>) {
        if let Some(rt) = &mut self.runtime {
            rt.set_intrinsic(element.id, value.into());
        }
    }

    /// Rebuilds the runtime from a program, keeping engine-set variables.
    pub(crate) fn build(&mut self, program: Arc<Program>) {
        // Carry over variables from the previous program.
        let mut carried: Vec<(String, Value)> = Vec::new();
        if let Some(old) = &self.runtime {
            carried.extend(self.changed_vars(old));
        }
        carried.extend(self.pending_vars.drain());

        self.engine_vars = vec![None; program.globals.len()];
        // Named elements keep their state across the rebuild.
        let mut saved = std::mem::take(&mut self.saved_elems);
        if let Some(old) = &mut self.runtime {
            saved.extend(old.take_saved());
        }
        let mut rt = Runtime::with_saved(program, saved);
        for (name, value) in carried {
            if let Some(&slot) = rt.program.global_index.get(name.as_str()) {
                self.engine_vars[slot as usize] = Some(value.clone());
                rt.set_global(slot, value);
            } else {
                warn!("NekoMaid: the UI does not declare a global variable named `{name}`");
            }
        }
        for e in self.pending_events.drain(..) {
            rt.emit(e);
        }
        self.runtime = Some(rt);
        self.needs_build = false;
    }

    /// Removes the runtime, e.g. after the asset failed to load.
    pub(crate) fn clear(&mut self) {
        if let Some(mut old) = self.runtime.take() {
            self.saved_elems.extend(old.take_saved());
            for (name, v) in self.changed_vars(&old) {
                self.pending_vars.insert(name, v);
            }
        }
        self.engine_vars.clear();
    }

    /// The global variables that the engine or `set` changed, with their
    /// current values, whichever changed them last.
    fn changed_vars(&self, rt: &Runtime) -> Vec<(String, Value)> {
        (0..rt.program.globals.len())
            .filter(|&slot| {
                self.engine_vars.get(slot).is_some_and(Option::is_some)
                    || rt.set_globals.contains(&(slot as u16))
            })
            .filter_map(|slot| {
                let v = rt.get_global(slot as u16)?.clone();
                Some((rt.program.globals[slot].to_string(), v))
            })
            .collect()
    }
}

/// A component on every entity spawned by a NekoMaid tree.
#[derive(Component, Debug, Clone, Copy)]
pub struct NekoElement {
    /// The tree entity.
    pub(crate) tree: Entity,
    /// The element id within the tree.
    pub(crate) id: Id,
}

impl NekoElement {
    /// Returns the entity of the [`NekoUITree`] this element belongs to.
    pub fn tree(&self) -> Entity {
        self.tree
    }
}

/// Marks NekoMaid entities that the pointer passes through, because they or
/// an ancestor have `pointer-events: none` (and no closer ancestor has
/// `pointer-events: auto`).
///
/// These entities are never under the pointer: they do not get the `hover`
/// or `down` classes, do not run interaction triggers, do not scroll, and
/// do not hide the elements below them. They also have no
/// [`RelativeCursorPosition`](bevy::ui::RelativeCursorPosition), and, with
/// the `picking` feature, are not pickable, so the pointer reaches the world
/// or other UI behind them.
///
/// Apps that ask "is the pointer over the UI?" can leave these entities out:
///
/// ```no_run
/// # use bevy::prelude::*;
/// # use bevy::ui::RelativeCursorPosition;
/// # use neko_maid::prelude::*;
/// fn pointer_over_ui(
///     nodes: Query<&RelativeCursorPosition, (With<NekoElement>, Without<NekoPointerTransparent>)>,
/// ) -> bool {
///     nodes.iter().any(|c| c.cursor_over)
/// }
/// ```
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct NekoPointerTransparent;

/// A message sent when the UI emits an event, through `emit` statements.
///
/// ```no_run
/// # use bevy::prelude::*;
/// # use neko_maid::prelude::*;
/// fn on_ui_event(mut events: MessageReader<NekoEvent>) {
///     for event in events.read() {
///         if event.value == Value::from("start game") {
///             // ...
///         }
///     }
/// }
/// ```
#[derive(Message, Debug, Clone, PartialEq)]
pub struct NekoEvent {
    /// The tree that emitted the event.
    pub tree: Entity,
    /// The element that emitted the event, if it still exists.
    pub element: Option<Entity>,
    /// The emitted value.
    pub value: Value,
}
