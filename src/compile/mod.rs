//! Compiles a parsed NekoMaid [`Module`] into a [`Program`].
//!
//! Compilation resolves every variable reference to a fixed frame slot, folds
//! constant expressions, splits widget inputs from forwarded properties,
//! flattens nested styles into selector chains and indexes styles by widget
//! name. This front-loads as much work as possible so that runtime updates
//! only need to evaluate the expressions that actually changed.

use std::sync::Arc;

use bevy::log::warn;
use bevy::platform::collections::HashMap;

pub(crate) mod expr;
pub mod props;

use expr::{CExpr, CURRENT_FRAME, ENode, ExprSrc, TARGET_FRAME, VarRef, find_builtin, fold};
use props::{InteractionKind, KNOWN_PROPS, NativeKind, PropId, native_class};

use crate::lang::ast::*;
use crate::lang::{NekoError, Span};
use crate::value::Value;

/// The kind of a variable slot.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SlotDef {
    /// A global or local variable with an initial expression.
    Value(ExprSrc),
    /// A widget input, by index.
    Input(u16),
    /// A widget `state`, with its initial expression. Evaluated once when the
    /// widget is created; afterwards only `set` changes it.
    State(ExprSrc),
    /// The `$value` of an interactive widget.
    Intrinsic,
    /// A `for local x of ...` loop variable.
    LoopItem,
    /// A trigger's `local` binding. These never exist at runtime as cells.
    TriggerArg,
}

/// A lexical frame of variables.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FrameDef {
    /// The enclosing frame.
    pub parent: Option<u32>,
    /// The slots.
    pub slots: Vec<SlotDef>,
    /// The order in which slots must be initialized.
    pub init_order: Vec<u16>,
}

/// The kind of an element template.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum ElemKind {
    /// A native widget.
    Native(NativeKind),
    /// A custom widget, by index.
    Widget(u32),
}

/// A child of an element body.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ChildItem {
    /// A `with` node, by index.
    Node(u32),
    /// An `output` placeholder. `.0` is the output name, `.1` is the output
    /// of the enclosing custom widget usage it is placed into, if any.
    Output(Arc<str>, Arc<str>),
}

/// A compiled `layout`/`with` node.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NodeTpl {
    /// The output of the parent widget this node is placed into.
    pub output: Arc<str>,
    /// The `for` modifier: the list expression and the loop frame.
    pub for_each: Option<(ExprSrc, u32)>,
    /// The `if` modifier.
    pub condition: Option<ExprSrc>,
    /// The element.
    pub elem: ElemTpl,
}

/// A compiled element body.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ElemTpl {
    /// The element kind.
    pub kind: ElemKind,
    /// The widget name id, for style matching.
    pub name: u16,
    /// The native widget at the bottom of the widget chain.
    pub native: NativeKind,
    /// The body frame, if the body declares any variables.
    pub frame: Option<u32>,
    /// The slot of `$value` within the body frame, if any.
    pub intrinsic_slot: Option<u16>,
    /// The element's `id`. For widget usages, it is forwarded to the root.
    pub id: Option<Arc<str>>,
    /// Properties. For widget usages, these are the forwarded properties.
    pub fields: Vec<(PropId, ExprSrc)>,
    /// The fields marked `inherit`.
    pub inherit: Vec<PropId>,
    /// The fields marked `target`.
    pub target: Vec<PropId>,
    /// Widget input assignments, for widget usages.
    pub inputs: Vec<(u16, ExprSrc)>,
    /// Classes.
    pub classes: Vec<(u16, Option<ExprSrc>)>,
    /// `on` blocks.
    pub triggers: Vec<Arc<TriggerTpl>>,
    /// `emit` statements.
    pub emits: Vec<Arc<EmitTpl>>,
    /// Children.
    pub children: Vec<ChildItem>,
}

/// A compiled widget definition.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct WidgetTpl {
    /// The widget name.
    pub name: Arc<str>,
    /// The widget frame. Inputs occupy the first slots.
    pub frame: u32,
    /// The inputs as `(name, default)`.
    pub inputs: Vec<(PropId, ExprSrc)>,
    /// The states as `(name, slot in the widget frame)`.
    pub states: Vec<(Arc<str>, u16)>,
    /// The root layout.
    pub root: ElemTpl,
}

/// A selector part.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SelPart {
    /// The widget name, or `None` for `*`.
    pub name: Option<u16>,
    /// Required classes.
    pub with: Vec<u16>,
    /// Forbidden classes.
    pub without: Vec<u16>,
}

/// A compiled, flattened style.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct StyleTpl {
    /// The selector chain, from outermost ancestor to the element itself.
    pub chain: Vec<SelPart>,
    /// The condition.
    pub condition: Option<ExprSrc>,
    /// The style's local frame.
    pub frame: Option<u32>,
    /// The properties, sorted by id.
    pub props: Vec<(PropId, ExprSrc)>,
    /// For each property, the input index if the style targets a custom
    /// widget that has an input with that name.
    pub input_of: Vec<Option<u16>>,
    /// The properties marked `inherit`.
    pub inherit: Vec<PropId>,
    /// The properties marked `target`.
    pub target: Vec<PropId>,
    /// The targeted custom widget, if any.
    pub widget: Option<u32>,
}

/// A compiled animation.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct AnimTpl {
    /// The animation name.
    pub name: Arc<str>,
    /// Cycle duration, in seconds.
    pub time: ExprSrc,
    /// Whether the animation loops.
    pub looping: ExprSrc,
    /// The easing function name.
    pub ease: ExprSrc,
    /// The keyframes.
    pub keyframes: Vec<(f32, Vec<(PropId, ExprSrc)>)>,
    /// The animated properties marked `inherit`.
    pub inherit: Vec<PropId>,
    /// Events emitted at keyframes: position, value and condition.
    pub emits: Vec<(f32, ExprSrc, Option<ExprSrc>)>,
}

/// The kind of an `on` trigger.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum TriggerKind {
    /// `on load`
    Load,
    /// `on event`
    Event,
    /// `on class-added(name)`
    ClassAdded(u16),
    /// `on class-removed(name)`
    ClassRemoved(u16),
    /// `on changed(expr)`
    Changed(ExprSrc),
    /// `on push(expr)`
    Push(ExprSrc),
    /// `on animation-end[(name)]`
    AnimationEnd(Option<u32>),
    /// `on animation-stop[(name)]`
    AnimationStop(Option<u32>),
    /// `on property-changed(name)`: the shown value changed.
    PropertyChanged(PropId),
    /// `on target-changed(name)`: the target changed.
    TargetChanged(PropId),
}

/// A compiled `on` block.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TriggerTpl {
    /// The trigger kind.
    pub kind: TriggerKind,
    /// The frame holding the `local` binding, if any.
    pub arg_frame: Option<u32>,
    /// The condition.
    pub condition: Option<ExprSrc>,
    /// The actions.
    pub actions: Vec<ActionTpl>,
}

/// A compiled action.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ActionTpl {
    /// `play ...`
    Play(PlayTpl),
    /// `prop: value [inherit] [target];`
    Set(PropId, ExprSrc, PropFlags),
    /// `emit value [if cond];`
    Emit(ExprSrc, Option<ExprSrc>),
    /// `set state = value;`
    SetState(VarRef, ExprSrc),
}

/// The flags of a property assignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct PropFlags {
    /// `inherit`
    pub inherit: bool,
    /// `target`
    pub target: bool,
}

/// A compiled `play` statement.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PlayTpl {
    /// The animation, or `None` to stop animating.
    pub anim: Option<u32>,
    /// How long to play before running `then`.
    pub duration: Option<ExprSrc>,
    /// The speed multiplier.
    pub speed: Option<ExprSrc>,
    /// The number of cycles to play.
    pub loops: Option<ExprSrc>,
    /// Whether to leave the animation alone if it is already running.
    pub cont: bool,
    /// A play statement started at the same time.
    pub and: Option<Box<PlayTpl>>,
    /// What to do afterwards.
    pub then: Option<Box<ThenTpl>>,
}

/// A compiled step after `then`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ThenTpl {
    /// `then play ...`
    Play(PlayTpl),
    /// `then emit value [if cond]`, followed by the next step.
    Emit(ExprSrc, Option<ExprSrc>, Option<Box<ThenTpl>>),
}

/// A compiled `emit` statement.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct EmitTpl {
    /// The interaction.
    pub on: InteractionKind,
    /// The emitted value.
    pub value: ExprSrc,
    /// The condition.
    pub condition: Option<ExprSrc>,
}

/// A compiled NekoMaid program, ready to be instantiated.
#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    /// All frames. Frame 0 holds the global variables.
    pub(crate) frames: Vec<FrameDef>,
    /// Global variable names, by slot. Includes top level `local`s.
    pub(crate) globals: Vec<Arc<str>>,
    /// Lookup of the globals the engine can set. Excludes top level `local`s.
    pub(crate) global_index: HashMap<Arc<str>, u16>,
    /// The top level layouts.
    pub(crate) roots: Vec<u32>,
    /// All layout nodes.
    pub(crate) nodes: Vec<NodeTpl>,
    /// All custom widgets.
    pub(crate) widgets: Vec<WidgetTpl>,
    /// All styles, in priority order.
    pub(crate) styles: Vec<StyleTpl>,
    /// All animations.
    pub(crate) animations: Vec<AnimTpl>,
    /// Property names, by id.
    pub(crate) props: Vec<Arc<str>>,
    /// Class names, by id.
    pub(crate) classes: Vec<Arc<str>>,
    /// Widget names, by id. Natives come first.
    pub(crate) names: Vec<Arc<str>>,
    /// Styles whose last selector part names each widget, by name id.
    pub(crate) styles_by_name: Vec<Vec<u32>>,
    /// Styles whose last selector part is `*`.
    pub(crate) wildcard_styles: Vec<u32>,
    /// Whether each class is referenced by any selector.
    pub(crate) selector_classes: Vec<bool>,
    /// The longest selector chain.
    pub(crate) max_selector_depth: usize,
    /// Whether each property is marked `inherit` anywhere, by id.
    pub(crate) inherit_props: Vec<bool>,
    /// Whether each property is marked `target` anywhere, by id.
    pub(crate) target_props: Vec<bool>,
}

impl Program {
    /// Returns the names of all global variables that the engine can set.
    /// Top level `local` variables are not included.
    pub fn globals(&self) -> impl Iterator<Item = &str> {
        self.globals
            .iter()
            .filter(|s| self.global_index.contains_key(&**s))
            .map(|s| &**s)
    }

    /// Returns the class id of a native class.
    pub(crate) fn native_class(&self, name: &str) -> u16 {
        self.classes.iter().position(|c| &**c == name).unwrap() as u16
    }
}

/// One combination of compile-time args: each arg's name and value.
pub type Args = Vec<(Arc<str>, Value)>;

/// The compile-time args declared by a module: each arg's name and allowed
/// values. The first value is the default.
pub type ArgValues = Vec<(Arc<str>, Vec<Value>)>;

/// Above this many combinations of compile-time args, loading warns that
/// compiling every combination takes time and memory.
pub const ARG_COMBINATIONS_WARN: usize = 24;

/// Loading fails above this many combinations of compile-time args.
pub const ARG_COMBINATIONS_MAX: usize = 99;

/// Compiles a parsed module, with every compile-time arg at its default.
pub fn compile(module: &Module) -> Result<Program, NekoError> {
    let args = declared_args(module)?
        .into_iter()
        .map(|(name, values)| (name, values[0].clone()))
        .collect::<Args>();
    compile_with_args(module, &args)
}

/// Compiles a parsed module for one combination of compile-time args.
pub fn compile_with_args(module: &Module, args: &Args) -> Result<Program, NekoError> {
    let mut c = Compiler {
        args: args.clone(),
        ..Compiler::default()
    };
    c.compile(module)?;
    Ok(c.prog)
}

/// Finds the compile-time args declared by a module, including in its
/// imports, whether or not they are active.
pub fn declared_args(module: &Module) -> Result<ArgValues, NekoError> {
    fn collect(items: &[Item], out: &mut ArgValues) -> Result<(), NekoError> {
        for item in items {
            match item {
                Item::Arg(a) => {
                    let values = match &a.values {
                        None => vec![Value::Bool(false), Value::Bool(true)],
                        Some(e) => {
                            let mut c = Compiler::default();
                            let constant = find_var(e).is_none();
                            let list = match c.expr(e).ok().filter(|_| constant) {
                                Some(ExprSrc::Const(Value::List(l))) => l,
                                _ => {
                                    return Err(NekoError::new(
                                        e.span,
                                        "an arg's values must be a constant list, such as `[\"light\", \"dark\"]`",
                                    ));
                                }
                            };
                            let mut values: Vec<Value> = Vec::new();
                            for v in list.iter() {
                                if matches!(v, Value::List(_) | Value::Dict(_) | Value::Null) {
                                    return Err(NekoError::new(
                                        e.span,
                                        format!("an arg's values cannot be a {}", v.type_name()),
                                    ));
                                }
                                if values.contains(v) {
                                    return Err(NekoError::new(
                                        e.span,
                                        format!("`{v}` is listed twice"),
                                    ));
                                }
                                values.push(v.clone());
                            }
                            if values.is_empty() {
                                return Err(NekoError::new(
                                    e.span,
                                    "an arg needs at least one value",
                                ));
                            }
                            values
                        }
                    };
                    match out.iter().find(|(n, _)| **n == *a.name.name) {
                        Some((_, existing)) if *existing != values => {
                            return Err(NekoError::new(
                                a.name.span,
                                format!(
                                    "arg `@{}` is declared again with different values",
                                    a.name.name
                                ),
                            ));
                        }
                        Some(_) => {}
                        None => out.push((Arc::from(a.name.name.as_str()), values)),
                    }
                }
                Item::Block(_, items) => collect(items, out)?,
                _ => {}
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    collect(&module.items, &mut out)?;
    Ok(out)
}

/// Compiles a module for every combination of its compile-time args. The
/// first variant has every arg at its default. Combinations that compile to
/// the same program share it.
pub fn compile_variants(module: &Module) -> Result<Vec<(Args, Arc<Program>)>, NekoError> {
    let declared = declared_args(module)?;
    let count = declared
        .iter()
        .try_fold(1usize, |n, (_, v)| n.checked_mul(v.len()))
        .unwrap_or(usize::MAX);
    if count > ARG_COMBINATIONS_MAX {
        let names = declared
            .iter()
            .map(|(n, v)| format!("@{n} ({})", v.len()))
            .collect::<Vec<_>>()
            .join(", ");
        return Err(NekoError::new(
            Span::default(),
            format!(
                "too many combinations of compile-time args: {count}, but at most {ARG_COMBINATIONS_MAX} are allowed ({names})"
            ),
        ));
    }
    if count > ARG_COMBINATIONS_WARN {
        warn!(
            "NekoMaid: {count} combinations of compile-time args will each be compiled; consider fewer args or values"
        );
    }

    let mut variants: Vec<(Args, Arc<Program>)> = Vec::with_capacity(count);
    for i in 0..count {
        // Mixed radix: the first arg changes slowest, so variant 0 is all
        // defaults.
        let mut rest = i;
        let mut args: Args = vec![(Arc::from(""), Value::Null); declared.len()];
        for (j, (name, values)) in declared.iter().enumerate().rev() {
            args[j] = (name.clone(), values[rest % values.len()].clone());
            rest /= values.len();
        }
        let program = compile_with_args(module, &args).map_err(|e| {
            if args.is_empty() {
                return e;
            }
            let combo = args
                .iter()
                .map(|(n, v)| format!("@{n} = {}", v))
                .collect::<Vec<_>>()
                .join(", ");
            NekoError::new(e.span, format!("{} (with {combo})", e.message))
        })?;
        let shared = variants
            .iter()
            .find(|(_, p)| **p == program)
            .map(|(_, p)| p.clone());
        variants.push((args, shared.unwrap_or_else(|| Arc::new(program))));
    }
    Ok(variants)
}

/// Compiles a constant expression. Used by tests.
#[cfg(test)]
pub(crate) fn compile_const_expr(e: &Expr) -> Result<Value, NekoError> {
    let mut c = Compiler::default();
    match c.expr(e)? {
        ExprSrc::Const(v) => Ok(v),
        ExprSrc::Dyn(_) => Err(NekoError::new(e.span, "not constant")),
    }
}

/// A lexical scope during compilation.
struct Scope {
    /// The frame id.
    frame: u32,
    /// Slot names.
    names: HashMap<String, u16>,
}

/// Information about a widget gathered before compiling bodies.
#[derive(Clone)]
struct WidgetInfo {
    /// The widget id.
    id: u32,
    /// The widget name.
    name: String,
    /// Input names.
    inputs: Vec<PropId>,
    /// Declared outputs.
    outputs: Vec<Arc<str>>,
    /// The native widget at the bottom of the chain.
    native: Option<NativeKind>,
}

/// The compiler state.
struct Compiler {
    /// The program being built.
    prog: Program,
    /// The lexical scope stack.
    scopes: Vec<Scope>,
    /// Custom widgets by name.
    widgets: HashMap<String, WidgetInfo>,
    /// Animations by name.
    animations: HashMap<String, u32>,
    /// Property lookup.
    prop_index: HashMap<Arc<str>, PropId>,
    /// Class lookup.
    class_index: HashMap<Arc<str>, u16>,
    /// Name lookup.
    name_index: HashMap<Arc<str>, u16>,
    /// Whether we are compiling the inside of a widget definition.
    in_widget: bool,
    /// The property of the keyframe value being compiled, which enables
    /// `current` and `target`.
    keyframe_prop: Option<PropId>,
    /// The values of the compile-time args.
    args: Args,
    /// The element ids used so far.
    ids: Vec<String>,
    /// How many `for` loops the element being compiled is in.
    loop_depth: u32,
}

impl Default for Compiler {
    fn default() -> Self {
        let mut c = Compiler {
            prog: Program {
                frames: Vec::new(),
                globals: Vec::new(),
                global_index: HashMap::new(),
                roots: Vec::new(),
                nodes: Vec::new(),
                widgets: Vec::new(),
                styles: Vec::new(),
                animations: Vec::new(),
                props: Vec::new(),
                classes: Vec::new(),
                names: Vec::new(),
                styles_by_name: Vec::new(),
                wildcard_styles: Vec::new(),
                selector_classes: Vec::new(),
                max_selector_depth: 0,
                inherit_props: Vec::new(),
                target_props: Vec::new(),
            },
            scopes: Vec::new(),
            widgets: HashMap::new(),
            animations: HashMap::new(),
            prop_index: HashMap::new(),
            class_index: HashMap::new(),
            name_index: HashMap::new(),
            in_widget: false,
            keyframe_prop: None,
            args: Vec::new(),
            ids: Vec::new(),
            loop_depth: 0,
        };
        for p in KNOWN_PROPS {
            c.prop(p);
        }
        for n in [
            native_class::HOVER,
            native_class::DOWN,
            native_class::FOCUSED,
            native_class::DISABLED,
        ] {
            c.class(n);
        }
        for n in NativeKind::ALL {
            c.name(n.name());
        }
        c
    }
}

impl Compiler {
    /// Interns a property name. CSS names are mapped to their NekoMaid
    /// equivalents.
    fn prop(&mut self, name: &str) -> PropId {
        let name = props::canonical_name(name);
        if let Some(id) = self.prop_index.get(name) {
            return *id;
        }
        let id = PropId(self.prog.props.len() as u16);
        let name: Arc<str> = Arc::from(name);
        self.prog.props.push(name.clone());
        self.prop_index.insert(name, id);
        id
    }

    /// Records that a property is marked `inherit` somewhere.
    fn mark_inherit(&mut self, id: PropId) {
        set_flag(&mut self.prog.inherit_props, id);
    }

    /// Records that a property is marked `target` somewhere.
    fn mark_target(&mut self, id: PropId) {
        set_flag(&mut self.prog.target_props, id);
    }

    /// Interns a class name.
    fn class(&mut self, name: &str) -> u16 {
        if let Some(id) = self.class_index.get(name) {
            return *id;
        }
        let id = self.prog.classes.len() as u16;
        let name: Arc<str> = Arc::from(name);
        self.prog.classes.push(name.clone());
        self.class_index.insert(name, id);
        id
    }

    /// Interns a widget name.
    fn name(&mut self, name: &str) -> u16 {
        if let Some(id) = self.name_index.get(name) {
            return *id;
        }
        let id = self.prog.names.len() as u16;
        let name: Arc<str> = Arc::from(name);
        self.prog.names.push(name.clone());
        self.name_index.insert(name, id);
        id
    }

    /// Creates a frame whose parent is the innermost scope.
    fn new_frame(&mut self, slots: Vec<SlotDef>) -> u32 {
        let id = self.prog.frames.len() as u32;
        let parent = self.scopes.last().map(|s| s.frame);
        let init_order = (0..slots.len() as u16).collect();
        self.prog.frames.push(FrameDef {
            parent,
            slots,
            init_order,
        });
        id
    }

    /// Looks up a native widget kind by name.
    fn native(name: &str) -> Option<NativeKind> {
        NativeKind::ALL.iter().copied().find(|n| n.name() == name)
    }

    /// Collects the items that are active for the compile-time args:
    /// imports, widgets and animations whose condition holds.
    fn active_items<'a>(
        &mut self,
        items: &'a [Item],
        out: &mut Vec<&'a Item>,
    ) -> Result<(), NekoError> {
        for item in items {
            match item {
                Item::Block(cond, items) => {
                    if self.condition_holds(cond.as_ref())? {
                        self.active_items(items, out)?;
                    }
                }
                Item::Def(d) if !self.condition_holds(d.condition.as_ref())? => {}
                Item::Animation(a) if !self.condition_holds(a.condition.as_ref())? => {}
                Item::Arg(_) => {}
                Item::Import(_, _, span) => {
                    return Err(NekoError::new(
                        *span,
                        "imports must be resolved before compiling",
                    ));
                }
                item => out.push(item),
            }
        }
        Ok(())
    }

    /// Evaluates the compile-time condition of an import, widget or
    /// animation.
    fn condition_holds(&mut self, cond: Option<&Expr>) -> Result<bool, NekoError> {
        let Some(cond) = cond else {
            return Ok(true);
        };
        if let Some(span) = find_var(cond) {
            return Err(NekoError::new(
                span,
                "this condition is checked when the file is compiled, so it can only use compile-time args (`@name`), not variables",
            ));
        }
        match self.expr(cond)? {
            ExprSrc::Const(v) => Ok(v.truthy()),
            ExprSrc::Dyn(_) => Err(NekoError::new(cond.span, "this condition must be constant")),
        }
    }

    /// Compiles the module.
    fn compile(&mut self, module: &Module) -> Result<(), NekoError> {
        let mut items = Vec::new();
        self.active_items(&module.items, &mut items)?;

        // Pass 1: collect names.
        // Globals, and whether each is a read-only `local`.
        let mut globals: Vec<(&VarDecl, bool)> = Vec::new();
        let mut defs: Vec<&WidgetDef> = Vec::new();
        let mut anims: Vec<&AnimationDef> = Vec::new();
        for &item in &items {
            match item {
                Item::Var(v) | Item::Local(v) => {
                    if globals.iter().any(|(g, _)| g.name.name == v.name.name) {
                        return Err(NekoError::new(
                            v.name.span,
                            format!("global variable `${}` is already defined", v.name.name),
                        ));
                    }
                    globals.push((v, matches!(item, Item::Local(_))));
                }
                Item::Def(d) => {
                    if Self::native(&d.name.name).is_some() {
                        return Err(NekoError::new(
                            d.name.span,
                            format!(
                                "`{}` is a native widget and cannot be redefined",
                                d.name.name
                            ),
                        ));
                    }
                    if self.widgets.contains_key(&d.name.name) {
                        return Err(NekoError::new(
                            d.name.span,
                            format!("widget `{}` is already defined", d.name.name),
                        ));
                    }
                    let id = defs.len() as u32;
                    let mut info = WidgetInfo {
                        id,
                        name: d.name.name.clone(),
                        inputs: Vec::new(),
                        outputs: Vec::new(),
                        native: None,
                    };
                    for b in &d.body {
                        if let BodyItem::Input(i) = b {
                            let p = self.prop(&i.name.name);
                            if info.inputs.contains(&p) {
                                return Err(NekoError::new(
                                    i.name.span,
                                    format!("input `{}` is already defined", i.name.name),
                                ));
                            }
                            info.inputs.push(p);
                        }
                    }
                    collect_outputs(&d.body, &mut info.outputs)?;
                    self.name(&d.name.name);
                    self.widgets.insert(d.name.name.clone(), info);
                    defs.push(d);
                }
                Item::Animation(a) => {
                    if self.animations.contains_key(&a.name.name) || a.name.name == "none" {
                        return Err(NekoError::new(
                            a.name.span,
                            format!("animation `{}` is already defined", a.name.name),
                        ));
                    }
                    self.animations
                        .insert(a.name.name.clone(), anims.len() as u32);
                    anims.push(a);
                }
                _ => {}
            }
        }

        // Resolve the native root of each widget.
        for d in &defs {
            let native = self.resolve_native(&d.name.name, d.name.span, &defs, &mut Vec::new())?;
            self.widgets.get_mut(&d.name.name).unwrap().native = Some(native);
        }

        // Global frame.
        let slots = globals
            .iter()
            .map(|_| SlotDef::Value(ExprSrc::Const(Value::Null)))
            .collect();
        let frame = self.new_frame(slots);
        let mut names = HashMap::new();
        for (i, (g, local)) in globals.iter().enumerate() {
            names.insert(g.name.name.clone(), i as u16);
            let name: Arc<str> = Arc::from(g.name.name.as_str());
            self.prog.globals.push(name.clone());
            // Top level locals are not visible to the engine.
            if !local {
                self.prog.global_index.insert(name, i as u16);
            }
        }
        self.scopes.push(Scope { frame, names });
        for (i, (g, _)) in globals.iter().enumerate() {
            let e = self.expr(&g.value)?;
            self.prog.frames[frame as usize].slots[i] = SlotDef::Value(e);
        }
        let spans = globals.iter().map(|(g, _)| g.name.span).collect::<Vec<_>>();
        self.order_frame(frame, &spans)?;

        // Animations.
        for a in &anims {
            let anim = self.animation(a)?;
            self.prog.animations.push(anim);
        }

        // Widgets.
        for d in &defs {
            let w = self.widget(d)?;
            self.prog.widgets.push(w);
        }

        // Styles and layouts in order.
        for &item in &items {
            match item {
                Item::Style(s) => self.style(s, &[], None)?,
                Item::Layout(l) => {
                    if let Some(o) = &l.output {
                        return Err(NekoError::new(
                            o.span,
                            "`in` can only be used on children of custom widgets",
                        ));
                    }
                    let node = self.node(l, None)?;
                    self.prog.roots.push(node);
                }
                _ => {}
            }
        }

        // Style indices.
        self.prog.styles_by_name = vec![Vec::new(); self.prog.names.len()];
        self.prog.selector_classes = vec![false; self.prog.classes.len()];
        for (i, s) in self.prog.styles.iter().enumerate() {
            match s.chain.last().unwrap().name {
                Some(n) => self.prog.styles_by_name[n as usize].push(i as u32),
                None => self.prog.wildcard_styles.push(i as u32),
            }
            for part in &s.chain {
                for c in part.with.iter().chain(&part.without) {
                    self.prog.selector_classes[*c as usize] = true;
                }
            }
            self.prog.max_selector_depth = self.prog.max_selector_depth.max(s.chain.len());
        }

        // Grown as flags are found while compiling.
        self.prog.inherit_props.resize(self.prog.props.len(), false);
        self.prog.target_props.resize(self.prog.props.len(), false);

        Ok(())
    }

    /// Finds the native widget at the bottom of a widget chain.
    fn resolve_native(
        &self,
        name: &str,
        span: Span,
        defs: &[&WidgetDef],
        stack: &mut Vec<String>,
    ) -> Result<NativeKind, NekoError> {
        if let Some(n) = Self::native(name) {
            return Ok(n);
        }
        let Some(info) = self.widgets.get(name) else {
            return Err(NekoError::new(span, format!("unknown widget `{name}`")));
        };
        if let Some(n) = info.native {
            return Ok(n);
        }
        if stack.iter().any(|s| s == name) {
            stack.push(name.to_string());
            return Err(NekoError::new(
                span,
                format!("widgets cannot contain themselves: {}", stack.join(" -> ")),
            ));
        }
        let def = defs[info.id as usize];
        let roots = def
            .body
            .iter()
            .filter_map(|b| match b {
                BodyItem::Child(c) => Some(c),
                _ => None,
            })
            .collect::<Vec<_>>();
        let [root] = roots.as_slice() else {
            return Err(NekoError::new(
                def.span,
                format!(
                    "widget `{name}` must define exactly one layout, found {}",
                    roots.len()
                ),
            ));
        };
        stack.push(name.to_string());
        let r = self.resolve_native(&root.widget.name, root.widget.span, defs, stack);
        stack.pop();
        r
    }

    /// Sorts the slots of a frame so that dependencies come first.
    fn order_frame(&mut self, frame: u32, spans: &[Span]) -> Result<(), NekoError> {
        let f = &self.prog.frames[frame as usize];
        let n = f.slots.len();
        let deps = |slot: &SlotDef| -> Vec<u16> {
            match slot {
                SlotDef::Value(ExprSrc::Dyn(e)) | SlotDef::State(ExprSrc::Dyn(e)) => e
                    .refs
                    .iter()
                    .filter(|r| r.frame == frame)
                    .map(|r| r.slot)
                    .collect(),
                _ => Vec::new(),
            }
        };
        let mut order = Vec::with_capacity(n);
        let mut state = vec![0u8; n];

        /// Depth first topological sort.
        fn visit(
            i: usize,
            all_deps: &[Vec<u16>],
            state: &mut [u8],
            order: &mut Vec<u16>,
            spans: &[Span],
        ) -> Result<(), NekoError> {
            match state[i] {
                2 => return Ok(()),
                1 => {
                    return Err(NekoError::new(
                        spans.get(i).copied().unwrap_or_default(),
                        "variable depends on itself",
                    ));
                }
                _ => {}
            }
            state[i] = 1;
            for &d in &all_deps[i] {
                visit(d as usize, all_deps, state, order, spans)?;
            }
            state[i] = 2;
            order.push(i as u16);
            Ok(())
        }

        let all_deps: Vec<Vec<u16>> = f.slots.iter().map(deps).collect();
        for i in 0..n {
            visit(i, &all_deps, &mut state, &mut order, spans)?;
        }
        self.prog.frames[frame as usize].init_order = order;
        Ok(())
    }

    /// Compiles a widget definition.
    fn widget(&mut self, d: &WidgetDef) -> Result<WidgetTpl, NekoError> {
        let info = self.widgets[&d.name.name].clone();

        let mut slots = Vec::new();
        let mut names = HashMap::new();
        let mut spans = Vec::new();
        let mut input_decls = Vec::new();
        let mut local_decls = Vec::new();
        let mut state_decls = Vec::new();
        let mut root = None;
        for b in &d.body {
            match b {
                BodyItem::State(s) => state_decls.push(s),
                BodyItem::Input(i) => {
                    names.insert(i.name.name.clone(), slots.len() as u16);
                    slots.push(SlotDef::Input(input_decls.len() as u16));
                    spans.push(i.name.span);
                    input_decls.push(i);
                }
                BodyItem::Local(l) => local_decls.push(l),
                BodyItem::Child(c) => root = Some(c),
                BodyItem::Style(s) => {
                    return Err(NekoError::new(
                        s.span,
                        "styles cannot be defined inside widgets",
                    ));
                }
                BodyItem::Var(v) => {
                    return Err(NekoError::new(
                        v.name.span,
                        "global variables cannot be defined inside widgets; use `input` or `local`",
                    ));
                }
                BodyItem::Prop(p) => {
                    return Err(NekoError::new(
                        p.name.span,
                        "properties must be assigned inside the widget's layout",
                    ));
                }
                BodyItem::Class { name, .. } => {
                    return Err(NekoError::new(
                        name.span,
                        "classes must be assigned inside the widget's layout",
                    ));
                }
                BodyItem::Output(_, span) => {
                    return Err(NekoError::new(
                        *span,
                        "outputs must be inside the widget's layout",
                    ));
                }
                BodyItem::Id(name) => {
                    return Err(NekoError::new(
                        name.span,
                        "widget definitions cannot have an `id`; give the `id` where the widget is used instead",
                    ));
                }
                BodyItem::On(t) => {
                    return Err(NekoError::new(
                        t.span,
                        "`on` must be inside the widget's layout",
                    ));
                }
                BodyItem::Emit(e) => {
                    return Err(NekoError::new(
                        e.span,
                        "`emit` must be inside the widget's layout",
                    ));
                }
            }
        }
        for l in &local_decls {
            if names.contains_key(&l.name.name) {
                return Err(NekoError::new(
                    l.name.span,
                    format!("`${}` is already defined in this widget", l.name.name),
                ));
            }
            names.insert(l.name.name.clone(), slots.len() as u16);
            slots.push(SlotDef::Value(ExprSrc::Const(Value::Null)));
            spans.push(l.name.span);
        }
        for s in &state_decls {
            if names.contains_key(&s.name.name) {
                return Err(NekoError::new(
                    s.name.span,
                    format!("`${}` is already defined in this widget", s.name.name),
                ));
            }
            names.insert(s.name.name.clone(), slots.len() as u16);
            slots.push(SlotDef::State(ExprSrc::Const(Value::Null)));
            spans.push(s.name.span);
        }
        let root = root.unwrap();
        if root.output.is_some() || root.for_each.is_some() || root.condition.is_some() {
            return Err(NekoError::new(
                root.span,
                "the root layout of a widget cannot use `in`, `for` or `if`",
            ));
        }

        let frame = self.new_frame(slots);
        self.scopes.push(Scope { frame, names });

        let mut inputs = Vec::new();
        for (i, decl) in input_decls.iter().enumerate() {
            let e = self.expr(&decl.value)?;
            inputs.push((info.inputs[i], e));
        }
        let first_local = input_decls.len();
        for (i, l) in local_decls.iter().enumerate() {
            let e = self.expr(&l.value)?;
            self.prog.frames[frame as usize].slots[first_local + i] = SlotDef::Value(e);
        }
        let first_state = first_local + local_decls.len();
        for (i, s) in state_decls.iter().enumerate() {
            let e = self.expr(&s.value)?;
            self.prog.frames[frame as usize].slots[first_state + i] = SlotDef::State(e);
        }
        // Inputs depend on their default expressions.
        let mut input_deps: Vec<Vec<u16>> = Vec::new();
        for (_, e) in &inputs {
            input_deps.push(match e {
                ExprSrc::Dyn(e) => e
                    .refs
                    .iter()
                    .filter(|r| r.frame == frame)
                    .map(|r| r.slot)
                    .collect(),
                _ => Vec::new(),
            });
        }
        self.order_frame_with_inputs(frame, &spans, &input_deps)?;

        let was_in_widget = self.in_widget;
        self.in_widget = true;
        let root = self.elem(root);
        self.in_widget = was_in_widget;
        let root = root?;
        self.scopes.pop();

        let states = state_decls
            .iter()
            .enumerate()
            .map(|(i, s)| (Arc::from(s.name.name.as_str()), (first_state + i) as u16))
            .collect();
        Ok(WidgetTpl {
            name: Arc::from(d.name.name.as_str()),
            frame,
            inputs,
            states,
            root,
        })
    }

    /// Orders a widget frame, where input slots depend on their defaults.
    fn order_frame_with_inputs(
        &mut self,
        frame: u32,
        spans: &[Span],
        input_deps: &[Vec<u16>],
    ) -> Result<(), NekoError> {
        // Temporarily model inputs as value slots that carry their default's
        // dependencies, then restore.
        let original = self.prog.frames[frame as usize].slots.clone();
        for slot in self.prog.frames[frame as usize].slots.iter_mut() {
            if let SlotDef::Input(idx) = slot {
                let refs = input_deps[*idx as usize]
                    .iter()
                    .map(|s| VarRef { frame, slot: *s })
                    .collect::<Vec<_>>();
                *slot = SlotDef::Value(ExprSrc::Dyn(Arc::new(CExpr {
                    root: ENode::Const(Value::Null),
                    refs,
                })));
            }
        }
        let r = self.order_frame(frame, spans);
        let order = self.prog.frames[frame as usize].init_order.clone();
        self.prog.frames[frame as usize].slots = original;
        self.prog.frames[frame as usize].init_order = order;
        r
    }

    /// Compiles a `layout`/`with` node, including modifiers.
    fn node(
        &mut self,
        l: &LayoutNode,
        parent_widget: Option<&WidgetInfo>,
    ) -> Result<u32, NekoError> {
        let output: Arc<str> = match (&l.output, parent_widget) {
            (None, _) => Arc::from("default"),
            (Some(o), Some(_)) => Arc::from(o.name.as_str()),
            (Some(o), None) => {
                return Err(NekoError::new(
                    o.span,
                    "`in` can only be used on children of custom widgets",
                ));
            }
        };
        if let Some(w) = parent_widget
            && !w.outputs.contains(&output)
        {
            let span = l.output.as_ref().map(|o| o.span).unwrap_or(l.span);
            let name = &w.name;
            return Err(NekoError::new(
                span,
                if &*output == "default" {
                    format!(
                        "widget `{name}` has no default output; use `in <output>` to choose one of: {}",
                        w.outputs.join(", ")
                    )
                } else {
                    format!("widget `{name}` has no output named `{output}`")
                },
            ));
        }

        let mut pushed = false;
        let for_each = match &l.for_each {
            Some((name, list)) => {
                let list = self.expr(list)?;
                let frame = self.new_frame(vec![SlotDef::LoopItem]);
                let mut names = HashMap::new();
                names.insert(name.name.clone(), 0);
                self.scopes.push(Scope { frame, names });
                pushed = true;
                Some((list, frame))
            }
            None => None,
        };

        if pushed {
            self.loop_depth += 1;
        }
        let result = (|| {
            let condition = match &l.condition {
                Some(c) => Some(self.expr(c)?),
                None => None,
            };
            let elem = self.elem(l)?;
            Ok::<_, NekoError>((condition, elem))
        })();
        if pushed {
            self.scopes.pop();
            self.loop_depth -= 1;
        }
        let (condition, elem) = result?;

        let id = self.prog.nodes.len() as u32;
        self.prog.nodes.push(NodeTpl {
            output,
            for_each,
            condition,
            elem,
        });
        Ok(id)
    }

    /// Compiles an element body.
    fn elem(&mut self, l: &LayoutNode) -> Result<ElemTpl, NekoError> {
        let id = self.elem_id(l)?;
        let wname = &l.widget.name;
        let (kind, native, info) = if let Some(n) = Self::native(wname) {
            (ElemKind::Native(n), n, None)
        } else if let Some(info) = self.widgets.get(wname) {
            (
                ElemKind::Widget(info.id),
                info.native.unwrap(),
                Some(info.clone()),
            )
        } else {
            return Err(NekoError::new(
                l.widget.span,
                format!("unknown widget `{wname}`"),
            ));
        };
        let name = self.name(wname);

        // Frame for locals and `$value`.
        let mut slots = Vec::new();
        let mut names = HashMap::new();
        let mut spans = Vec::new();
        let mut intrinsic_slot = None;
        if native.has_value() {
            intrinsic_slot = Some(0);
            names.insert("value".to_string(), 0);
            slots.push(SlotDef::Intrinsic);
            spans.push(l.span);
        }
        let mut locals = Vec::new();
        for b in &l.body {
            match b {
                BodyItem::Local(v) => {
                    if names.contains_key(&v.name.name) {
                        return Err(NekoError::new(
                            v.name.span,
                            format!("`${}` is already defined in this block", v.name.name),
                        ));
                    }
                    names.insert(v.name.name.clone(), slots.len() as u16);
                    slots.push(SlotDef::Value(ExprSrc::Const(Value::Null)));
                    spans.push(v.name.span);
                    locals.push(v);
                }
                BodyItem::Input(v) => {
                    return Err(NekoError::new(
                        v.name.span,
                        "`input` can only be declared at the top of a `def` block",
                    ));
                }
                BodyItem::State(v) => {
                    return Err(NekoError::new(
                        v.name.span,
                        "`state` can only be declared at the top of a `def` block",
                    ));
                }
                BodyItem::Var(v) => {
                    return Err(NekoError::new(
                        v.name.span,
                        "global variables must be declared at the top level; use `local` instead",
                    ));
                }
                BodyItem::Style(s) => {
                    return Err(NekoError::new(
                        s.span,
                        "styles must be declared at the top level",
                    ));
                }
                _ => {}
            }
        }

        let frame = if slots.is_empty() {
            None
        } else {
            let f = self.new_frame(slots);
            self.scopes.push(Scope { frame: f, names });
            Some(f)
        };

        let result = self.elem_body(l, kind, native, info.as_ref(), frame, &locals, &spans);
        if frame.is_some() {
            self.scopes.pop();
        }
        let (fields, (inherit, target), inputs, classes, triggers, emits, children) = result?;

        Ok(ElemTpl {
            kind,
            name,
            native,
            frame,
            intrinsic_slot,
            id,
            fields,
            inherit,
            target,
            inputs,
            classes,
            triggers,
            emits,
            children,
        })
    }

    /// Checks the `id` of an element: ids must be unique, and cannot be used
    /// where an element can exist several times.
    fn elem_id(&mut self, l: &LayoutNode) -> Result<Option<Arc<str>>, NekoError> {
        let mut id = None;
        for b in &l.body {
            let BodyItem::Id(name) = b else {
                continue;
            };
            if id.is_some() {
                return Err(NekoError::new(
                    name.span,
                    "an element can only have one `id`",
                ));
            }
            if self.loop_depth > 0 {
                return Err(NekoError::new(
                    name.span,
                    "elements inside `for` loops cannot have an `id`, since there can be many of them",
                ));
            }
            if self.in_widget {
                return Err(NekoError::new(
                    name.span,
                    "elements inside widget definitions cannot have an `id`, since a widget can be used many times; give the `id` where the widget is used instead",
                ));
            }
            if self.ids.contains(&name.name) {
                return Err(NekoError::new(
                    name.span,
                    format!("the id `{}` is already used", name.name),
                ));
            }
            self.ids.push(name.name.clone());
            id = Some(Arc::from(name.name.as_str()));
        }
        Ok(id)
    }

    /// Compiles the items of an element body.
    #[allow(clippy::type_complexity, clippy::too_many_arguments)]
    fn elem_body(
        &mut self,
        l: &LayoutNode,
        kind: ElemKind,
        native: NativeKind,
        info: Option<&WidgetInfo>,
        frame: Option<u32>,
        locals: &[&VarDecl],
        spans: &[Span],
    ) -> Result<
        (
            Vec<(PropId, ExprSrc)>,
            (Vec<PropId>, Vec<PropId>),
            Vec<(u16, ExprSrc)>,
            Vec<(u16, Option<ExprSrc>)>,
            Vec<Arc<TriggerTpl>>,
            Vec<Arc<EmitTpl>>,
            Vec<ChildItem>,
        ),
        NekoError,
    > {
        if let Some(f) = frame {
            let offset = if native.has_value() { 1 } else { 0 };
            for (i, v) in locals.iter().enumerate() {
                let e = self.expr(&v.value)?;
                self.prog.frames[f as usize].slots[offset + i] = SlotDef::Value(e);
            }
            self.order_frame(f, spans)?;
        }

        let mut fields: Vec<(PropId, ExprSrc)> = Vec::new();
        let mut inherit: Vec<PropId> = Vec::new();
        let mut target: Vec<PropId> = Vec::new();
        let mut inputs: Vec<(u16, ExprSrc)> = Vec::new();
        let mut classes = Vec::new();
        let mut triggers = Vec::new();
        let mut emits = Vec::new();
        let mut children = Vec::new();

        for b in &l.body {
            match b {
                BodyItem::Prop(p) => {
                    let id = self.prop(&p.name.name);
                    let e = self.expr(&p.value)?;
                    if let Some(idx) = info.and_then(|i| i.inputs.iter().position(|x| *x == id)) {
                        if p.inherit || p.target {
                            return Err(NekoError::new(
                                p.name.span,
                                format!(
                                    "`{}` is an input of `{}`, and inputs cannot be marked `inherit` or `target`",
                                    p.name.name, l.widget.name
                                ),
                            ));
                        }
                        inputs.retain(|(i, _)| *i as usize != idx);
                        inputs.push((idx as u16, e));
                    } else {
                        if matches!(kind, ElemKind::Native(_))
                            && id.0 as usize >= KNOWN_PROPS.len()
                            && !props::is_meta(&p.name.name)
                        {
                            warn!(
                                "{}: unknown property `{}` on `{}`",
                                p.name.span, p.name.name, l.widget.name
                            );
                        }
                        fields.retain(|(i, _)| *i != id);
                        fields.push((id, e));
                        inherit.retain(|i| *i != id);
                        if p.inherit {
                            inherit.push(id);
                            self.mark_inherit(id);
                        }
                        target.retain(|i| *i != id);
                        if p.target {
                            target.push(id);
                            self.mark_target(id);
                        }
                    }
                }
                BodyItem::Class { name, condition } => {
                    let id = self.class(&name.name);
                    let cond = match condition {
                        Some(c) => Some(self.expr(c)?),
                        None => None,
                    };
                    classes.push((id, cond));
                }
                BodyItem::Child(c) => {
                    let id = self.node(c, info)?;
                    children.push(ChildItem::Node(id));
                }
                BodyItem::Output(name, span) => {
                    if !self.in_widget {
                        return Err(NekoError::new(
                            *span,
                            "outputs can only be declared inside of widget definitions",
                        ));
                    }
                    let name: Arc<str> =
                        Arc::from(name.as_ref().map(|n| n.name.as_str()).unwrap_or("default"));
                    let target: Arc<str> = Arc::from("default");
                    if let Some(w) = info
                        && !w.outputs.contains(&target)
                    {
                        return Err(NekoError::new(
                            *span,
                            format!(
                                "widget `{}` has no default output to place this output into",
                                l.widget.name
                            ),
                        ));
                    }
                    children.push(ChildItem::Output(name, target));
                }
                BodyItem::On(t) => triggers.push(Arc::new(self.trigger(t)?)),
                BodyItem::Emit(e) => {
                    if !native.is_interactive() {
                        return Err(NekoError::new(
                            e.span,
                            format!(
                                "`emit` can only be used on interactive elements (button, slider, text-input, checkbox), but `{}` is a `{}`",
                                l.widget.name,
                                native.name()
                            ),
                        ));
                    }
                    let on_ident = e.on.as_ref().unwrap();
                    let Some(on) = InteractionKind::from_name(&on_ident.name) else {
                        return Err(NekoError::new(
                            on_ident.span,
                            format!(
                                "unknown interaction `{}`; expected one of down, up, click, hover, leave, changed, submit, focus, blur",
                                on_ident.name
                            ),
                        ));
                    };
                    let value = self.expr(&e.value)?;
                    let condition = match &e.condition {
                        Some(c) => Some(self.expr(c)?),
                        None => None,
                    };
                    emits.push(Arc::new(EmitTpl {
                        on,
                        value,
                        condition,
                    }));
                }
                BodyItem::Local(_)
                | BodyItem::Input(_)
                | BodyItem::State(_)
                | BodyItem::Var(_)
                | BodyItem::Style(_)
                | BodyItem::Id(_) => {}
            }
        }

        fields.sort_by_key(|(id, _)| *id);
        Ok((
            fields,
            (inherit, target),
            inputs,
            classes,
            triggers,
            emits,
            children,
        ))
    }

    /// Compiles an `on` block.
    fn trigger(&mut self, t: &Trigger) -> Result<TriggerTpl, NekoError> {
        let class_arg = |c: &mut Compiler| -> Result<u16, NekoError> {
            match t.arg.as_ref().map(|a| &a.kind) {
                Some(ExprKind::Lit(Value::String(s))) => Ok(c.class(s)),
                _ => Err(NekoError::new(
                    t.kind.span,
                    format!(
                        "`{}` expects a class name, such as `{}(hover)`",
                        t.kind.name, t.kind.name
                    ),
                )),
            }
        };
        let expr_arg = |c: &mut Compiler| -> Result<ExprSrc, NekoError> {
            match &t.arg {
                Some(a) => c.expr(a),
                None => Err(NekoError::new(
                    t.kind.span,
                    format!(
                        "`{}` expects a variable, such as `{}($my-var)`",
                        t.kind.name, t.kind.name
                    ),
                )),
            }
        };
        let no_arg = || -> Result<(), NekoError> {
            match &t.arg {
                Some(a) => Err(NekoError::new(
                    a.span,
                    format!("`{}` takes no arguments", t.kind.name),
                )),
                None => Ok(()),
            }
        };
        let kind = match t.kind.name.as_str() {
            "load" => {
                no_arg()?;
                TriggerKind::Load
            }
            "event" => {
                no_arg()?;
                TriggerKind::Event
            }
            "class-added" => TriggerKind::ClassAdded(class_arg(self)?),
            "class-removed" => TriggerKind::ClassRemoved(class_arg(self)?),
            "changed" | "change" => TriggerKind::Changed(expr_arg(self)?),
            "push" => TriggerKind::Push(expr_arg(self)?),
            kind @ ("property-changed" | "target-changed") => {
                match t.arg.as_ref().map(|a| &a.kind) {
                    Some(ExprKind::Lit(Value::String(name))) => {
                        let p = self.prop(name);
                        match kind {
                            "property-changed" => TriggerKind::PropertyChanged(p),
                            _ => TriggerKind::TargetChanged(p),
                        }
                    }
                    _ => {
                        return Err(NekoError::new(
                            t.kind.span,
                            format!("`{kind}` expects a property name, such as `{kind}(width)`"),
                        ));
                    }
                }
            }
            kind @ ("animation-end" | "animation-stop") => {
                let anim = match t.arg.as_ref().map(|a| &a.kind) {
                    None => None,
                    Some(ExprKind::Lit(Value::String(name))) => {
                        match self.animations.get(&**name) {
                            Some(a) => Some(*a),
                            None => {
                                return Err(NekoError::new(
                                    t.arg.as_ref().unwrap().span,
                                    format!("unknown animation `{name}`"),
                                ));
                            }
                        }
                    }
                    Some(_) => {
                        return Err(NekoError::new(
                            t.kind.span,
                            format!(
                                "`{kind}` expects an animation name, such as `{kind}(fade-in)`"
                            ),
                        ));
                    }
                };
                match kind {
                    "animation-end" => TriggerKind::AnimationEnd(anim),
                    _ => TriggerKind::AnimationStop(anim),
                }
            }
            other => {
                return Err(NekoError::new(
                    t.kind.span,
                    format!(
                        "unknown trigger `{other}`; expected load, event, class-added, class-removed, changed, push, animation-end, animation-stop, property-changed or target-changed"
                    ),
                ));
            }
        };

        let arg_frame = match &t.local {
            Some(name) => {
                let f = self.new_frame(vec![SlotDef::TriggerArg]);
                let mut names = HashMap::new();
                names.insert(name.name.clone(), 0);
                self.scopes.push(Scope { frame: f, names });
                Some(f)
            }
            None => None,
        };

        let result = (|| {
            let condition = match &t.condition {
                Some(c) => Some(self.expr(c)?),
                None => None,
            };
            let mut actions = Vec::new();
            for a in &t.actions {
                actions.push(match a {
                    Action::Play(p) => ActionTpl::Play(self.play(p)?),
                    Action::Set(p) => {
                        let id = self.prop(&p.name.name);
                        if p.inherit {
                            self.mark_inherit(id);
                        }
                        if p.target {
                            self.mark_target(id);
                        }
                        let flags = PropFlags {
                            inherit: p.inherit,
                            target: p.target,
                        };
                        ActionTpl::Set(id, self.expr(&p.value)?, flags)
                    }
                    Action::Emit(e) => {
                        let (value, cond) = self.emit_action(e)?;
                        ActionTpl::Emit(value, cond)
                    }
                    Action::SetState(name, value) => {
                        let r = self.lookup(&name.name).filter(|r| {
                            matches!(
                                self.prog.frames[r.frame as usize].slots.get(r.slot as usize),
                                Some(SlotDef::State(_))
                            )
                        });
                        let Some(r) = r else {
                            return Err(NekoError::new(
                                name.span,
                                format!(
                                    "`{}` is not a `state` of this widget; `set` can only change a `state` declared in the `def` it is written in",
                                    name.name
                                ),
                            ));
                        };
                        ActionTpl::SetState(r, self.expr(value)?)
                    }
                });
            }
            Ok::<_, NekoError>((condition, actions))
        })();
        if arg_frame.is_some() {
            self.scopes.pop();
        }
        let (condition, actions) = result?;

        Ok(TriggerTpl {
            kind,
            arg_frame,
            condition,
            actions,
        })
    }

    /// Compiles a `play` statement.
    fn play(&mut self, p: &PlayStmt) -> Result<PlayTpl, NekoError> {
        let anim = if p.animation.name == "none" {
            None
        } else {
            match self.animations.get(&p.animation.name) {
                Some(a) => Some(*a),
                None => {
                    return Err(NekoError::new(
                        p.animation.span,
                        format!("unknown animation `{}`", p.animation.name),
                    ));
                }
            }
        };
        let duration = match &p.duration {
            Some(d) => Some(self.expr(d)?),
            None => None,
        };
        let speed = match &p.speed {
            Some(s) => Some(self.expr(s)?),
            None => None,
        };
        if let Some(ExprSrc::Const(v)) = &speed
            && !v.as_f64().is_some_and(|n| n >= 0.0)
        {
            return Err(NekoError::new(
                p.speed.as_ref().unwrap().span,
                format!("`at` expects a speed of 0 or more, found {v}"),
            ));
        }
        let loops = match &p.loops {
            Some(s) => Some(self.expr(s)?),
            None => None,
        };
        if let Some(ExprSrc::Const(v)) = &loops
            && !v.as_f64().is_some_and(|n| n >= 0.0)
        {
            return Err(NekoError::new(
                p.loops.as_ref().unwrap().span,
                format!("`loop` expects a number of loops of 0 or more, found {v}"),
            ));
        }
        let and = match &p.and {
            Some(a) => Some(Box::new(self.play(a)?)),
            None => None,
        };
        let then = self.then(p.then.as_deref())?;
        Ok(PlayTpl {
            anim,
            duration,
            speed,
            loops,
            cont: p.cont,
            and,
            then,
        })
    }

    /// Compiles the steps after `then`.
    fn then(&mut self, t: Option<&Then>) -> Result<Option<Box<ThenTpl>>, NekoError> {
        Ok(match t {
            None => None,
            Some(Then::Play(p)) => Some(Box::new(ThenTpl::Play(self.play(p)?))),
            Some(Then::Emit(e, next)) => {
                let (value, cond) = self.emit_action(e)?;
                let next = self.then(next.as_deref())?;
                Some(Box::new(ThenTpl::Emit(value, cond, next)))
            }
        })
    }

    /// Compiles the value and condition of an `emit` outside of layouts.
    fn emit_action(&mut self, e: &EmitStmt) -> Result<(ExprSrc, Option<ExprSrc>), NekoError> {
        let cond = match &e.condition {
            Some(c) => Some(self.expr(c)?),
            None => None,
        };
        Ok((self.expr(&e.value)?, cond))
    }

    /// Compiles and flattens a style block.
    fn style(
        &mut self,
        s: &StyleBlock,
        parent_chain: &[SelPart],
        parent_cond: Option<&Expr>,
    ) -> Result<(), NekoError> {
        // Styles whose condition is false for the compile-time args are left
        // out, along with their nested styles.
        if let Some(c) = &s.condition
            && find_var(c).is_none()
            && matches!(self.expr(c)?, ExprSrc::Const(ref v) if !v.truthy())
        {
            return Ok(());
        }
        let mut chain = parent_chain.to_vec();
        let name = match &s.selector.widget {
            Some(w) => {
                if Self::native(&w.name).is_none() && !self.widgets.contains_key(&w.name) {
                    return Err(NekoError::new(
                        w.span,
                        format!("unknown widget `{}`", w.name),
                    ));
                }
                Some(self.name(&w.name))
            }
            None => None,
        };
        let part = SelPart {
            name,
            with: s
                .selector
                .with
                .iter()
                .map(|c| self.class(&c.name))
                .collect(),
            without: s
                .selector
                .without
                .iter()
                .map(|c| self.class(&c.name))
                .collect(),
        };
        chain.push(part);

        let cond_ast = match (parent_cond, &s.condition) {
            (Some(a), Some(b)) => Some(Expr {
                kind: ExprKind::Binary(BinaryOp::And, Box::new(a.clone()), Box::new(b.clone())),
                span: b.span,
            }),
            (Some(a), None) => Some(a.clone()),
            (None, Some(b)) => Some(b.clone()),
            (None, None) => None,
        };

        // Locals.
        let mut slots = Vec::new();
        let mut names = HashMap::new();
        let mut spans = Vec::new();
        let mut locals = Vec::new();
        for item in &s.body {
            if let StyleItem::Local(v) = item {
                names.insert(v.name.name.clone(), slots.len() as u16);
                slots.push(SlotDef::Value(ExprSrc::Const(Value::Null)));
                spans.push(v.name.span);
                locals.push(v);
            }
        }
        let frame = if slots.is_empty() {
            None
        } else {
            let f = self.new_frame(slots);
            self.scopes.push(Scope { frame: f, names });
            Some(f)
        };

        let result = (|| {
            if let Some(f) = frame {
                for (i, v) in locals.iter().enumerate() {
                    let e = self.expr(&v.value)?;
                    self.prog.frames[f as usize].slots[i] = SlotDef::Value(e);
                }
                self.order_frame(f, &spans)?;
            }

            let condition = match &cond_ast {
                Some(c) => Some(self.expr(c)?),
                None => None,
            };
            let widget = s
                .selector
                .widget
                .as_ref()
                .and_then(|w| self.widgets.get(&w.name))
                .cloned();

            let mut props: Vec<(PropId, ExprSrc)> = Vec::new();
            let mut inherit: Vec<PropId> = Vec::new();
            let mut target: Vec<PropId> = Vec::new();
            for item in &s.body {
                if let StyleItem::Prop(p) = item {
                    let id = self.prop(&p.name.name);
                    let e = self.expr(&p.value)?;
                    props.retain(|(i, _)| *i != id);
                    props.push((id, e));
                    if (p.inherit || p.target)
                        && let Some(w) = &widget
                        && w.inputs.contains(&id)
                    {
                        return Err(NekoError::new(
                            p.name.span,
                            format!(
                                "`{}` is an input of `{}`, and inputs cannot be marked `inherit` or `target`",
                                p.name.name, w.name
                            ),
                        ));
                    }
                    inherit.retain(|i| *i != id);
                    if p.inherit {
                        inherit.push(id);
                        self.mark_inherit(id);
                    }
                    target.retain(|i| *i != id);
                    if p.target {
                        target.push(id);
                        self.mark_target(id);
                    }
                }
            }
            props.sort_by_key(|(id, _)| *id);
            let input_of = props
                .iter()
                .map(|(id, _)| {
                    widget
                        .as_ref()
                        .and_then(|w| w.inputs.iter().position(|x| x == id))
                        .map(|i| i as u16)
                })
                .collect();

            if !props.is_empty() {
                self.prog.styles.push(StyleTpl {
                    chain: chain.clone(),
                    condition,
                    frame,
                    props,
                    input_of,
                    inherit,
                    target,
                    widget: widget.map(|w| w.id),
                });
            }

            for item in &s.body {
                if let StyleItem::Nested(n) = item {
                    self.style(n, &chain, cond_ast.as_ref())?;
                }
            }
            Ok::<_, NekoError>(())
        })();
        if frame.is_some() {
            self.scopes.pop();
        }
        result
    }

    /// Compiles an animation.
    fn animation(&mut self, a: &AnimationDef) -> Result<AnimTpl, NekoError> {
        let mut anim = AnimTpl {
            name: Arc::from(a.name.name.as_str()),
            time: ExprSrc::Const(Value::Number(1.0)),
            looping: ExprSrc::Const(Value::Bool(false)),
            ease: ExprSrc::Const(Value::from("linear")),
            keyframes: Vec::new(),
            inherit: Vec::new(),
            emits: Vec::new(),
        };
        for s in &a.settings {
            let e = self.expr(&s.value)?;
            match s.name.name.as_str() {
                "time" | "duration" => anim.time = e,
                "loop" => anim.looping = e,
                "ease" | "easing" => anim.ease = e,
                other => {
                    return Err(NekoError::new(
                        s.name.span,
                        format!("unknown animation setting `{other}`; expected time, loop or ease"),
                    ));
                }
            }
        }
        // Plain number positions are normalized so the smallest is at 0 and
        // the largest is at 1: `0, 5, 10` becomes `0, 0.5, 1`. Percentages
        // are already normalized and are used as-is.
        let numbers = a.keyframes.iter().filter_map(|k| match k.pos {
            KeyframePos::Number(n) => Some(n),
            KeyframePos::Percent(_) => None,
        });
        let first = numbers.clone().fold(f64::INFINITY, f64::min);
        let last = numbers.fold(f64::NEG_INFINITY, f64::max);
        let range = last - first;
        for kf in &a.keyframes {
            let pos = match kf.pos {
                KeyframePos::Percent(p) => p / 100.0,
                KeyframePos::Number(n) if range > 0.0 => (n - first) / range,
                KeyframePos::Number(_) => 0.0,
            } as f32;
            let mut out = Vec::new();
            for p in &kf.props {
                let id = self.prop(&p.name.name);
                if p.target {
                    return Err(NekoError::new(
                        p.name.span,
                        "keyframes cannot use the `target` flag; use the `target` keyword to read a property's target",
                    ));
                }
                self.keyframe_prop = Some(id);
                let e = self.expr(&p.value);
                self.keyframe_prop = None;
                out.push((id, e?));
                if p.inherit && !anim.inherit.contains(&id) {
                    anim.inherit.push(id);
                    self.mark_inherit(id);
                }
            }
            for e in &kf.emits {
                let (value, cond) = self.emit_action(e)?;
                anim.emits.push((pos, value, cond));
            }
            anim.keyframes.push((pos, out));
        }
        let by_pos = |a: &f32, b: &f32| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal);
        anim.keyframes.sort_by(|a, b| by_pos(&a.0, &b.0));
        anim.emits.sort_by(|a, b| by_pos(&a.0, &b.0));
        if anim.keyframes.is_empty() {
            return Err(NekoError::new(
                a.span,
                "animations need at least one keyframe",
            ));
        }
        Ok(anim)
    }

    /// Resolves a variable name to a slot reference.
    fn lookup(&self, name: &str) -> Option<VarRef> {
        for s in self.scopes.iter().rev() {
            if let Some(slot) = s.names.get(name) {
                return Some(VarRef {
                    frame: s.frame,
                    slot: *slot,
                });
            }
        }
        None
    }

    /// Compiles an expression.
    fn expr(&mut self, e: &Expr) -> Result<ExprSrc, NekoError> {
        let mut refs = Vec::new();
        let node = self.enode(e, &mut refs)?;
        let node = fold(node).map_err(|m| NekoError::new(e.span, m))?;
        Ok(match node {
            ENode::Const(v) => ExprSrc::Const(v),
            root => ExprSrc::Dyn(Arc::new(CExpr { root, refs })),
        })
    }

    /// Compiles an expression tree, collecting variable references.
    fn enode(&mut self, e: &Expr, refs: &mut Vec<VarRef>) -> Result<ENode, NekoError> {
        // `current`, `target`, `current.<prop>` and `target.<prop>` in
        // keyframes.
        if let Some(kp) = self.keyframe_prop {
            let special = |e: &Expr| match &e.kind {
                ExprKind::Lit(Value::String(s)) if &**s == "current" => Some(CURRENT_FRAME),
                ExprKind::Lit(Value::String(s)) if &**s == "target" => Some(TARGET_FRAME),
                _ => None,
            };
            let found = match &e.kind {
                ExprKind::Field(inner, name) => special(inner).map(|f| (f, self.prop(name))),
                _ => special(e).map(|f| (f, kp)),
            };
            if let Some((frame, prop)) = found {
                let r = VarRef {
                    frame,
                    slot: prop.0,
                };
                let idx = match refs.iter().position(|x| *x == r) {
                    Some(i) => i,
                    None => {
                        refs.push(r);
                        refs.len() - 1
                    }
                };
                return Ok(ENode::Ref(idx as u16));
            }
        }
        Ok(match &e.kind {
            ExprKind::Lit(v) => ENode::Const(v.clone()),
            ExprKind::Arg(name) => match self.args.iter().find(|(n, _)| **n == **name) {
                Some((_, v)) => ENode::Const(v.clone()),
                None => {
                    return Err(NekoError::new(
                        e.span,
                        format!(
                            "unknown compile-time arg `@{name}`; declare it with `arg {name} of [...];`"
                        ),
                    ));
                }
            },
            ExprKind::Var(name) => {
                let Some(r) = self.lookup(name) else {
                    let hint = if name == "value" {
                        " (`$value` is only available inside of slider, text-input and checkbox elements)"
                    } else {
                        ""
                    };
                    return Err(NekoError::new(
                        e.span,
                        format!("unknown variable `${name}`{hint}"),
                    ));
                };
                let idx = match refs.iter().position(|x| *x == r) {
                    Some(i) => i,
                    None => {
                        refs.push(r);
                        refs.len() - 1
                    }
                };
                ENode::Ref(idx as u16)
            }
            ExprKind::List(items) => ENode::List(
                items
                    .iter()
                    .map(|i| self.enode(i, refs))
                    .collect::<Result<_, _>>()?,
            ),
            ExprKind::Dict(items) => {
                let mut out = Vec::new();
                for (k, v) in items {
                    out.push((Arc::from(k.as_str()), self.enode(v, refs)?));
                }
                ENode::Dict(out)
            }
            ExprKind::Unary(op, a) => ENode::Unary(*op, Box::new(self.enode(a, refs)?)),
            ExprKind::Binary(op, a, b) => ENode::Binary(
                *op,
                Box::new(self.enode(a, refs)?),
                Box::new(self.enode(b, refs)?),
            ),
            ExprKind::IfElse(c, a, b) => ENode::IfElse(
                Box::new(self.enode(c, refs)?),
                Box::new(self.enode(a, refs)?),
                Box::new(self.enode(b, refs)?),
            ),
            ExprKind::Field(a, name) => {
                ENode::Field(Box::new(self.enode(a, refs)?), Arc::from(name.as_str()))
            }
            ExprKind::Index(a, i) => ENode::Index(
                Box::new(self.enode(a, refs)?),
                Box::new(self.enode(i, refs)?),
            ),
            ExprKind::Call(name, args) => {
                let Some(f) = find_builtin(name) else {
                    return Err(NekoError::new(e.span, format!("unknown function `{name}`")));
                };
                if args.len() < f.min_args || args.len() > f.max_args {
                    let expected = if f.min_args == f.max_args {
                        format!("{}", f.min_args)
                    } else {
                        format!("{} to {}", f.min_args, f.max_args)
                    };
                    return Err(NekoError::new(
                        e.span,
                        format!("{name}() takes {expected} arguments, found {}", args.len()),
                    ));
                }
                ENode::Call(
                    f,
                    args.iter()
                        .map(|a| self.enode(a, refs))
                        .collect::<Result<_, _>>()?,
                )
            }
        })
    }
}

/// Sets a per-property flag, growing the list as needed.
fn set_flag(list: &mut Vec<bool>, id: PropId) {
    if list.len() <= id.0 as usize {
        list.resize(id.0 as usize + 1, false);
    }
    list[id.0 as usize] = true;
}

/// Finds a `$variable` in an expression.
fn find_var(e: &Expr) -> Option<Span> {
    match &e.kind {
        ExprKind::Var(_) => Some(e.span),
        ExprKind::Lit(_) | ExprKind::Arg(_) => None,
        ExprKind::List(items) | ExprKind::Call(_, items) => items.iter().find_map(find_var),
        ExprKind::Dict(items) => items.iter().find_map(|(_, v)| find_var(v)),
        ExprKind::Unary(_, a) | ExprKind::Field(a, _) => find_var(a),
        ExprKind::Binary(_, a, b) | ExprKind::Index(a, b) => find_var(a).or_else(|| find_var(b)),
        ExprKind::IfElse(c, a, b) => find_var(c).or_else(|| find_var(a)).or_else(|| find_var(b)),
    }
}

/// Collects the outputs declared within a widget body, including those nested
/// in children.
fn collect_outputs(body: &[BodyItem], out: &mut Vec<Arc<str>>) -> Result<(), NekoError> {
    for b in body {
        match b {
            BodyItem::Output(name, span) => {
                let n: Arc<str> =
                    Arc::from(name.as_ref().map(|n| n.name.as_str()).unwrap_or("default"));
                if out.contains(&n) {
                    return Err(NekoError::new(
                        *span,
                        format!("output `{n}` is already defined"),
                    ));
                }
                out.push(n);
            }
            BodyItem::Child(c) => collect_outputs(&c.body, out)?,
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
