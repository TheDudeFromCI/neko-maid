//! Effects, triggers, events and animations.

use super::arena::Id;
use super::*;
use crate::compile::expr::interpolate;
use crate::compile::{ActionTpl, ThenTpl, TriggerKind};

impl Runtime {
    /// Returns whether the target of an effect still exists.
    pub(super) fn effect_alive(&self, e: &Effect) -> bool {
        match e {
            Effect::ElemProp(el, _) | Effect::ClassCond(el, _) | Effect::Trigger(el, _) => {
                self.elems.contains(*el)
            }
            Effect::If(f) | Effect::For(f) => self.frags.contains(*f),
            Effect::StyleProp(..) | Effect::StyleCond(_) => true,
        }
    }

    /// Runs an effect.
    pub(super) fn run_effect(&mut self, effect: Effect, old: Value, new: Value) {
        match effect {
            Effect::ElemProp(e, p) => self.mark_prop_dirty(e, p),
            Effect::StyleProp(s, p) => {
                let mut list = std::mem::take(&mut self.styles[s as usize].active_elems);
                list.retain(|e| {
                    let Some(el) = self.elems.get_mut(*e) else {
                        return false;
                    };
                    let Ok(i) = el.cands.binary_search_by_key(&s, |c| c.style) else {
                        return false;
                    };
                    if !el.cands[i].active {
                        el.cands[i].registered = false;
                        return false;
                    }
                    true
                });
                for e in &list {
                    self.mark_prop_dirty(*e, p);
                }
                let cur = &mut self.styles[s as usize].active_elems;
                list.append(cur);
                *cur = list;
            }
            Effect::StyleCond(s) => {
                let mut list = std::mem::take(&mut self.styles[s as usize].cand_elems);
                list.retain(|e| self.elems.contains(*e));
                for e in &list {
                    self.restyle_one(*e, s);
                }
                let cur = &mut self.styles[s as usize].cand_elems;
                list.append(cur);
                *cur = list;
            }
            Effect::ClassCond(e, c) => self.refresh_class(e, c),
            Effect::If(f) => self.update_if(f),
            Effect::For(f) => self.update_for(f),
            Effect::Trigger(e, t) => {
                let Some(el) = self.elems.get(e) else {
                    return;
                };
                let Some(trigger) = el.triggers.get(t as usize) else {
                    return;
                };
                match trigger.tpl.kind {
                    TriggerKind::Changed(_) => self.fire_trigger(e, t, new),
                    TriggerKind::Push(_) => {
                        let old_len = old.as_list().map(|l| l.len()).unwrap_or(0);
                        if let Some(l) = new.as_list()
                            && l.len() > old_len
                        {
                            let item = l.last().cloned().unwrap_or_default();
                            self.fire_trigger(e, t, item);
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    /// Fires a trigger of an element.
    pub(super) fn fire_trigger(&mut self, elem: Id, trigger: u16, arg: Value) {
        let Some(t) = self
            .elems
            .get(elem)
            .and_then(|e| e.triggers.get(trigger as usize))
            .cloned()
        else {
            return;
        };
        let argb = t.tpl.arg_frame.map(|f| (f, &arg));
        if let Some(c) = &t.tpl.condition
            && !self.eval_in(c, t.frame, argb).truthy()
        {
            return;
        }
        let entity = self.elems[elem].entity;
        for a in &t.tpl.actions {
            match a {
                ActionTpl::Set(p, src, inherit) => {
                    let v = self.eval_in(src, t.frame, argb);
                    let Some(e) = self.elems.get_mut(elem) else {
                        return;
                    };
                    match e.overrides.iter_mut().find(|(q, _)| q == p) {
                        Some(o) => o.1 = v,
                        None => e.overrides.push((*p, v)),
                    }
                    e.inherit_overrides.retain(|q| q != p);
                    if *inherit {
                        e.inherit_overrides.push(*p);
                    }
                    self.mark_prop_dirty(elem, *p);
                }
                ActionTpl::Play(play) => self.start_play(elem, play, t.frame, argb),
                ActionTpl::Emit(src, cond) => {
                    self.emit_from(entity, src, cond.as_ref(), t.frame, argb);
                }
            }
        }
    }

    /// Evaluates and emits an event from an element, if its condition holds.
    fn emit_from(
        &mut self,
        entity: Option<Entity>,
        value: &ExprSrc,
        cond: Option<&ExprSrc>,
        frame: Id,
        arg: Option<(u32, &Value)>,
    ) {
        if let Some(c) = cond
            && !self.eval_in(c, frame, arg).truthy()
        {
            return;
        }
        let value = self.eval_in(value, frame, arg);
        self.outgoing.push(OutgoingEvent {
            entity,
            value: value.clone(),
        });
        self.pending_events.push_back(value);
    }

    /// Fires the `animation-end` triggers of an element.
    fn fire_anim_end(&mut self, elem: Id, anim: u32) {
        let Some(e) = self.elems.get(elem) else {
            return;
        };
        let fire: SmallVec<[u16; 2]> = e
            .triggers
            .iter()
            .enumerate()
            .filter(|(_, t)| match t.tpl.kind {
                TriggerKind::AnimationEnd(a) => a.is_none_or(|a| a == anim),
                _ => false,
            })
            .map(|(i, _)| i as u16)
            .collect();
        let name = Value::String(self.program.animations[anim as usize].name.clone());
        for t in fire {
            self.fire_trigger(elem, t, name.clone());
        }
    }

    /// Runs the next steps of a `play ... then ...` chain: emits run at once
    /// and the next animation starts. Returns whether an animation started.
    fn continue_chain(&mut self, elem: Id, mut queue: VecDeque<ChainStep>) -> bool {
        while let Some(step) = queue.pop_front() {
            match step {
                ChainStep::Play(p) => {
                    self.begin_anim(elem, p, queue);
                    return true;
                }
                ChainStep::Emit {
                    value,
                    cond,
                    frame,
                    arg,
                } => {
                    let entity = self.elems.get(elem).and_then(|e| e.entity);
                    let arg = arg.as_ref().map(|(f, v)| (*f, v));
                    self.emit_from(entity, &value, cond.as_ref(), frame, arg);
                }
            }
        }
        false
    }

    /// Dispatches an event to all `on event` handlers.
    pub(super) fn dispatch_event(&mut self, value: Value) {
        let mut handlers = std::mem::take(&mut self.event_handlers);
        handlers.retain(|(e, _)| self.elems.contains(*e));
        for (e, t) in &handlers {
            self.fire_trigger(*e, *t, value.clone());
        }
        handlers.append(&mut self.event_handlers);
        self.event_handlers = handlers;
    }

    /// Starts a `play` statement on an element.
    pub(crate) fn start_play(
        &mut self,
        elem: Id,
        play: &PlayTpl,
        frame: Id,
        arg: Option<(u32, &Value)>,
    ) {
        let mut queue = VecDeque::new();
        let mut cur = Some(play);
        let mut then: Option<&ThenTpl> = None;
        loop {
            let Some(p) = cur.take() else {
                match then.take() {
                    None => break,
                    Some(ThenTpl::Play(p)) => cur = Some(p),
                    Some(ThenTpl::Emit(value, cond, next)) => {
                        queue.push_back(ChainStep::Emit {
                            value: value.clone(),
                            cond: cond.clone(),
                            frame,
                            arg: arg.map(|(f, v)| (f, v.clone())),
                        });
                        then = next.as_deref();
                    }
                }
                continue;
            };
            let limit = p
                .duration
                .as_ref()
                .and_then(|d| self.eval_in(d, frame, arg).as_f32());
            let speed = match &p.speed {
                Some(s) => {
                    let v = self.eval_in(s, frame, arg);
                    match v.as_f32() {
                        Some(n) if n >= 0.0 => n,
                        _ => {
                            self.report(format!("`at` expects a speed of 0 or more, found {v}"));
                            1.0
                        }
                    }
                }
                None => 1.0,
            };
            let loops = match &p.loops {
                Some(l) => {
                    let v = self.eval_in(l, frame, arg);
                    match v.as_f32() {
                        Some(n) if n >= 0.0 => Some(n),
                        _ => {
                            self.report(format!(
                                "`loop` expects a number of loops of 0 or more, found {v}"
                            ));
                            None
                        }
                    }
                }
                None => None,
            };
            queue.push_back(ChainStep::Play(PlayStep {
                anim: p.anim,
                limit,
                speed,
                loops,
            }));
            then = p.then.as_deref();
        }
        self.continue_chain(elem, queue);
    }

    /// Starts an animation, replacing any running one.
    fn begin_anim(&mut self, elem: Id, step: PlayStep, queue: VecDeque<ChainStep>) {
        let PlayStep {
            anim,
            limit,
            speed,
            loops,
        } = step;
        let Some(e) = self.elems.get_mut(elem) else {
            return;
        };

        // Clear the previous animation's values.
        let old = std::mem::take(&mut e.anim_values);
        for (p, _) in old {
            self.mark_prop_dirty(elem, p);
        }

        if anim.is_none() && limit.is_none() {
            self.elems[elem].anim = None;
            self.continue_chain(elem, queue);
            return;
        }

        let program = self.program.clone();
        let global = self.global_frame;
        let mut state = AnimState {
            anim,
            elapsed: 0.0,
            real: 0.0,
            speed,
            cycles: loops,
            time: 1.0,
            looping: false,
            ease: Ease::Linear,
            keyframes: Vec::new(),
            limit,
            queue,
            finished: false,
            inherit: Vec::new(),
            emit_pos: -1.0,
        };
        if let Some(a) = anim {
            let tpl = &program.animations[a as usize];
            state.time = self
                .eval_in(&tpl.time, global, None)
                .as_f32()
                .unwrap_or(1.0)
                .max(0.0001);
            state.looping = self.eval_in(&tpl.looping, global, None).truthy();
            state.ease = match self.eval_in(&tpl.ease, global, None).as_str() {
                Some("ease-in") | Some("in") => Ease::In,
                Some("ease-out") | Some("out") => Ease::Out,
                Some("ease-in-out") | Some("in-out") | Some("ease") => Ease::InOut,
                _ => Ease::Linear,
            };
            for (pos, props) in &tpl.keyframes {
                let mut vals = Vec::with_capacity(props.len());
                for (p, src) in props {
                    vals.push((*p, self.eval_in(src, global, None)));
                }
                state.keyframes.push((*pos, vals));
            }
            state.inherit = tpl.inherit.clone();
        }
        self.elems[elem].anim = Some(state);
        self.animating.push(elem);
        self.sample_anim(elem);
        self.keyframe_emits(elem);
    }

    /// Runs the keyframe emits that the animation passed since the last call.
    fn keyframe_emits(&mut self, elem: Id) {
        let program = self.program.clone();
        let Some(e) = self.elems.get_mut(elem) else {
            return;
        };
        let entity = e.entity;
        let Some(a) = &mut e.anim else {
            return;
        };
        let Some(id) = a.anim else {
            return;
        };
        let emits = &program.animations[id as usize].emits;
        if emits.is_empty() {
            return;
        }
        // Positions are counted in eased cycles, so that emits line up with
        // the keyframes they are written in.
        let end = match a.cycles {
            Some(n) => n,
            None if !a.looping => 1.0,
            None => f32::INFINITY,
        };
        let u = (a.elapsed / a.time).min(end);
        let cur = u.floor() + ease(a.ease, u.fract());
        let prev = a.emit_pos;
        if cur <= prev {
            return;
        }
        a.emit_pos = cur;

        let mut due: Vec<(f32, usize)> = Vec::new();
        let first = (prev.floor() as i64).max(0);
        for k in first..=(cur.floor() as i64) {
            let k = k as f32;
            if k >= end {
                break;
            }
            for (i, (pos, _, _)) in emits.iter().enumerate() {
                let at = k + pos;
                if at > prev && at <= cur && at <= end {
                    due.push((at, i));
                }
            }
        }
        due.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        let global = self.global_frame;
        for (_, i) in due {
            let (_, value, cond) = &emits[i];
            self.emit_from(entity, value, cond.as_ref(), global, None);
        }
    }

    /// Advances all running animations.
    pub(super) fn tick_animations(&mut self, dt: f32) {
        let mut list = std::mem::take(&mut self.animating);
        list.retain(|e| {
            let Some(el) = self.elems.get_mut(*e) else {
                return false;
            };
            match &mut el.anim {
                Some(a) if !a.finished || a.limit.is_some() => {
                    a.elapsed += dt * a.speed;
                    a.real += dt;
                    true
                }
                _ => false,
            }
        });
        let mut keep = Vec::with_capacity(list.len());
        for e in list {
            self.keyframe_emits(e);
            let Some(a) = self.elems.get(e).and_then(|el| el.anim.as_ref()) else {
                continue;
            };
            if let Some(limit) = a.limit
                && a.real >= limit
            {
                let (anim, queue) = (a.anim, a.queue.clone());
                // `begin_anim` re-registers the element if needed.
                if !self.continue_chain(e, queue)
                    && let Some(el) = self.elems.get_mut(e)
                {
                    el.anim = None;
                    let old = std::mem::take(&mut el.anim_values);
                    for (p, _) in old {
                        self.mark_prop_dirty(e, p);
                    }
                }
                if let Some(anim) = anim {
                    self.fire_anim_end(e, anim);
                }
                continue;
            }
            self.sample_anim(e);
            let a = self.elems[e].anim.as_mut().unwrap();
            // Animations end after `loop n` cycles, or after one cycle if they
            // do not loop. With `for`, they hold their last frame until it ends.
            let end = match a.cycles {
                Some(n) => Some(n * a.time),
                None if !a.looping => Some(a.time),
                None => None,
            };
            if end.is_some_and(|end| a.elapsed >= end)
                && let Some(anim) = a.anim
                && a.limit.is_none()
            {
                // Finished: hold the last frame, or continue with `then`.
                a.finished = true;
                let queue = std::mem::take(&mut a.queue);
                self.continue_chain(e, queue);
                self.fire_anim_end(e, anim);
                continue;
            }
            keep.push(e);
        }
        keep.append(&mut self.animating);
        keep.sort_unstable();
        keep.dedup();
        self.animating = keep;
    }

    /// Writes the current animation frame into the element's animated
    /// values.
    fn sample_anim(&mut self, elem: Id) {
        let Some(e) = self.elems.get(elem) else {
            return;
        };
        let Some(a) = &e.anim else {
            return;
        };
        if a.anim.is_none() || a.keyframes.is_empty() {
            return;
        }
        let mut t = a.elapsed / a.time;
        t = match a.cycles {
            // The last frame of the final cycle.
            Some(n) if t >= n => {
                if n > 0.0 && n.fract() == 0.0 {
                    1.0
                } else {
                    n.fract()
                }
            }
            Some(_) => t.fract(),
            None if a.looping => t.fract(),
            None => t.min(1.0),
        };
        t = ease(a.ease, t);

        let mut props: Vec<PropId> = Vec::new();
        for (_, kf) in &a.keyframes {
            for (p, _) in kf {
                if !props.contains(p) {
                    props.push(*p);
                }
            }
        }
        let mut out = Vec::with_capacity(props.len());
        for p in props {
            fn find(k: &(f32, Vec<(PropId, Value)>), p: PropId) -> Option<(f32, &Value)> {
                k.1.iter().find(|(q, _)| *q == p).map(|(_, v)| (k.0, v))
            }
            let prev = a
                .keyframes
                .iter()
                .rev()
                .filter(|k| k.0 <= t)
                .find_map(|k| find(k, p));
            let next = a
                .keyframes
                .iter()
                .filter(|k| k.0 >= t)
                .find_map(|k| find(k, p));
            let v = match (prev, next) {
                (Some((p0, a0)), Some((p1, a1))) => {
                    let lt = if p1 > p0 { (t - p0) / (p1 - p0) } else { 1.0 };
                    interpolate(a0, a1, lt)
                }
                (Some((_, v)), None) | (None, Some((_, v))) => v.clone(),
                (None, None) => continue,
            };
            out.push((p, v));
        }

        let e = &mut self.elems[elem];
        let mut changed = Vec::new();
        for (p, v) in &out {
            match e.anim_values.iter().find(|(q, _)| q == p) {
                Some((_, old)) if old == v => {}
                _ => changed.push(*p),
            }
        }
        e.anim_values = out;
        for p in changed {
            self.mark_prop_dirty(elem, p);
        }
    }
}

/// Applies an easing function to a position within a cycle.
fn ease(ease: Ease, t: f32) -> f32 {
    match ease {
        Ease::Linear => t,
        Ease::In => t * t,
        Ease::Out => 1.0 - (1.0 - t) * (1.0 - t),
        Ease::InOut => t * t * (3.0 - 2.0 * t),
    }
}
