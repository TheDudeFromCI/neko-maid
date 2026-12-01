//! Classes, style matching and property resolution.

use smallvec::SmallVec;

use super::arena::Id;
use super::*;
use crate::compile::props::{self, native_class};
use crate::compile::{SelPart, TriggerKind};

impl Runtime {
    /// Computes the declared classes of a new element.
    pub(super) fn compute_classes(&mut self, elem: Id) {
        let e = &self.elems[elem];
        let mut classes: SmallVec<[u16; 4]> = SmallVec::new();
        for (c, cond) in &e.class_decls {
            let on = match cond {
                None => true,
                Some(cell) => self.cells.get(*cell).is_some_and(|c| c.value.truthy()),
            };
            if on && !classes.contains(c) {
                classes.push(*c);
            }
        }
        self.elems[elem].classes = classes;
    }

    /// Returns whether a class should currently be present on an element.
    fn class_wanted(&self, elem: Id, class: u16) -> bool {
        let Some(e) = self.elems.get(elem) else {
            return false;
        };
        if e.native_classes.contains(&class) {
            return true;
        }
        e.class_decls.iter().any(|(c, cond)| {
            *c == class
                && match cond {
                    None => true,
                    Some(cell) => self.cells.get(*cell).is_some_and(|c| c.value.truthy()),
                }
        })
    }

    /// Re-evaluates whether an element has a class, and reacts to changes.
    pub(super) fn refresh_class(&mut self, elem: Id, class: u16) {
        let wanted = self.class_wanted(elem, class);
        let Some(e) = self.elems.get_mut(elem) else {
            return;
        };
        let has = e.classes.contains(&class);
        if wanted == has {
            return;
        }
        if wanted {
            e.classes.push(class);
        } else {
            e.classes.retain(|c| *c != class);
        }

        // Class triggers.
        let fire: SmallVec<[u16; 2]> = e
            .triggers
            .iter()
            .enumerate()
            .filter(|(_, t)| match t.tpl.kind {
                TriggerKind::ClassAdded(c) => wanted && c == class,
                TriggerKind::ClassRemoved(c) => !wanted && c == class,
                _ => false,
            })
            .map(|(i, _)| i as u16)
            .collect();
        let name = Value::String(self.program.classes[class as usize].clone());
        for t in fire {
            self.fire_trigger(elem, t, name.clone());
        }

        // Restyle this element and the descendants whose selectors could
        // reach it.
        if self.program.selector_classes[class as usize] {
            let depth = self.program.max_selector_depth;
            self.restyle_tree(elem, depth);
        }
    }

    /// Restyles an element and its descendants up to `depth - 1` levels down.
    fn restyle_tree(&mut self, elem: Id, depth: usize) {
        if depth == 0 {
            return;
        }
        self.restyle(elem);
        if depth == 1 {
            return;
        }
        let mut children = Vec::new();
        if let Some(e) = self.elems.get(elem) {
            self.child_elems(&e.children, &mut children);
        }
        for c in children {
            self.restyle_tree(c, depth - 1);
        }
    }

    /// Collects the realized child elements of a list of items.
    fn child_elems(&self, items: &[FragItem], out: &mut Vec<Id>) {
        for item in items {
            match item {
                FragItem::Elem(e) => out.push(*e),
                FragItem::Frag(f) => {
                    if let Some(f) = self.frags.get(*f) {
                        self.child_elems(&f.items, out);
                    }
                }
            }
        }
    }

    /// Returns whether a selector part matches an element.
    fn part_matches(e: &Elem, part: &SelPart) -> bool {
        if let Some(n) = part.name
            && !e.names.contains(&n)
        {
            return false;
        }
        part.with.iter().all(|c| e.classes.contains(c))
            && !part.without.iter().any(|c| e.classes.contains(c))
    }

    /// Returns whether a style applies to an element.
    fn style_matches(&self, elem: Id, style: u32) -> bool {
        let s = &self.program.styles[style as usize];
        if let Some(c) = &self.styles[style as usize].cond
            && !self.read_ref(c).is_some_and(Value::truthy)
        {
            return false;
        }
        let mut cur = Some(elem);
        for part in s.chain.iter().rev() {
            let Some(e) = cur.and_then(|c| self.elems.get(c)) else {
                return false;
            };
            if !Self::part_matches(e, part) {
                return false;
            }
            cur = e.parent;
        }
        true
    }

    /// Finds the style candidates of a new element and activates matching
    /// styles.
    pub(super) fn init_styles(&mut self, elem: Id) {
        let program = self.program.clone();
        let e = &self.elems[elem];
        let mut cands: Vec<u32> = program.wildcard_styles.clone();
        for n in &e.names {
            cands.extend_from_slice(&program.styles_by_name[*n as usize]);
        }
        cands.sort_unstable();
        cands.dedup();

        let mut list = Vec::with_capacity(cands.len());
        for s in cands {
            let active = self.style_matches(elem, s);
            list.push(Cand {
                style: s,
                active,
                registered: false,
            });
            if matches!(self.styles[s as usize].cond, Some(BSrc::Cell(_))) {
                self.styles[s as usize].cand_elems.push(elem);
            }
        }
        self.elems[elem].cands = list;

        let count = self.elems[elem].cands.len();
        for i in 0..count {
            let c = self.elems[elem].cands[i];
            if c.active {
                self.on_style_toggled(elem, i, true, false);
            }
        }
    }

    /// Re-evaluates all style candidates of an element.
    pub(super) fn restyle(&mut self, elem: Id) {
        let Some(e) = self.elems.get(elem) else {
            return;
        };
        let count = e.cands.len();
        for i in 0..count {
            let c = self.elems[elem].cands[i];
            let active = self.style_matches(elem, c.style);
            if active != c.active {
                self.elems[elem].cands[i].active = active;
                self.on_style_toggled(elem, i, active, true);
            }
        }
    }

    /// Re-evaluates a single style on an element.
    pub(super) fn restyle_one(&mut self, elem: Id, style: u32) {
        let Some(e) = self.elems.get(elem) else {
            return;
        };
        let Ok(i) = e.cands.binary_search_by_key(&style, |c| c.style) else {
            return;
        };
        let c = e.cands[i];
        let active = self.style_matches(elem, style);
        if active != c.active {
            self.elems[elem].cands[i].active = active;
            self.on_style_toggled(elem, i, active, true);
        }
    }

    /// Reacts to a style becoming active or inactive on an element.
    fn on_style_toggled(&mut self, elem: Id, cand: usize, active: bool, mark_props: bool) {
        let program = self.program.clone();
        let style = self.elems[elem].cands[cand].style;
        let s = &program.styles[style as usize];

        if active
            && self.styles[style as usize].has_dyn_props
            && !self.elems[elem].cands[cand].registered
        {
            self.elems[elem].cands[cand].registered = true;
            self.styles[style as usize].active_elems.push(elem);
        }

        // Widget inputs bound by this style.
        if let Some(w) = s.widget
            && s.input_of.iter().any(Option::is_some)
        {
            let inputs: SmallVec<[Id; 4]> = self.elems[elem]
                .levels
                .iter()
                .filter(|l| l.widget == w)
                .flat_map(|l| {
                    s.input_of
                        .iter()
                        .flatten()
                        .map(|i| l.inputs[*i as usize])
                        .collect::<SmallVec<[Id; 4]>>()
                })
                .collect();
            for (j, input) in s.input_of.iter().enumerate() {
                if input.is_some()
                    && let BSrc::Cell(c) = self.styles[style as usize].props[j]
                {
                    for i in &inputs {
                        self.add_dependent(c, *i);
                    }
                }
            }
            for i in inputs {
                self.mark_dirty(i);
            }
        }

        if mark_props || active {
            for (j, (p, _)) in s.props.iter().enumerate() {
                if s.input_of[j].is_none() {
                    self.mark_prop_dirty(elem, *p);
                }
            }
        }
    }

    /// Computes the value of a widget input from the active styles.
    pub(super) fn style_input(&self, elem: Id, widget: u32, input: u16) -> Option<Value> {
        let e = self.elems.get(elem)?;
        for c in e.cands.iter().rev() {
            if !c.active {
                continue;
            }
            let s = &self.program.styles[c.style as usize];
            if s.widget != Some(widget) {
                continue;
            }
            if let Some(j) = s.input_of.iter().position(|i| *i == Some(input)) {
                let v = self.read(&self.styles[c.style as usize].props[j]);
                if !v.is_null() {
                    return Some(v);
                }
            }
        }
        None
    }

    /// Resolves the shown value of a property. A `null` value at any level
    /// leaves the property unset there, deferring to the next level.
    ///
    /// The latest animation track that sets the property wins. Otherwise,
    /// the element's own value is used: from `on` blocks, then fields, then
    /// styles. If that value is marked `target`, the held value is shown
    /// instead, which only animations change. Without an own value, the
    /// element takes the value of the nearest ancestor whose own value is
    /// marked `inherit`.
    pub fn resolve(&self, elem: Id, prop: PropId) -> Option<&Value> {
        let e = self.elems.get(elem)?;
        if let Some((_, v)) = e.anim_values.iter().find(|(p, _)| *p == prop) {
            return Some(v);
        }
        match self.own_static(e, prop) {
            Some((v, _, false)) => Some(v),
            Some((_, _, true)) => Self::held(e, prop),
            None => self.inherited(e.parent, prop),
        }
    }

    /// Resolves the target of a property: the value it would have without
    /// animations, ignoring `target` flags.
    pub fn resolve_target(&self, elem: Id, prop: PropId) -> Option<&Value> {
        let e = self.elems.get(elem)?;
        match self.own_static(e, prop) {
            Some((v, _, _)) => Some(v),
            None => self.inherited(e.parent, prop),
        }
    }

    /// Returns the held value of a property.
    fn held(e: &Elem, prop: PropId) -> Option<&Value> {
        e.held.iter().find(|(p, _)| *p == prop).map(|(_, v)| v)
    }

    /// Returns the shown value inherited from the nearest ancestor, starting
    /// at `parent`, whose own value is marked `inherit`.
    fn inherited(&self, mut parent: Option<Id>, prop: PropId) -> Option<&Value> {
        if !self.is_inheritable(prop) {
            return None;
        }
        while let Some(p) = parent {
            let pe = self.elems.get(p)?;
            if let Some((v, true)) = self.resolve_own(pe, prop) {
                return Some(v);
            }
            parent = pe.parent;
        }
        None
    }

    /// Returns whether a property is marked `inherit` anywhere.
    pub(super) fn is_inheritable(&self, prop: PropId) -> bool {
        self.program
            .inherit_props
            .get(prop.0 as usize)
            .copied()
            .unwrap_or(false)
    }

    /// Resolves the value an element shows for a property itself, and
    /// whether that value is passed down to its descendants.
    fn resolve_own<'a>(&'a self, e: &'a Elem, prop: PropId) -> Option<(&'a Value, bool)> {
        if let Some((_, v)) = e.anim_values.iter().find(|(p, _)| *p == prop) {
            return Some((v, e.anim_inherit.contains(&prop)));
        }
        match self.own_static(e, prop)? {
            (v, inherit, false) => Some((v, inherit)),
            (_, inherit, true) => Self::held(e, prop).map(|v| (v, inherit)),
        }
    }

    /// Finds the element's own, non-animated value of a property, with its
    /// `inherit` and `target` flags.
    pub(super) fn own_static<'a>(
        &'a self,
        e: &'a Elem,
        prop: PropId,
    ) -> Option<(&'a Value, bool, bool)> {
        let set = |v: &Value| !v.is_null();
        if let Some((_, v)) = e.overrides.iter().find(|(p, v)| *p == prop && set(v)) {
            return Some((
                v,
                e.inherit_overrides.contains(&prop),
                e.target_overrides.contains(&prop),
            ));
        }
        if let Ok(i) = e.fields.binary_search_by_key(&prop, |(p, _)| *p)
            && let Some(v) = self.read_ref(&e.fields[i].1)
            && set(v)
        {
            return Some((
                v,
                e.inherit_fields.contains(&prop),
                e.target_fields.contains(&prop),
            ));
        }
        for c in e.cands.iter().rev() {
            if !c.active {
                continue;
            }
            let s = &self.program.styles[c.style as usize];
            if let Ok(j) = s.props.binary_search_by_key(&prop, |(p, _)| *p)
                && s.input_of[j].is_none()
                && let Some(v) = self.read_ref(&self.styles[c.style as usize].props[j])
                && set(v)
            {
                return Some((v, s.inherit.contains(&prop), s.target.contains(&prop)));
            }
        }
        None
    }

    /// Keeps the held value of a property in step with its sources, for
    /// properties that are marked `target` anywhere. Plain values set both
    /// the target and the held value. Values marked `target` leave the held
    /// value alone, except that a property with no held value yet starts out
    /// showing its target.
    fn sync_held(&mut self, elem: Id, prop: PropId) {
        let targetable = self.program.target_props.get(prop.0 as usize);
        if !targetable.copied().unwrap_or(false) {
            return;
        }
        let Some(e) = self.elems.get(elem) else {
            return;
        };
        let held = match self.own_static(e, prop) {
            Some((_, _, true)) if Self::held(e, prop).is_some() => return,
            Some((v, _, _)) => Some(v.clone()),
            None => None,
        };
        let e = &mut self.elems[elem];
        match (held, e.held.iter_mut().find(|(p, _)| *p == prop)) {
            (Some(v), Some(h)) => h.1 = v,
            (Some(v), None) => e.held.push((prop, v)),
            (None, _) => e.held.retain(|(p, _)| *p != prop),
        }
    }

    /// Fires the `property-changed` triggers of a property whose shown value
    /// changed, and the `target-changed` triggers of one whose target
    /// changed.
    pub(super) fn check_property_changed(&mut self, elem: Id, prop: PropId) {
        if !self.elems.contains(elem) {
            return;
        }
        let shown = self.resolve(elem, prop).cloned().unwrap_or_default();
        let target = self.resolve_target(elem, prop).cloned().unwrap_or_default();
        let mut fire: SmallVec<[(u16, Value); 1]> = SmallVec::new();
        for (p, t, is_target, last) in self.elems[elem].prop_watch.iter_mut() {
            let new = if *is_target { &target } else { &shown };
            if *p == prop && last != new {
                *last = new.clone();
                fire.push((*t, new.clone()));
            }
        }
        for (t, v) in fire {
            self.prop_fires += 1;
            if self.prop_fires > MAX_PROPERTY_TRIGGERS {
                if self.prop_fires == MAX_PROPERTY_TRIGGERS + 1 {
                    self.report(
                        "too many `property-changed` triggers in a single frame; is a trigger playing an animation of the property it watches?"
                            .into(),
                    );
                }
                return;
            }
            self.fire_trigger(elem, t, v);
        }
    }

    /// Marks a property of an element as needing to be re-applied.
    pub(crate) fn mark_prop_dirty(&mut self, elem: Id, prop: PropId) {
        self.sync_held(elem, prop);
        let Some(e) = self.elems.get_mut(elem) else {
            return;
        };
        if e.prop_watch.iter().any(|(p, _, _, _)| *p == prop) {
            self.prop_checks.push((elem, prop));
        }
        let Some(e) = self.elems.get_mut(elem) else {
            return;
        };
        let already_dirty = e.dirty.contains(&prop);
        if !already_dirty {
            e.dirty.push(prop);
        }
        if !e.in_dirty_list {
            e.in_dirty_list = true;
            self.dirty_elems.push(elem);
        }
        if prop == props::VALUE || prop == props::DISABLED {
            self.behavior_dirty.push(elem);
        }
        // Descendants may take their value from this element. If the property
        // was already dirty, they were marked then.
        if !already_dirty && self.is_inheritable(prop) {
            let mut children = Vec::new();
            if let Some(e) = self.elems.get(elem) {
                self.child_elems(&e.children, &mut children);
            }
            for c in children {
                self.mark_prop_dirty(c, prop);
            }
        }
    }

    /// Applies the `value` and `disabled` properties, which feed back into
    /// the runtime.
    pub(super) fn update_behavior(&mut self, elem: Id) {
        let Some(e) = self.elems.get(elem) else {
            return;
        };
        if e.native.has_value() {
            let v = self
                .resolve(elem, props::VALUE)
                .cloned()
                .unwrap_or_default();
            let e = &mut self.elems[elem];
            if v != e.value_prop {
                e.value_prop = v.clone();
                if !v.is_null()
                    && let Some(cell) = e.intrinsic
                {
                    self.set_source(cell, v);
                }
            }
        }
        if self.elems[elem].native.is_interactive() {
            let disabled = self
                .resolve(elem, props::DISABLED)
                .is_some_and(Value::truthy);
            if disabled {
                self.set_native_class(elem, native_class::HOVER, false);
                self.set_native_class(elem, native_class::DOWN, false);
                self.set_native_class(elem, native_class::FOCUSED, false);
            }
            self.set_native_class(elem, native_class::DISABLED, disabled);
        }
    }
}
