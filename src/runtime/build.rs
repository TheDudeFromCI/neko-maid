//! Instantiation and destruction of elements and fragments.

use std::sync::Arc;

use smallvec::SmallVec;

use super::arena::Id;
use super::*;
use crate::compile::{ChildItem, ElemKind, ElemTpl, SlotDef, TriggerKind};

/// Data forwarded from widget usages to the root element of the widget.
#[derive(Default)]
struct Fwd {
    /// Forwarded properties. Earlier entries have priority.
    fields: Vec<(PropId, BSrc)>,
    /// The forwarded properties marked `inherit`.
    inherit: SmallVec<[PropId; 2]>,
    /// The forwarded properties marked `target`.
    target: SmallVec<[PropId; 2]>,
    /// Forwarded classes.
    classes: Vec<(u16, Option<BSrc>)>,
    /// Forwarded triggers.
    triggers: Vec<BoundTrigger>,
    /// Widget names of the chain.
    names: SmallVec<[u16; 2]>,
    /// Widget levels of the chain.
    levels: SmallVec<[Level; 1]>,
    /// The shared `$value` cell.
    intrinsic: Option<Id>,
    /// The `id`, from the outermost widget usage that gives one.
    id: Option<Arc<str>>,
}

impl Runtime {
    /// Returns the element template for a reference.
    fn tpl(program: &Program, r: TplRef) -> &ElemTpl {
        match r {
            TplRef::Node(n) => &program.nodes[n as usize].elem,
            TplRef::Widget(w) => &program.widgets[w as usize].root,
        }
    }

    /// Builds the global frame, styles and top level layouts.
    pub(super) fn build(&mut self) {
        let program = self.program.clone();

        // Globals.
        self.global_frame = self.create_frame(0, None, &mut |_, _, _| Id::NULL);

        // Styles.
        for (i, s) in program.styles.iter().enumerate() {
            let frame = match s.frame {
                Some(f) => self.create_frame(f, Some(self.global_frame), &mut |_, _, _| Id::NULL),
                None => self.global_frame,
            };
            let mut rt = StyleRt::default();
            for (p, src) in &s.props {
                let b = self.bind(src, frame);
                if let BSrc::Cell(c) = b {
                    rt.has_dyn_props = true;
                    self.add_effect(c, Effect::StyleProp(i as u32, *p));
                    self.max_style_height = self.max_style_height.max(self.cells[c].height);
                }
                rt.props.push(b);
            }
            if let Some(c) = &s.condition {
                let b = self.bind(c, frame);
                if let BSrc::Cell(c) = b {
                    self.add_effect(c, Effect::StyleCond(i as u32));
                }
                rt.cond = Some(b);
            }
            self.styles.push(rt);
        }

        // Layouts.
        let ctx = Ctx {
            frame: self.global_frame,
            inst: None,
            parent: None,
        };
        let mut items = Vec::new();
        for &n in &program.roots {
            self.inst_node(n, ctx, &mut items);
        }
        self.root_children = items;
        self.children_dirty.push(None);
    }

    /// Creates a frame and initializes its slots. `fill` creates the cells of
    /// non-value slots.
    pub(super) fn create_frame(
        &mut self,
        tpl: u32,
        parent: Option<Id>,
        fill: &mut dyn FnMut(&mut Runtime, &SlotDef, Id) -> Id,
    ) -> Id {
        let program = self.program.clone();
        let def = &program.frames[tpl as usize];
        let frame = self.frames.insert(Frame {
            tpl,
            parent,
            slots: vec![Id::NULL; def.slots.len()],
        });
        self.own(Owned::Frame(frame));
        for &slot in &def.init_order {
            let sd = &def.slots[slot as usize];
            let cell = match sd {
                SlotDef::Value(src) => self.bind_cell(src, frame),
                other => fill(self, other, frame),
            };
            self.frames[frame].slots[slot as usize] = cell;
        }
        frame
    }

    /// Instantiates a node, with its `for` and `if` modifiers.
    pub(super) fn inst_node(&mut self, node: u32, ctx: Ctx, out: &mut Vec<FragItem>) {
        let program = self.program.clone();
        let tpl = &program.nodes[node as usize];
        let Some((list, _)) = &tpl.for_each else {
            self.inst_cond(node, ctx, out);
            return;
        };

        let list = self.bind(list, ctx.frame);
        let frag = self.frags.insert(Frag {
            kind: FragKind::For {
                node,
                ctx,
                list: list.clone(),
                items: Vec::new(),
            },
            owned: Vec::new(),
            items: Vec::new(),
        });
        self.own(Owned::Frag(frag));
        if let BSrc::Cell(c) = list {
            self.add_effect(c, Effect::For(frag));
        }
        self.update_for(frag);
        out.push(FragItem::Frag(frag));
    }

    /// Instantiates a node's element, with its `if` modifier.
    fn inst_cond(&mut self, node: u32, ctx: Ctx, out: &mut Vec<FragItem>) {
        let program = self.program.clone();
        let tpl = &program.nodes[node as usize];
        if let ElemKind::Widget(w) = tpl.elem.kind
            && ctx.inst.map_or(0, |i| self.insts[i].depth) >= MAX_WIDGET_DEPTH
        {
            let name = &program.widgets[w as usize].name;
            self.report(format!(
                "widgets are nested more than {MAX_WIDGET_DEPTH} levels deep; `{name}` was \
                 not created. A widget that uses itself needs an `if` or `for` that stops it"
            ));
            return;
        }
        match &tpl.condition {
            None => {
                let e = self.inst_elem(TplRef::Node(node), ctx, Fwd::default());
                out.push(FragItem::Elem(e));
            }
            Some(ExprSrc::Const(v)) => {
                if v.truthy() {
                    let e = self.inst_elem(TplRef::Node(node), ctx, Fwd::default());
                    out.push(FragItem::Elem(e));
                }
            }
            Some(src) => {
                let cond = self.bind_cell(src, ctx.frame);
                let frag = self.frags.insert(Frag {
                    kind: FragKind::If {
                        node,
                        ctx,
                        cond,
                        shown: false,
                    },
                    owned: Vec::new(),
                    items: Vec::new(),
                });
                self.own(Owned::Frag(frag));
                self.add_effect(cond, Effect::If(frag));
                self.update_if(frag);
                out.push(FragItem::Frag(frag));
            }
        }
    }

    /// Shows or hides the content of an `if` fragment.
    pub(super) fn update_if(&mut self, frag: Id) {
        let Some(f) = self.frags.get(frag) else {
            return;
        };
        let FragKind::If {
            node,
            ctx,
            cond,
            shown,
        } = f.kind
        else {
            return;
        };
        let show = self.cells.get(cond).is_some_and(|c| c.value.truthy());
        if show == shown {
            return;
        }
        if show {
            self.owners.push(Vec::new());
            let e = self.inst_elem(TplRef::Node(node), ctx, Fwd::default());
            let owned = self.owners.pop().unwrap();
            let f = &mut self.frags[frag];
            f.owned = owned;
            f.items = vec![FragItem::Elem(e)];
        } else {
            let f = &mut self.frags[frag];
            let owned = std::mem::take(&mut f.owned);
            f.items.clear();
            self.destroy_all(owned);
        }
        if let FragKind::If { shown, .. } = &mut self.frags[frag].kind {
            *shown = show;
        }
        self.children_dirty.push(ctx.parent);
    }

    /// Updates the iterations of a `for` fragment to match its list.
    pub(super) fn update_for(&mut self, frag: Id) {
        let Some(f) = self.frags.get(frag) else {
            return;
        };
        let FragKind::For {
            node,
            ctx,
            ref list,
            ref items,
        } = f.kind
        else {
            return;
        };
        let list_value = self.read(list);
        let old_items = items.clone();
        let values: &[Value] = match &list_value {
            Value::List(l) => l,
            Value::Null => &[],
            other => {
                let msg = format!("`for` expects a list, found a {}", other.type_name());
                self.report(msg);
                &[]
            }
        };
        let (n, m) = (values.len(), old_items.len());

        for (i, item) in old_items.iter().enumerate().take(n.min(m)) {
            self.set_source(*item, values[i].clone());
        }

        if n > m {
            let program = self.program.clone();
            let loop_frame = program.nodes[node as usize].for_each.as_ref().unwrap().1;
            for v in values.iter().take(n).skip(m) {
                self.owners.push(Vec::new());
                let mut item_cell = Id::NULL;
                let frame = self.create_frame(loop_frame, Some(ctx.frame), &mut |rt, _, _| {
                    item_cell = rt.new_source(v.clone());
                    item_cell
                });
                let mut items = Vec::new();
                let ictx = Ctx { frame, ..ctx };
                self.inst_cond(node, ictx, &mut items);
                let owned = self.owners.pop().unwrap();
                let iter = self.frags.insert(Frag {
                    kind: FragKind::Static,
                    owned,
                    items,
                });
                let f = &mut self.frags[frag];
                f.owned.push(Owned::Frag(iter));
                f.items.push(FragItem::Frag(iter));
                if let FragKind::For { items, .. } = &mut f.kind {
                    items.push(item_cell);
                }
            }
        } else if n < m {
            let f = &mut self.frags[frag];
            let removed: Vec<FragItem> = f.items.drain(n..).collect();
            if let FragKind::For { items, .. } = &mut f.kind {
                items.truncate(n);
            }
            f.owned.truncate(n);
            for r in removed {
                if let FragItem::Frag(i) = r {
                    self.destroy(Owned::Frag(i));
                }
            }
        }

        if n != m {
            self.children_dirty.push(ctx.parent);
        }
    }

    /// Creates the `$value` cell if needed.
    fn ensure_intrinsic(&mut self, fwd: &mut Fwd, native: NativeKind) -> Id {
        match fwd.intrinsic {
            Some(c) => c,
            None => {
                let c = self.new_source(native.default_value());
                fwd.intrinsic = Some(c);
                c
            }
        }
    }

    /// Instantiates an element template, following custom widgets down to the
    /// native element.
    fn inst_elem(&mut self, r: TplRef, ctx: Ctx, mut fwd: Fwd) -> Id {
        let program = self.program.clone();
        let tpl = Self::tpl(&program, r);

        // Body frame.
        if tpl.intrinsic_slot.is_some() {
            self.ensure_intrinsic(&mut fwd, tpl.native);
        }
        let frame = match tpl.frame {
            Some(f) => {
                let intrinsic = fwd.intrinsic;
                self.create_frame(f, Some(ctx.frame), &mut |_, sd, _| match sd {
                    SlotDef::Intrinsic => intrinsic.unwrap_or(Id::NULL),
                    _ => Id::NULL,
                })
            }
            None => ctx.frame,
        };

        // Bind fields, classes and triggers in the body frame.
        for (p, src) in &tpl.fields {
            if fwd.fields.iter().any(|(q, _)| q == p) {
                continue;
            }
            let b = self.bind(src, frame);
            fwd.fields.push((*p, b));
            if tpl.inherit.contains(p) {
                fwd.inherit.push(*p);
            }
            if tpl.target.contains(p) {
                fwd.target.push(*p);
            }
        }
        for (c, cond) in &tpl.classes {
            let b = cond.as_ref().map(|c| self.bind(c, frame));
            fwd.classes.push((*c, b));
        }
        for t in &tpl.triggers {
            fwd.triggers.push(BoundTrigger {
                tpl: t.clone(),
                frame,
            });
        }
        fwd.names.push(tpl.name);
        if fwd.id.is_none() {
            fwd.id = tpl.id.clone();
        }

        match tpl.kind {
            ElemKind::Widget(w) => {
                let wt = &program.widgets[w as usize];

                // Resolve input usage sources.
                let mut usages: Vec<Option<BSrc>> = vec![None; wt.inputs.len()];
                for (i, (name, _)) in wt.inputs.iter().enumerate() {
                    if let Some(pos) = fwd.fields.iter().position(|(p, _)| p == name) {
                        usages[i] = Some(fwd.fields.remove(pos).1);
                        fwd.inherit.retain(|p| p != name);
                        fwd.target.retain(|p| p != name);
                    } else if let Some((_, src)) =
                        tpl.inputs.iter().find(|(idx, _)| *idx as usize == i)
                    {
                        usages[i] = Some(self.bind(src, frame));
                    }
                }

                // Widget frame.
                let max_style_height = self.max_style_height;
                let mut input_cells: SmallVec<[Id; 4]> =
                    SmallVec::from_elem(Id::NULL, wt.inputs.len());
                let global = self.global_frame;
                let wframe = self.create_frame(wt.frame, Some(global), &mut |rt, sd, frame| {
                    let i = match sd {
                        SlotDef::Input(i) => i,
                        // Takes the value of its expression whenever that
                        // changes, and `set` changes it in between.
                        SlotDef::State(src) => {
                            let b = rt.bind(src, frame);
                            let state = rt.new_source(rt.read(&b));
                            if let BSrc::Cell(c) = b {
                                rt.add_effect(c, Effect::State(state));
                            }
                            return state;
                        }
                        _ => return Id::NULL,
                    };
                    let i = *i as usize;
                    let default = rt.bind(&wt.inputs[i].1, frame);
                    let usage = usages[i].take();
                    let mut height = max_style_height + 1;
                    let mut deps = SmallVec::<[Id; 2]>::new();
                    for b in usage.iter().chain(std::iter::once(&default)) {
                        if let BSrc::Cell(c) = b {
                            height = height.max(rt.cells[*c].height + 1);
                            deps.push(*c);
                        }
                    }
                    let value = match usage.as_ref().map(|u| rt.read(u)) {
                        Some(v) if !v.is_null() => v,
                        _ => rt.read(&default),
                    };
                    let cell = rt.cells.insert(Cell {
                        value,
                        kind: CellKind::Input {
                            elem: Id::NULL,
                            widget: w,
                            input: i as u16,
                            usage,
                            default,
                        },
                        height,
                        dependents: Vec::new(),
                        effects: Vec::new(),
                        queued: false,
                    });
                    rt.own(Owned::Cell(cell));
                    for d in deps {
                        rt.add_dependent(d, cell);
                    }
                    input_cells[i] = cell;
                    cell
                });
                let states = wt
                    .states
                    .iter()
                    .map(|(_, slot)| self.frames[wframe].slots[*slot as usize])
                    .collect();
                fwd.levels.push(Level {
                    widget: w,
                    inputs: input_cells,
                    states,
                });

                let depth = ctx.inst.map_or(0, |i| self.insts[i].depth) + 1;
                let inst = self.insts.insert(Inst {
                    usage: r,
                    frame,
                    inst: ctx.inst,
                    depth,
                });
                self.own(Owned::Inst(inst));

                let wctx = Ctx {
                    frame: wframe,
                    inst: Some(inst),
                    parent: ctx.parent,
                };
                self.inst_elem(TplRef::Widget(w), wctx, fwd)
            }
            ElemKind::Native(native) => self.create_elem(tpl, native, frame, ctx, fwd),
        }
    }

    /// Creates a native element.
    fn create_elem(
        &mut self,
        tpl: &ElemTpl,
        native: NativeKind,
        frame: Id,
        ctx: Ctx,
        fwd: Fwd,
    ) -> Id {
        let mut fields = fwd.fields;
        fields.sort_by_key(|(p, _)| *p);
        let class_decls: SmallVec<[(u16, Option<Id>); 4]> = fwd
            .classes
            .iter()
            .filter_map(|(c, cond)| match cond {
                None => Some((*c, None)),
                Some(BSrc::Const(v)) => v.truthy().then_some((*c, None)),
                Some(BSrc::Cell(cell)) => Some((*c, Some(*cell))),
            })
            .collect();

        let elem = self.elems.insert(Elem {
            id: None,
            entity: None,
            internal: None,
            native,
            parent: ctx.parent,
            names: fwd.names,
            levels: fwd.levels,
            classes: SmallVec::new(),
            class_decls,
            native_classes: SmallVec::new(),
            fields,
            overrides: Vec::new(),
            inherit_fields: fwd.inherit,
            inherit_overrides: SmallVec::new(),
            target_fields: fwd.target,
            target_overrides: SmallVec::new(),
            held: Vec::new(),
            anim_values: Vec::new(),
            anim_inherit: SmallVec::new(),
            tracks: Vec::new(),
            prop_watch: SmallVec::new(),
            cands: Vec::new(),
            dirty: SmallVec::new(),
            in_dirty_list: false,
            children: Vec::new(),
            triggers: fwd.triggers,
            intrinsic: fwd.intrinsic,
            value_prop: Value::Null,
            scroll: None,
        });
        self.own(Owned::Elem(elem));

        // Hook up effects that were created before the element existed.
        let e = &self.elems[elem];
        let field_cells: SmallVec<[(Id, PropId); 8]> = e
            .fields
            .iter()
            .filter_map(|(p, b)| match b {
                BSrc::Cell(c) => Some((*c, *p)),
                _ => None,
            })
            .collect();
        let class_cells: SmallVec<[(Id, u16); 4]> = e
            .class_decls
            .iter()
            .filter_map(|(c, cell)| cell.map(|cell| (cell, *c)))
            .collect();
        let input_cells: SmallVec<[Id; 4]> = e
            .levels
            .iter()
            .flat_map(|l| l.inputs.iter().copied())
            .collect();
        for (c, p) in field_cells {
            self.add_effect(c, Effect::ElemProp(elem, p));
        }
        for (cell, c) in class_cells {
            self.add_effect(cell, Effect::ClassCond(elem, c));
        }
        for c in input_cells {
            if let Some(Cell {
                kind: CellKind::Input { elem: e, .. },
                ..
            }) = self.cells.get_mut(c)
            {
                *e = elem;
            }
        }
        if let Some(c) = fwd.intrinsic {
            self.add_effect(c, Effect::ElemProp(elem, crate::compile::props::VALUE));
        }

        // Classes and styles.
        self.compute_classes(elem);
        self.init_styles(elem);

        // Initial properties.
        let mut props: SmallVec<[PropId; 8]> = SmallVec::new();
        {
            let e = &self.elems[elem];
            props.extend(e.fields.iter().map(|(p, _)| *p));
            for c in &e.cands {
                if c.active {
                    for (p, _) in &self.program.styles[c.style as usize].props {
                        if !props.contains(p) {
                            props.push(*p);
                        }
                    }
                }
            }
        }
        if native.has_value() && !props.contains(&crate::compile::props::VALUE) {
            props.push(crate::compile::props::VALUE);
        }
        // Properties passed down by ancestors.
        for (i, inherited) in self.program.inherit_props.iter().enumerate() {
            let p = PropId(i as u16);
            if *inherited && !props.contains(&p) && self.resolve(elem, p).is_some() {
                props.push(p);
            }
        }
        for p in props {
            self.mark_prop_dirty(elem, p);
        }

        // Named elements get back the state they had before they were last
        // destroyed or rebuilt.
        if let Some(id) = fwd.id {
            if self.named.contains_key(&id) {
                self.report(format!(
                    "the id `{id}` is used by more than one element; only the first keeps its state"
                ));
            } else {
                self.named.insert(id.clone(), elem);
                self.elems[elem].id = Some(id.clone());
                if let Some(state) = self.saved.remove(&id) {
                    self.restore_elem_state(elem, state);
                }
            }
        }

        // Triggers.
        let triggers = self.elems[elem].triggers.clone();
        for (i, t) in triggers.iter().enumerate() {
            match &t.tpl.kind {
                TriggerKind::Load => self.pending_loads.push((elem, i as u16)),
                TriggerKind::Event => self.event_handlers.push((elem, i as u16)),
                TriggerKind::DownOutside => self.outside_handlers.push((elem, i as u16)),
                TriggerKind::Changed(src) | TriggerKind::Push(src) => {
                    let watched = match src {
                        ExprSrc::Dyn(e)
                            if e.refs.len() == 1
                                && matches!(e.root, crate::compile::expr::ENode::Ref(0)) =>
                        {
                            self.lookup(t.frame, e.refs[0].frame, e.refs[0].slot)
                        }
                        _ => match self.bind(src, t.frame) {
                            BSrc::Cell(c) => Some(c),
                            BSrc::Const(_) => None,
                        },
                    };
                    if let Some(c) = watched {
                        self.add_effect(c, Effect::Trigger(elem, i as u16));
                    }
                }
                TriggerKind::PropertyChanged(p) => {
                    let v = self.resolve(elem, *p).cloned().unwrap_or_default();
                    self.elems[elem].prop_watch.push((*p, i as u16, false, v));
                }
                TriggerKind::TargetChanged(p) => {
                    let v = self.resolve_target(elem, *p).cloned().unwrap_or_default();
                    self.elems[elem].prop_watch.push((*p, i as u16, true, v));
                }
                TriggerKind::ClassAdded(_)
                | TriggerKind::ClassRemoved(_)
                | TriggerKind::Interaction(_)
                | TriggerKind::AnimationEnd(_)
                | TriggerKind::AnimationStop(_) => {}
            }
        }

        self.spawned.push(elem);
        self.children_dirty.push(ctx.parent);

        // Children.
        let cctx = Ctx {
            frame,
            inst: ctx.inst,
            parent: Some(elem),
        };
        let mut items = Vec::new();
        self.inst_children(&tpl.children, cctx, &mut items);
        self.elems[elem].children = items;
        self.children_dirty.push(Some(elem));

        elem
    }

    /// Instantiates a children list.
    fn inst_children(&mut self, children: &[ChildItem], ctx: Ctx, out: &mut Vec<FragItem>) {
        for c in children {
            match c {
                ChildItem::Node(n) => self.inst_node(*n, ctx, out),
                ChildItem::Output(name, _) => self.inst_output(name, ctx, out),
            }
        }
    }

    /// Instantiates the usage children placed into an output.
    fn inst_output(&mut self, name: &Arc<str>, ctx: Ctx, out: &mut Vec<FragItem>) {
        let Some(inst) = ctx.inst.and_then(|i| self.insts.get(i)) else {
            return;
        };
        let (usage, uframe, uinst) = (inst.usage, inst.frame, inst.inst);
        let program = self.program.clone();
        let utpl = Self::tpl(&program, usage);
        let uctx = Ctx {
            frame: uframe,
            inst: uinst,
            parent: ctx.parent,
        };
        for c in &utpl.children {
            match c {
                ChildItem::Node(n) if program.nodes[*n as usize].output == *name => {
                    self.inst_node(*n, uctx, out);
                }
                ChildItem::Output(oname, target) if target == name => {
                    self.inst_output(oname, uctx, out);
                }
                _ => {}
            }
        }
    }

    /// Destroys a list of owned objects.
    pub(super) fn destroy_all(&mut self, owned: Vec<Owned>) {
        for o in owned.into_iter().rev() {
            self.destroy(o);
        }
    }

    /// Destroys an owned object.
    pub(super) fn destroy(&mut self, o: Owned) {
        match o {
            Owned::Cell(c) => {
                self.cells.remove(c);
            }
            Owned::Frame(f) => {
                self.frames.remove(f);
            }
            Owned::Inst(i) => {
                self.insts.remove(i);
            }
            Owned::Elem(e) => {
                if let Some(id) = self.elems.get(e).and_then(|el| el.id.clone())
                    && self.named.get(&id) == Some(&e)
                {
                    let state = self.elem_state(e);
                    self.saved.insert(id.clone(), state);
                    self.named.remove(&id);
                }
                if let Some(el) = self.elems.remove(e)
                    && let Some(ent) = el.entity
                {
                    self.despawned.push(ent);
                }
            }
            Owned::Frag(f) => {
                if let Some(fr) = self.frags.remove(f) {
                    self.destroy_all(fr.owned);
                }
            }
        }
    }
}
