//! The reactive runtime that turns a compiled [`Program`] into a live element
//! tree.
//!
//! Every variable, dynamic property, condition and loop source is a *cell* in
//! a dependency graph. When a global variable changes, only the cells that
//! (transitively) depend on it are re-evaluated, in height order so that
//! each cell is evaluated at most once per update. Cells whose value did not
//! change stop the propagation. The results are collected as a minimal set of
//! dirty `(element, property)` pairs plus structural changes, which the Bevy
//! layer then applies.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, VecDeque};
use std::sync::Arc;

use bevy::platform::collections::{HashMap, HashSet};
use bevy::prelude::*;
use smallvec::SmallVec;

pub(crate) mod arena;
mod build;
mod effects;
mod style;

#[cfg(test)]
mod tests;

use arena::{Arena, Id};

use crate::compile::expr::{CExpr, ExprSrc, eval};
use crate::compile::props::{InteractionKind, NativeKind, PropId};
use crate::compile::{PlayTpl, Program, TriggerKind, TriggerTpl};
use crate::value::Value;

/// A bound value source: a constant or a cell.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum BSrc {
    /// A constant.
    Const(Value),
    /// A cell.
    Cell(Id),
}

/// How a cell computes its value.
#[derive(Debug)]
pub(crate) enum CellKind {
    /// The value is set externally. (Globals, loop items, `$value`.)
    Source,
    /// The value is computed from an expression.
    Expr {
        /// The expression.
        expr: Arc<CExpr>,
        /// The cells for each of the expression's references.
        deps: SmallVec<[Id; 4]>,
    },
    /// A widget input, which takes its value from the usage site, a style or
    /// its default.
    Input {
        /// The realized element at the root of the widget.
        elem: Id,
        /// The widget.
        widget: u32,
        /// The input index.
        input: u16,
        /// The value assigned at the usage site.
        usage: Option<BSrc>,
        /// The default value.
        default: BSrc,
    },
}

/// A side effect triggered when a cell's value changes.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Effect {
    /// A property source of an element changed.
    ElemProp(Id, PropId),
    /// A style property changed.
    StyleProp(u32, PropId),
    /// A style condition changed.
    StyleCond(u32),
    /// A conditional class changed.
    ClassCond(Id, u16),
    /// An `if` modifier changed.
    If(Id),
    /// A `for` list changed.
    For(Id),
    /// A watched value of a `changed`/`push` trigger changed.
    Trigger(Id, u16),
    /// The expression of a widget `state` changed. Holds the state's cell,
    /// which takes the new value.
    State(Id),
}

/// A reactive value.
#[derive(Debug)]
pub(crate) struct Cell {
    /// The current value.
    pub value: Value,
    /// How the value is computed.
    pub kind: CellKind,
    /// The topological height. Cells only depend on lower cells.
    pub height: u32,
    /// Cells that depend on this one.
    pub dependents: Vec<Id>,
    /// Effects to run when this cell changes.
    pub effects: Vec<Effect>,
    /// Whether the cell is waiting in the update queue.
    pub queued: bool,
}

/// A runtime variable frame.
#[derive(Debug)]
pub(crate) struct Frame {
    /// The frame template.
    pub tpl: u32,
    /// The parent frame.
    pub parent: Option<Id>,
    /// The cell of each slot.
    pub slots: Vec<Id>,
}

/// An item of a realized children list.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum FragItem {
    /// An element.
    Elem(Id),
    /// A fragment whose items are spliced in.
    Frag(Id),
}

/// Something owned by a fragment, destroyed along with it.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Owned {
    /// A cell.
    Cell(Id),
    /// A frame.
    Frame(Id),
    /// An element.
    Elem(Id),
    /// A fragment.
    Frag(Id),
    /// A widget instance.
    Inst(Id),
}

/// The context in which a node is instantiated.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Ctx {
    /// The variable frame.
    pub frame: Id,
    /// The widget instance whose definition contains the node.
    pub inst: Option<Id>,
    /// The realized parent element. `None` for the tree root.
    pub parent: Option<Id>,
}

/// The kind of a fragment.
#[derive(Debug)]
pub(crate) enum FragKind {
    /// A fixed list of items.
    Static,
    /// An `if` modifier.
    If {
        /// The node.
        node: u32,
        /// The instantiation context.
        ctx: Ctx,
        /// The condition cell.
        cond: Id,
        /// Whether the content is shown.
        shown: bool,
    },
    /// A `for` modifier.
    For {
        /// The node.
        node: u32,
        /// The instantiation context.
        ctx: Ctx,
        /// The list cell.
        list: BSrc,
        /// The item cell of each iteration.
        items: Vec<Id>,
    },
}

/// A dynamic part of a children list.
#[derive(Debug)]
pub(crate) struct Frag {
    /// The kind.
    pub kind: FragKind,
    /// Things created for the current content.
    pub owned: Vec<Owned>,
    /// The realized items.
    pub items: Vec<FragItem>,
}

/// A widget instance, used to resolve `output` placeholders.
#[derive(Debug)]
pub(crate) struct Inst {
    /// The widget usage.
    pub usage: TplRef,
    /// The frame of the usage site.
    pub frame: Id,
    /// The instance containing the usage site.
    pub inst: Option<Id>,
    /// The number of widget instances this one is nested in, plus one.
    pub depth: u32,
}

/// A reference to an element template.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum TplRef {
    /// The element of a node.
    Node(u32),
    /// The root layout of a widget.
    Widget(u32),
}

/// A style candidate of an element.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Cand {
    /// The style.
    pub style: u32,
    /// Whether the style currently applies.
    pub active: bool,
    /// Whether the element is registered in the style's active list.
    pub registered: bool,
}

/// A custom widget level of an element.
#[derive(Debug, Clone)]
pub(crate) struct Level {
    /// The widget.
    pub widget: u32,
    /// The input cells.
    pub inputs: SmallVec<[Id; 4]>,
    /// The state cells, in the order of the widget's states.
    pub states: SmallVec<[Id; 2]>,
}

/// A bound trigger.
#[derive(Debug, Clone)]
pub(crate) struct BoundTrigger {
    /// The template.
    pub tpl: Arc<TriggerTpl>,
    /// The frame the trigger was declared in.
    pub frame: Id,
}

/// An animation track of an element. Each `play` starts a track; for each
/// property, the most recently started track wins.
#[derive(Debug, Clone)]
pub(crate) struct AnimState {
    /// A unique id, to find the track again after tracks change.
    pub id: u32,
    /// The animation, or `None` while waiting on `play none for ...`.
    pub anim: Option<u32>,
    /// Animation time since the animation started, scaled by `speed`.
    pub elapsed: f32,
    /// Real seconds since the animation started, for `for`.
    pub real: f32,
    /// The speed multiplier from `at`.
    pub speed: f32,
    /// The number of cycles from `loop`. Overrides the animation's `loop`.
    pub cycles: Option<f32>,
    /// The cycle duration.
    pub time: f32,
    /// Whether the animation loops.
    pub looping: bool,
    /// The easing function.
    pub ease: Ease,
    /// The keyframes, evaluated as far as possible when the track started.
    pub keyframes: Vec<(f32, Vec<(PropId, KfVal)>)>,
    /// The values the track currently sets.
    pub values: Vec<(PropId, Value)>,
    /// How long to play before moving on to the next queued animation.
    pub limit: Option<f32>,
    /// The steps queued with `then`.
    pub queue: VecDeque<ChainStep>,
    /// Whether the animation finished and is holding its last frame.
    pub finished: bool,
    /// The animated properties that are passed down to descendants.
    pub inherit: Vec<PropId>,
    /// How far keyframe emits have run, in eased cycles. Starts below 0 so
    /// that emits at position 0 run when the animation starts.
    pub emit_pos: f32,
}

/// A keyframe value.
#[derive(Debug, Clone)]
pub(crate) enum KfVal {
    /// A value computed when the track started.
    Fixed(Value),
    /// A value that reads `target`, computed on every frame. Holds the
    /// values of its other references, captured when the track started.
    Live(Arc<CExpr>, SmallVec<[Value; 4]>),
}

/// A step of a `play ... then ...` chain.
#[derive(Debug, Clone)]
pub(crate) enum ChainStep {
    /// Play an animation.
    Play(PlayStep),
    /// Play an animation together with the previous one. (`and play`)
    And(PlayStep),
    /// Emit an event.
    Emit {
        /// The value.
        value: ExprSrc,
        /// The condition.
        cond: Option<ExprSrc>,
        /// The frame the statement was declared in.
        frame: Id,
        /// The trigger's `local` binding, if any.
        arg: Option<(u32, Value)>,
    },
}

/// One evaluated step of a `play ... then play ...` chain.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PlayStep {
    /// The animation, or `None` for `play none`.
    pub anim: Option<u32>,
    /// The `for` duration in seconds.
    pub limit: Option<f32>,
    /// The `at` speed multiplier.
    pub speed: f32,
    /// The `loop` count.
    pub loops: Option<f32>,
    /// Whether to leave the animation alone if it is already running.
    pub cont: bool,
}

/// Easing functions.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Ease {
    /// Constant speed.
    Linear,
    /// Slow start.
    In,
    /// Slow end.
    Out,
    /// Slow start and end.
    InOut,
}

/// The saved state of a named element, kept while it does not exist and
/// across rebuilds. Properties are stored by name, since another compiled
/// program may number them differently.
#[derive(Debug, Clone, Default)]
pub(crate) struct ElemState {
    /// The `$value` of an interactive widget.
    pub value: Option<Value>,
    /// Properties set by `on` blocks, with their `inherit` and `target` flags.
    pub overrides: Vec<(Arc<str>, Value, bool, bool)>,
    /// The shown values of properties whose value is marked `target`.
    pub held: Vec<(Arc<str>, Value)>,
    /// The `state`s of the widgets the element is the root of, as
    /// `(widget, state, value)`.
    pub states: Vec<(Arc<str>, Arc<str>, Value)>,
    /// The scroll position of an element with `overflow: scroll`.
    pub scroll: Option<Vec2>,
}

/// A realized native element.
#[derive(Debug)]
pub(crate) struct Elem {
    /// The element's `id`, if it has one.
    pub id: Option<Arc<str>>,
    /// The Bevy entity, once spawned.
    pub entity: Option<Entity>,
    /// An internal child entity, like the thumb of a slider.
    pub internal: Option<Entity>,
    /// The native widget kind.
    pub native: NativeKind,
    /// The realized parent element.
    pub parent: Option<Id>,
    /// The widget names this element answers to in selectors.
    pub names: SmallVec<[u16; 2]>,
    /// The custom widget levels, outermost first.
    pub levels: SmallVec<[Level; 1]>,
    /// The current classes.
    pub classes: SmallVec<[u16; 4]>,
    /// Class declarations. A class is present if any of its declarations is
    /// unconditional or has a truthy condition.
    pub class_decls: SmallVec<[(u16, Option<Id>); 4]>,
    /// Native classes currently set. (hover, down, focused, disabled)
    pub native_classes: SmallVec<[u16; 2]>,
    /// Layout properties, sorted by id.
    pub fields: Vec<(PropId, BSrc)>,
    /// Properties assigned by `on` blocks.
    pub overrides: Vec<(PropId, Value)>,
    /// The fields marked `inherit`.
    pub inherit_fields: SmallVec<[PropId; 2]>,
    /// The `on` block assignments marked `inherit`.
    pub inherit_overrides: SmallVec<[PropId; 2]>,
    /// The fields marked `target`.
    pub target_fields: SmallVec<[PropId; 2]>,
    /// The `on` block assignments marked `target`.
    pub target_overrides: SmallVec<[PropId; 2]>,
    /// The shown values of properties whose value is marked `target`. Only
    /// animations change them.
    pub held: Vec<(PropId, Value)>,
    /// Properties set by the animation tracks, with the latest track's value.
    pub anim_values: Vec<(PropId, Value)>,
    /// The animated properties that are passed down to descendants.
    pub anim_inherit: SmallVec<[PropId; 2]>,
    /// The animation tracks, oldest first.
    pub tracks: Vec<AnimState>,
    /// `property-changed` and `target-changed` triggers: the property, the
    /// trigger, whether it watches the target, and the last seen value.
    pub prop_watch: SmallVec<[(PropId, u16, bool, Value); 1]>,
    /// The style candidates, sorted by style index.
    pub cands: Vec<Cand>,
    /// Properties that need to be re-applied.
    pub dirty: SmallVec<[PropId; 8]>,
    /// Whether the element is in the dirty list.
    pub in_dirty_list: bool,
    /// The realized children.
    pub children: Vec<FragItem>,
    /// `on` blocks.
    pub triggers: Vec<BoundTrigger>,
    /// The `$value` cell, for interactive widgets.
    pub intrinsic: Option<Id>,
    /// The last resolved `value` property.
    pub value_prop: Value,
    /// The scroll position, kept for named elements.
    pub scroll: Option<Vec2>,
}

/// An event emitted by the UI.
#[derive(Debug, Clone, PartialEq)]
pub struct OutgoingEvent {
    /// The entity of the element that emitted the event.
    pub entity: Option<Entity>,
    /// The event value.
    pub value: Value,
}

/// The maximum number of event dispatch rounds per update, guarding against
/// `on event` handlers that endlessly emit new events.
const MAX_EVENT_ROUNDS: usize = 64;

/// The maximum number of `property-changed` and `target-changed` triggers
/// fired per update, guarding against handlers that keep changing the
/// property they watch.
pub(crate) const MAX_PROPERTY_TRIGGERS: usize = 4096;

/// The maximum number of widget instances that can be nested in each other.
/// Guards against widgets that use themselves without a condition that
/// eventually stops them.
pub(crate) const MAX_WIDGET_DEPTH: u32 = 64;

/// The maximum number of widget states changed by `set` per update, guarding
/// against `on` blocks that keep setting a state that triggers them again.
pub(crate) const MAX_STATE_SETS: usize = 4096;

/// The live state of a NekoMaid UI tree.
pub(crate) struct Runtime {
    /// The program.
    pub program: Arc<Program>,
    /// All cells.
    pub cells: Arena<Cell>,
    /// All frames.
    pub frames: Arena<Frame>,
    /// All elements.
    pub elems: Arena<Elem>,
    /// All fragments.
    pub frags: Arena<Frag>,
    /// All widget instances.
    pub insts: Arena<Inst>,
    /// The global frame.
    pub global_frame: Id,
    /// Per style runtime data.
    pub styles: Vec<StyleRt>,
    /// The highest height of any style cell.
    pub max_style_height: u32,
    /// The top level items.
    pub root_children: Vec<FragItem>,
    /// The owner stack used while building fragments.
    pub owners: Vec<Vec<Owned>>,
    /// The update queue, ordered by height.
    pub queue: BinaryHeap<Reverse<(u32, u32, u32)>>,
    /// Effects waiting to run, with the cell's previous value.
    pub effects: Vec<(Effect, Value, Value)>,
    /// Elements with dirty properties.
    pub dirty_elems: Vec<Id>,
    /// Elements whose `value` or `disabled` property must be re-checked.
    pub behavior_dirty: Vec<Id>,
    /// Elements that were created since the last sync.
    pub spawned: Vec<Id>,
    /// Entities to despawn.
    pub despawned: Vec<Entity>,
    /// Parents whose children changed. `None` is the tree root.
    pub children_dirty: Vec<Option<Id>>,
    /// Elements listening for `on event`.
    pub event_handlers: Vec<(Id, u16)>,
    /// Elements listening for `on down-outside`.
    pub outside_handlers: Vec<(Id, u16)>,
    /// Events waiting to be dispatched to `on event` handlers.
    pub pending_events: VecDeque<Value>,
    /// `on load` triggers waiting to fire.
    pub pending_loads: Vec<(Id, u16)>,
    /// Elements with a running animation.
    pub animating: Vec<Id>,
    /// The next animation track id.
    pub next_track: u32,
    /// The live elements with an `id`.
    pub named: HashMap<Arc<str>, Id>,
    /// The state of named elements that do not exist right now.
    pub saved: HashMap<Arc<str>, ElemState>,
    /// Properties watched by `property-changed` that may have changed.
    pub prop_checks: Vec<(Id, PropId)>,
    /// `property-changed` and `target-changed` triggers fired this update.
    pub prop_fires: usize,
    /// Widget states changed by `set` this update.
    pub state_sets: usize,
    /// The slots of global variables that `set` changed, which are kept
    /// across rebuilds like the ones the engine sets.
    pub set_globals: HashSet<u16>,
    /// Events for the engine.
    pub outgoing: Vec<OutgoingEvent>,
    /// Evaluation errors that were already reported.
    pub reported: HashSet<String>,
}

/// Per style runtime data.
#[derive(Debug, Default)]
pub(crate) struct StyleRt {
    /// The property sources, parallel to the template's properties.
    pub props: Vec<BSrc>,
    /// The condition.
    pub cond: Option<BSrc>,
    /// Elements this style could match. Only tracked for dynamic conditions.
    pub cand_elems: Vec<Id>,
    /// Elements this style is active on. Only tracked for dynamic properties.
    pub active_elems: Vec<Id>,
    /// Whether any property is dynamic.
    pub has_dyn_props: bool,
}

impl Runtime {
    /// Creates a runtime and builds the initial tree.
    #[cfg(test)]
    pub fn new(program: Arc<Program>) -> Self {
        Self::with_saved(program, HashMap::new())
    }

    /// Creates a runtime, restoring the state of named elements as they are
    /// created.
    pub fn with_saved(program: Arc<Program>, saved: HashMap<Arc<str>, ElemState>) -> Self {
        let mut rt = Runtime {
            program: program.clone(),
            cells: Arena::default(),
            frames: Arena::default(),
            elems: Arena::default(),
            frags: Arena::default(),
            insts: Arena::default(),
            global_frame: Id::NULL,
            styles: Vec::new(),
            max_style_height: 0,
            root_children: Vec::new(),
            owners: vec![Vec::new()],
            queue: BinaryHeap::new(),
            effects: Vec::new(),
            dirty_elems: Vec::new(),
            behavior_dirty: Vec::new(),
            spawned: Vec::new(),
            despawned: Vec::new(),
            children_dirty: Vec::new(),
            event_handlers: Vec::new(),
            outside_handlers: Vec::new(),
            pending_events: VecDeque::new(),
            pending_loads: Vec::new(),
            animating: Vec::new(),
            next_track: 0,
            named: HashMap::new(),
            saved,
            prop_checks: Vec::new(),
            prop_fires: 0,
            state_sets: 0,
            set_globals: HashSet::new(),
            outgoing: Vec::new(),
            reported: HashSet::new(),
        };
        rt.build();
        rt.settle();
        rt
    }

    /// Reports an evaluation error once.
    pub fn report(&mut self, message: String) {
        if self.reported.len() < 256 && self.reported.insert(message.clone()) {
            warn!("NekoMaid: {message}");
        }
    }

    // ------------------------------------------------------------------
    // Cells
    // ------------------------------------------------------------------

    /// Records an owned object in the current owner.
    pub fn own(&mut self, o: Owned) {
        if let Some(top) = self.owners.last_mut() {
            top.push(o);
        }
    }

    /// Creates a source cell.
    pub fn new_source(&mut self, value: Value) -> Id {
        let id = self.cells.insert(Cell {
            value,
            kind: CellKind::Source,
            height: 0,
            dependents: Vec::new(),
            effects: Vec::new(),
            queued: false,
        });
        self.own(Owned::Cell(id));
        id
    }

    /// Creates an expression cell and evaluates it.
    pub fn new_expr(&mut self, expr: Arc<CExpr>, deps: SmallVec<[Id; 4]>) -> Id {
        let mut height = 0;
        for d in &deps {
            if let Some(c) = self.cells.get(*d) {
                height = height.max(c.height + 1);
            }
        }
        let value = self.eval_deps(&expr, &deps);
        let id = self.cells.insert(Cell {
            value,
            kind: CellKind::Expr {
                expr,
                deps: deps.clone(),
            },
            height,
            dependents: Vec::new(),
            effects: Vec::new(),
            queued: false,
        });
        for d in &deps {
            if let Some(c) = self.cells.get_mut(*d) {
                c.dependents.push(id);
            }
        }
        self.own(Owned::Cell(id));
        id
    }

    /// Evaluates an expression whose references are bound to cells.
    fn eval_deps(&mut self, expr: &CExpr, deps: &[Id]) -> Value {
        let cells = &self.cells;
        let get = |i: u16| {
            cells
                .get(deps[i as usize])
                .map(|c| c.value.clone())
                .unwrap_or_default()
        };
        match eval(&expr.root, &get) {
            Ok(v) => v,
            Err(e) => {
                self.report(e);
                Value::Null
            }
        }
    }

    /// Reads a bound source.
    #[inline]
    pub fn read(&self, src: &BSrc) -> Value {
        match src {
            BSrc::Const(v) => v.clone(),
            BSrc::Cell(c) => self
                .cells
                .get(*c)
                .map(|c| c.value.clone())
                .unwrap_or_default(),
        }
    }

    /// Reads a bound source by reference.
    #[inline]
    pub fn read_ref<'a>(&'a self, src: &'a BSrc) -> Option<&'a Value> {
        match src {
            BSrc::Const(v) => Some(v),
            BSrc::Cell(c) => self.cells.get(*c).map(|c| &c.value),
        }
    }

    /// Adds an effect to a cell.
    pub fn add_effect(&mut self, cell: Id, effect: Effect) {
        if let Some(c) = self.cells.get_mut(cell) {
            c.effects.push(effect);
        }
    }

    /// Adds a dependency edge.
    pub fn add_dependent(&mut self, cell: Id, dependent: Id) {
        if let Some(c) = self.cells.get_mut(cell)
            && !c.dependents.contains(&dependent)
        {
            c.dependents.push(dependent);
        }
    }

    /// Queues a cell for re-evaluation.
    pub fn mark_dirty(&mut self, id: Id) {
        if let Some(c) = self.cells.get_mut(id)
            && !c.queued
        {
            c.queued = true;
            self.queue.push(Reverse((c.height, id.idx, id.generation)));
        }
    }

    /// Sets the value of a source cell, propagating the change.
    pub fn set_source(&mut self, id: Id, value: Value) {
        let Some(c) = self.cells.get_mut(id) else {
            return;
        };
        if c.value == value {
            return;
        }
        c.kind = CellKind::Source;
        let old = std::mem::replace(&mut c.value, value);
        self.changed(id, old);
    }

    /// Notifies dependents and effects that a cell changed.
    fn changed(&mut self, id: Id, old: Value) {
        let c = &mut self.cells[id];
        let mut dependents = std::mem::take(&mut c.dependents);
        let mut effects = std::mem::take(&mut c.effects);
        let new = c.value.clone();

        dependents.retain(|d| self.cells.contains(*d));
        for d in &dependents {
            self.mark_dirty(*d);
        }
        effects.retain(|e| self.effect_alive(e));
        for e in &effects {
            self.effects.push((e.clone(), old.clone(), new.clone()));
        }
        if let Some(c) = self.cells.get_mut(id) {
            dependents.append(&mut c.dependents);
            c.dependents = dependents;
            effects.append(&mut c.effects);
            c.effects = effects;
        }
    }

    /// Recomputes a cell's value.
    fn compute(&mut self, id: Id) -> Option<Value> {
        let c = self.cells.get(id)?;
        match &c.kind {
            CellKind::Source => None,
            CellKind::Expr { expr, deps } => {
                let (expr, deps) = (expr.clone(), deps.clone());
                Some(self.eval_deps(&expr, &deps))
            }
            CellKind::Input {
                elem,
                widget,
                input,
                usage,
                default,
            } => {
                if let Some(u) = usage {
                    let v = self.read(u);
                    if !v.is_null() {
                        return Some(v);
                    }
                }
                if let Some(v) = self.style_input(*elem, *widget, *input) {
                    return Some(v);
                }
                Some(self.read(default))
            }
        }
    }

    /// Runs the update queue until no cells or effects are pending.
    pub fn propagate(&mut self) {
        loop {
            while let Some(Reverse((_, idx, generation))) = self.queue.pop() {
                let id = Id { idx, generation };
                let Some(c) = self.cells.get_mut(id) else {
                    continue;
                };
                c.queued = false;
                let Some(new) = self.compute(id) else {
                    continue;
                };
                let c = &mut self.cells[id];
                if c.value == new {
                    continue;
                }
                let old = std::mem::replace(&mut c.value, new);
                self.changed(id, old);
            }

            if self.effects.is_empty()
                && self.behavior_dirty.is_empty()
                && self.prop_checks.is_empty()
            {
                break;
            }
            let effects = std::mem::take(&mut self.effects);
            for (e, old, new) in effects {
                self.run_effect(e, old, new);
            }
            let behavior = std::mem::take(&mut self.behavior_dirty);
            for e in behavior {
                self.update_behavior(e);
            }
            let checks = std::mem::take(&mut self.prop_checks);
            for (e, p) in checks {
                self.check_property_changed(e, p);
            }
        }
    }

    /// Propagates changes, then fires pending triggers and events until the
    /// tree is stable.
    pub fn settle(&mut self) {
        self.propagate();
        let mut rounds = 0;
        loop {
            let loads = std::mem::take(&mut self.pending_loads);
            for (e, t) in loads {
                self.fire_trigger(e, t, Value::Null);
            }
            if let Some(ev) = self.pending_events.pop_front() {
                rounds += 1;
                if rounds > MAX_EVENT_ROUNDS {
                    self.report("too many events emitted in a single frame; are `on event` handlers emitting events in a loop?".into());
                    self.pending_events.clear();
                } else {
                    self.dispatch_event(ev);
                }
            }
            self.propagate();
            if self.pending_loads.is_empty() && self.pending_events.is_empty() {
                break;
            }
        }
    }

    // ------------------------------------------------------------------
    // Frames and expressions
    // ------------------------------------------------------------------

    /// Finds the cell of a variable reference, starting at `frame`.
    pub fn lookup(&self, frame: Id, frame_tpl: u32, slot: u16) -> Option<Id> {
        let mut f = frame;
        loop {
            let fr = self.frames.get(f)?;
            if fr.tpl == frame_tpl {
                return fr.slots.get(slot as usize).copied();
            }
            f = fr.parent?;
        }
    }

    /// Binds an expression in a frame, creating a cell if it is dynamic.
    pub fn bind(&mut self, src: &ExprSrc, frame: Id) -> BSrc {
        match src {
            ExprSrc::Const(v) => BSrc::Const(v.clone()),
            ExprSrc::Dyn(e) => {
                let mut deps = SmallVec::new();
                for r in &e.refs {
                    deps.push(self.lookup(frame, r.frame, r.slot).unwrap_or(Id::NULL));
                }
                BSrc::Cell(self.new_expr(e.clone(), deps))
            }
        }
    }

    /// Binds an expression, always returning a cell.
    pub fn bind_cell(&mut self, src: &ExprSrc, frame: Id) -> Id {
        match self.bind(src, frame) {
            BSrc::Cell(c) => c,
            BSrc::Const(v) => self.new_source(v),
        }
    }

    /// Evaluates an expression once, in a frame, with an optional trigger
    /// argument.
    pub fn eval_in(&mut self, src: &ExprSrc, frame: Id, arg: Option<(u32, &Value)>) -> Value {
        match src {
            ExprSrc::Const(v) => v.clone(),
            ExprSrc::Dyn(e) => {
                let mut vals: SmallVec<[Value; 4]> = SmallVec::new();
                for r in &e.refs {
                    let v = match arg {
                        Some((af, v)) if af == r.frame => v.clone(),
                        _ => self
                            .lookup(frame, r.frame, r.slot)
                            .and_then(|c| self.cells.get(c))
                            .map(|c| c.value.clone())
                            .unwrap_or_default(),
                    };
                    vals.push(v);
                }
                match eval(&e.root, &|i| vals[i as usize].clone()) {
                    Ok(v) => v,
                    Err(err) => {
                        self.report(err);
                        Value::Null
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------------
    // Public API used by the Bevy layer
    // ------------------------------------------------------------------

    /// Sets a global variable by slot.
    pub fn set_global(&mut self, slot: u16, value: Value) {
        if let Some(cell) = self.frames[self.global_frame]
            .slots
            .get(slot as usize)
            .copied()
        {
            self.set_source(cell, value);
        }
    }

    /// Gets a global variable by slot.
    pub fn get_global(&self, slot: u16) -> Option<&Value> {
        let cell = *self.frames[self.global_frame].slots.get(slot as usize)?;
        self.cells.get(cell).map(|c| &c.value)
    }

    /// Queues an event for `on event` handlers.
    pub fn emit(&mut self, value: Value) {
        self.pending_events.push_back(value);
    }

    /// Advances animations and settles all pending changes.
    pub fn update(&mut self, dt: f32) {
        self.prop_fires = 0;
        self.state_sets = 0;
        if !self.animating.is_empty() {
            self.tick_animations(dt);
        }
        self.settle();
    }

    /// Returns whether the element is alive and not disabled.
    pub fn is_enabled(&self, elem: Id) -> bool {
        let Some(e) = self.elems.get(elem) else {
            return false;
        };
        let disabled = self
            .program
            .native_class(crate::compile::props::native_class::DISABLED);
        !e.native_classes.contains(&disabled)
    }

    /// Sets or clears a native class (`hover`, `down`, `focused`).
    pub fn set_native_class(&mut self, elem: Id, class: &str, on: bool) {
        let id = self.program.native_class(class);
        let Some(e) = self.elems.get_mut(elem) else {
            return;
        };
        let has = e.native_classes.contains(&id);
        if has == on {
            return;
        }
        if on {
            e.native_classes.push(id);
        } else {
            e.native_classes.retain(|c| *c != id);
        }
        self.refresh_class(elem, id);
    }

    /// The width of an element's scrollbars, in logical pixels: its
    /// `scrollbar-width`, or for text areas, a thin default.
    pub fn scrollbar_width(&self, elem: Id) -> f32 {
        use crate::compile::props as p;
        match self.resolve(elem, p::SCROLLBAR_WIDTH) {
            Some(v) => v.as_f32().unwrap_or(0.0).max(0.0),
            None => {
                let text_area = self
                    .elems
                    .get(elem)
                    .is_some_and(|e| e.native == NativeKind::TextInput)
                    && self.resolve(elem, p::MULTILINE).is_some_and(Value::truthy);
                if text_area { 6.0 } else { 0.0 }
            }
        }
    }

    /// Whether an element reacts to the pointer: interactive widgets, and
    /// other elements that use the `hover` and `down` classes or interaction
    /// triggers.
    pub fn wants_pointer(&self, elem: Id) -> bool {
        let Some(e) = self.elems.get(elem) else {
            return false;
        };
        if e.native.is_interactive() {
            return true;
        }
        let hover = self
            .program
            .native_class(crate::compile::props::native_class::HOVER);
        let down = self
            .program
            .native_class(crate::compile::props::native_class::DOWN);
        let selected = |c: u16| {
            self.program
                .selector_classes
                .get(c as usize)
                .copied()
                .unwrap_or(false)
        };
        selected(hover)
            || selected(down)
            || e.triggers.iter().any(|t| match t.tpl.kind {
                TriggerKind::Interaction(_) | TriggerKind::DownOutside => true,
                TriggerKind::ClassAdded(c) | TriggerKind::ClassRemoved(c) => {
                    c == hover || c == down
                }
                _ => false,
            })
    }

    /// Fires the `down-outside` triggers of every element that is not
    /// `inside`, which is given the element's entity.
    pub fn down_outside(&mut self, inside: impl Fn(Entity) -> bool) {
        let elems = &self.elems;
        self.outside_handlers.retain(|(e, _)| elems.contains(*e));
        let fired: Vec<(Id, u16)> = self
            .outside_handlers
            .iter()
            .filter(|(e, _)| !self.elems[*e].entity.is_some_and(&inside))
            .copied()
            .collect();
        for (elem, t) in fired {
            self.fire_trigger(elem, t, Value::Null);
        }
    }

    /// Fires the `on` blocks of an element for an interaction. Their
    /// `local` is the element's `$value`, if it has one.
    pub fn interact(&mut self, elem: Id, kind: InteractionKind) {
        let Some(e) = self.elems.get(elem) else {
            return;
        };
        let fired: SmallVec<[u16; 2]> = e
            .triggers
            .iter()
            .enumerate()
            .filter(|(_, t)| t.tpl.kind == TriggerKind::Interaction(kind))
            .map(|(i, _)| i as u16)
            .collect();
        if fired.is_empty() {
            return;
        }
        let arg = self.intrinsic(elem).cloned().unwrap_or_default();
        for t in fired {
            self.fire_trigger(elem, t, arg.clone());
        }
    }

    /// Saves the state of every named element and returns all saved states,
    /// to carry them over to a rebuilt runtime.
    pub fn take_saved(&mut self) -> HashMap<Arc<str>, ElemState> {
        let named: Vec<(Arc<str>, Id)> = self.named.iter().map(|(k, v)| (k.clone(), *v)).collect();
        for (id, elem) in named {
            let state = self.elem_state(elem);
            self.saved.insert(id, state);
        }
        std::mem::take(&mut self.saved)
    }

    /// Captures the state of an element.
    pub(crate) fn elem_state(&self, elem: Id) -> ElemState {
        let Some(e) = self.elems.get(elem) else {
            return ElemState::default();
        };
        let name = |p: PropId| self.program.props[p.0 as usize].clone();
        ElemState {
            value: e
                .intrinsic
                .and_then(|c| self.cells.get(c))
                .map(|c| c.value.clone()),
            overrides: e
                .overrides
                .iter()
                .map(|(p, v)| {
                    (
                        name(*p),
                        v.clone(),
                        e.inherit_overrides.contains(p),
                        e.target_overrides.contains(p),
                    )
                })
                .collect(),
            held: e.held.iter().map(|(p, v)| (name(*p), v.clone())).collect(),
            states: e
                .levels
                .iter()
                .flat_map(|l| {
                    let w = &self.program.widgets[l.widget as usize];
                    w.states.iter().zip(&l.states).filter_map(|((s, _), c)| {
                        let v = self.cells.get(*c)?.value.clone();
                        Some((w.name.clone(), s.clone(), v))
                    })
                })
                .collect(),
            scroll: e.scroll,
        }
    }

    /// Restores the saved state of a new element.
    pub(crate) fn restore_elem_state(&mut self, elem: Id, state: ElemState) {
        let program = self.program.clone();
        let prop = |name: &str| {
            program
                .props
                .iter()
                .position(|p| &**p == name)
                .map(|i| PropId(i as u16))
        };
        let mut marks: SmallVec<[PropId; 8]> = SmallVec::new();
        let e = &mut self.elems[elem];
        for (name, v, inherit, target) in state.overrides {
            let Some(p) = prop(&name) else { continue };
            e.overrides.retain(|(q, _)| *q != p);
            e.overrides.push((p, v));
            if inherit {
                e.inherit_overrides.push(p);
            }
            if target {
                e.target_overrides.push(p);
            }
            marks.push(p);
        }
        for (name, v) in state.held {
            let Some(p) = prop(&name) else { continue };
            e.held.retain(|(q, _)| *q != p);
            e.held.push((p, v));
            marks.push(p);
        }
        for p in marks {
            self.mark_prop_dirty(elem, p);
        }
        self.elems[elem].scroll = state.scroll;
        for (widget, name, v) in state.states {
            let cell = self.elems[elem].levels.iter().find_map(|l| {
                let w = &program.widgets[l.widget as usize];
                if w.name != widget {
                    return None;
                }
                let i = w.states.iter().position(|(s, _)| *s == name)?;
                l.states.get(i).copied()
            });
            if let Some(cell) = cell {
                self.set_source(cell, v);
            }
        }
        if let Some(v) = state.value
            && let Some(cell) = self.elems[elem].intrinsic
        {
            // The restored value wins over the `value` property, until that
            // property changes.
            let current = self
                .resolve(elem, crate::compile::props::VALUE)
                .cloned()
                .unwrap_or_default();
            self.elems[elem].value_prop = current;
            self.set_source(cell, v);
        }
    }

    /// Returns the `$value` of an interactive element.
    pub fn intrinsic(&self, elem: Id) -> Option<&Value> {
        let cell = self.elems.get(elem)?.intrinsic?;
        self.cells.get(cell).map(|c| &c.value)
    }

    /// Sets the `$value` of an interactive element, as the user would.
    pub fn set_intrinsic(&mut self, elem: Id, value: Value) {
        let Some(cell) = self.elems.get(elem).and_then(|e| e.intrinsic) else {
            return;
        };
        if self.cells.get(cell).is_some_and(|c| c.value == value) {
            return;
        }
        self.set_source(cell, value);
        self.interact(elem, InteractionKind::Changed);
    }

    /// Takes the list of elements with dirty properties.
    pub fn take_dirty(&mut self) -> Vec<(Id, SmallVec<[PropId; 8]>)> {
        let list = std::mem::take(&mut self.dirty_elems);
        let mut out = Vec::with_capacity(list.len());
        for id in list {
            if let Some(e) = self.elems.get_mut(id) {
                e.in_dirty_list = false;
                out.push((id, std::mem::take(&mut e.dirty)));
            }
        }
        out
    }

    /// Returns the entities of the realized children of an element, or of
    /// the root when `parent` is `None`.
    pub fn realized_children(&self, parent: Option<Id>, out: &mut Vec<Entity>) {
        let items = match parent {
            Some(p) => match self.elems.get(p) {
                Some(e) => &e.children,
                None => return,
            },
            None => &self.root_children,
        };
        self.collect_items(items, out);
    }

    /// Collects the entities of a list of items.
    fn collect_items(&self, items: &[FragItem], out: &mut Vec<Entity>) {
        for item in items {
            match item {
                FragItem::Elem(e) => {
                    if let Some(ent) = self.elems.get(*e).and_then(|e| e.entity) {
                        out.push(ent);
                    }
                }
                FragItem::Frag(f) => {
                    if let Some(f) = self.frags.get(*f) {
                        self.collect_items(&f.items, out);
                    }
                }
            }
        }
    }
}
