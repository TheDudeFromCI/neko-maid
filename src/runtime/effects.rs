//! Effects, triggers, events and animations.

use super::arena::Id;
use super::*;
use smallvec::SmallVec;

use crate::compile::expr::{CURRENT_FRAME, ExprSrc, TARGET_FRAME, eval, interpolate};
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
            Effect::State(c) => self.cells.contains(*c),
        }
    }

    /// Runs an effect.
    pub(super) fn run_effect(&mut self, effect: Effect, old: Value, new: Value) {
        match effect {
            Effect::ElemProp(e, p) => self.mark_prop_dirty(e, p),
            Effect::State(c) => self.set_source(c, new),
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
                ActionTpl::Set(p, src, flags) => {
                    let v = self.eval_in(src, t.frame, argb);
                    let Some(e) = self.elems.get_mut(elem) else {
                        return;
                    };
                    match e.overrides.iter_mut().find(|(q, _)| q == p) {
                        Some(o) => o.1 = v,
                        None => e.overrides.push((*p, v)),
                    }
                    e.inherit_overrides.retain(|q| q != p);
                    if flags.inherit {
                        e.inherit_overrides.push(*p);
                    }
                    e.target_overrides.retain(|q| q != p);
                    if flags.target {
                        e.target_overrides.push(*p);
                    }
                    self.mark_prop_dirty(elem, *p);
                }
                ActionTpl::SetState(r, src) => {
                    let v = self.eval_in(src, t.frame, argb);
                    let Some(cell) = self.lookup(t.frame, r.frame, r.slot) else {
                        continue;
                    };
                    let global =
                        self.frames[self.global_frame].slots.get(r.slot as usize) == Some(&cell);
                    if self.cells.get(cell).is_some_and(|c| c.value == v) {
                        continue;
                    }
                    self.state_sets += 1;
                    if self.state_sets > MAX_STATE_SETS {
                        self.report(format!(
                            "more than {MAX_STATE_SETS} `set`s in one frame; is an `on` block setting a state that triggers it again?"
                        ));
                        continue;
                    }
                    if global {
                        self.set_globals.insert(r.slot);
                    }
                    self.set_source(cell, v);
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

    /// Fires the `animation-stop` triggers of an element, and its
    /// `animation-end` triggers if the animation ran to its end.
    fn fire_anim_stop(&mut self, elem: Id, anim: u32, ended: bool) {
        let Some(e) = self.elems.get(elem) else {
            return;
        };
        // `animation-end` triggers run before `animation-stop` triggers.
        let matching = |stop: bool| {
            e.triggers
                .iter()
                .enumerate()
                .filter(move |(_, t)| match t.tpl.kind {
                    TriggerKind::AnimationEnd(a) => !stop && a.is_none_or(|a| a == anim),
                    TriggerKind::AnimationStop(a) => stop && a.is_none_or(|a| a == anim),
                    _ => false,
                })
                .map(|(i, _)| i as u16)
        };
        let mut fire: SmallVec<[u16; 2]> = SmallVec::new();
        if ended {
            fire.extend(matching(false));
        }
        fire.extend(matching(true));
        let name = Value::String(self.program.animations[anim as usize].name.clone());
        for t in fire {
            self.fire_trigger(elem, t, name.clone());
        }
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
        // The next play statement, and whether it joins the previous one.
        let mut cur = Some((play, false));
        let mut then: Option<&ThenTpl> = None;
        loop {
            if let Some((p, joined)) = cur.take() {
                let step = self.play_step(p, frame, arg);
                queue.push_back(match joined {
                    false => ChainStep::Play(step),
                    true => ChainStep::And(step),
                });
                match &p.and {
                    Some(a) => cur = Some((a, true)),
                    None => then = p.then.as_deref(),
                }
                continue;
            }
            match then.take() {
                None => break,
                Some(ThenTpl::Play(p)) => cur = Some((p, false)),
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
        }
        if let Some((step, rest)) = self.next_play(elem, queue) {
            self.start_group(elem, step, rest);
        }
    }

    /// Starts an animation and the ones joined to it with `and`, each on its
    /// own track. The rest of the chain continues when the last one ends.
    fn start_group(&mut self, elem: Id, first: PlayStep, mut rest: VecDeque<ChainStep>) {
        let mut group: SmallVec<[PlayStep; 2]> = SmallVec::new();
        group.push(first);
        while let Some(ChainStep::And(_)) = rest.front() {
            if let Some(ChainStep::And(s)) = rest.pop_front() {
                group.push(s);
            }
        }
        let last = group.len() - 1;
        for (i, step) in group.into_iter().enumerate() {
            let queue = match i == last {
                true => std::mem::take(&mut rest),
                false => VecDeque::new(),
            };
            self.begin_track(elem, step, queue);
        }
    }

    /// Evaluates the options of one `play` of a chain.
    fn play_step(&mut self, p: &PlayTpl, frame: Id, arg: Option<(u32, &Value)>) -> PlayStep {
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
        PlayStep {
            anim: p.anim,
            limit,
            speed,
            loops,
            cont: p.cont,
        }
    }

    /// Runs the steps of a `play ... then ...` chain up to the next
    /// animation, emitting events on the way. Returns that animation and the
    /// steps after it.
    fn next_play(
        &mut self,
        elem: Id,
        mut queue: VecDeque<ChainStep>,
    ) -> Option<(PlayStep, VecDeque<ChainStep>)> {
        while let Some(step) = queue.pop_front() {
            match step {
                ChainStep::Play(p) | ChainStep::And(p) => return Some((p, queue)),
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
        None
    }

    /// Finds a track of an element by id.
    fn track_index(&self, elem: Id, id: u32) -> Option<usize> {
        self.elems.get(elem)?.tracks.iter().position(|t| t.id == id)
    }

    /// Starts an animation on a new track. `play none` stops every track.
    fn begin_track(&mut self, elem: Id, step: PlayStep, queue: VecDeque<ChainStep>) {
        let PlayStep {
            anim,
            limit,
            speed,
            loops,
            cont,
        } = step;
        let Some(e) = self.elems.get(elem) else {
            return;
        };
        // `continue` leaves a running animation alone. A `then` chain given
        // with it replaces the running animation's chain.
        if cont
            && anim.is_some()
            && let Some(i) = e.tracks.iter().position(|t| t.anim == anim && !t.finished)
        {
            if !queue.is_empty() {
                self.elems[elem].tracks[i].queue = queue;
            }
            return;
        }
        // Tracks stopped before reaching their end. Finished tracks already
        // fired their triggers.
        let stopped = |t: &AnimState, replaced: Option<u32>| {
            !t.finished && t.anim.is_some() && (replaced.is_none() || t.anim == replaced)
        };
        if anim.is_none() {
            let gone: SmallVec<[u32; 2]> = e
                .tracks
                .iter()
                .filter(|t| stopped(t, None))
                .filter_map(|t| t.anim)
                .collect();
            self.elems[elem].tracks.clear();
            if limit.is_none() {
                self.update_anim_values(elem);
                for a in gone {
                    self.fire_anim_stop(elem, a, false);
                }
                if let Some((next, rest)) = self.next_play(elem, queue) {
                    self.start_group(elem, next, rest);
                }
                return;
            }
            for a in gone {
                self.fire_anim_stop(elem, a, false);
            }
            if !self.elems.contains(elem) {
                return;
            }
        }

        let program = self.program.clone();
        let global = self.global_frame;
        let id = self.next_track;
        self.next_track = self.next_track.wrapping_add(1);
        let mut state = AnimState {
            id,
            anim,
            elapsed: 0.0,
            real: 0.0,
            speed,
            cycles: loops,
            time: 1.0,
            looping: false,
            ease: Ease::Linear,
            keyframes: Vec::new(),
            values: Vec::new(),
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
            // `current` is read before an earlier run of the same animation
            // is replaced, so a restarted animation continues from what is
            // shown.
            for (pos, props) in &tpl.keyframes {
                let mut vals = Vec::with_capacity(props.len());
                for (p, src) in props {
                    vals.push((*p, self.keyframe_value(elem, src)));
                }
                state.keyframes.push((*pos, vals));
            }
            state.inherit = tpl.inherit.clone();
        }
        // Playing an animation again restarts it on the newest track.
        let restarted = match anim {
            Some(a) => {
                let tracks = &mut self.elems[elem].tracks;
                let was_running = tracks.iter().any(|t| stopped(t, Some(a)));
                tracks.retain(|t| t.anim != Some(a));
                was_running
            }
            None => false,
        };
        self.elems[elem].tracks.push(state);
        self.animating.push(elem);
        self.sample_track(elem, id);
        self.update_anim_values(elem);
        self.keyframe_emits(elem, id);
        if restarted && let Some(a) = anim {
            self.fire_anim_stop(elem, a, false);
        }
    }

    /// Evaluates a keyframe value when its track starts. Values that read
    /// `target` are kept live, with their other references captured now.
    fn keyframe_value(&mut self, elem: Id, src: &ExprSrc) -> KfVal {
        let e = match src {
            ExprSrc::Const(v) => return KfVal::Fixed(v.clone()),
            ExprSrc::Dyn(e) => e.clone(),
        };
        let mut live = false;
        let mut vals: SmallVec<[Value; 4]> = SmallVec::new();
        for r in &e.refs {
            vals.push(match r.frame {
                TARGET_FRAME => {
                    live = true;
                    Value::Null
                }
                CURRENT_FRAME => self
                    .resolve(elem, PropId(r.slot))
                    .cloned()
                    .unwrap_or_default(),
                _ => self
                    .lookup(self.global_frame, r.frame, r.slot)
                    .and_then(|c| self.cells.get(c))
                    .map(|c| c.value.clone())
                    .unwrap_or_default(),
            });
        }
        let kf = KfVal::Live(e, vals);
        if live {
            return kf;
        }
        match self.keyframe_get(elem, &kf) {
            Ok(v) => KfVal::Fixed(v),
            Err(err) => {
                self.report(err);
                KfVal::Fixed(Value::Null)
            }
        }
    }

    /// Computes a keyframe value, reading `target` now.
    fn keyframe_get(&self, elem: Id, v: &KfVal) -> Result<Value, String> {
        match v {
            KfVal::Fixed(v) => Ok(v.clone()),
            KfVal::Live(e, vals) => eval(&e.root, &|i| {
                let r = e.refs[i as usize];
                if r.frame == TARGET_FRAME {
                    self.resolve_target(elem, PropId(r.slot))
                        .cloned()
                        .unwrap_or_default()
                } else {
                    vals[i as usize].clone()
                }
            }),
        }
    }

    /// Advances all running animation tracks.
    pub(super) fn tick_animations(&mut self, dt: f32) {
        let mut list = std::mem::take(&mut self.animating);
        list.sort_unstable();
        list.dedup();
        let mut keep = Vec::with_capacity(list.len());
        for e in list {
            let Some(el) = self.elems.get_mut(e) else {
                continue;
            };
            let mut ids: SmallVec<[u32; 2]> = SmallVec::new();
            for t in el.tracks.iter_mut() {
                if !t.finished || t.limit.is_some() {
                    t.elapsed += dt * t.speed;
                    t.real += dt;
                    ids.push(t.id);
                }
            }
            for id in ids {
                self.tick_track(e, id);
            }
            self.update_anim_values(e);
            if self
                .elems
                .get(e)
                .is_some_and(|el| el.tracks.iter().any(|t| !t.finished || t.limit.is_some()))
            {
                keep.push(e);
            }
        }
        keep.append(&mut self.animating);
        keep.sort_unstable();
        keep.dedup();
        self.animating = keep;
    }

    /// Advances one track: emits, `for` limits, sampling and its end.
    fn tick_track(&mut self, elem: Id, id: u32) {
        self.keyframe_emits(elem, id);
        let Some(i) = self.track_index(elem, id) else {
            return;
        };
        let t = &self.elems[elem].tracks[i];
        if let Some(limit) = t.limit
            && t.real >= limit
        {
            let (anim, queue) = (t.anim, t.queue.clone());
            self.elems[elem].tracks.remove(i);
            if let Some((next, rest)) = self.next_play(elem, queue) {
                self.start_group(elem, next, rest);
            }
            if let Some(anim) = anim {
                self.fire_anim_stop(elem, anim, true);
            }
            return;
        }

        self.sample_track(elem, id);
        let Some(i) = self.track_index(elem, id) else {
            return;
        };
        let t = &mut self.elems[elem].tracks[i];
        // Animations end after `loop n` cycles, or after one cycle if they
        // do not loop. With `for`, they hold their last frame until it ends.
        let end = match t.cycles {
            Some(n) => Some(n * t.time),
            None if !t.looping => Some(t.time),
            None => None,
        };
        if end.is_some_and(|end| t.elapsed >= end)
            && let Some(anim) = t.anim
            && t.limit.is_none()
        {
            // Finished: hold the last frame, or continue with `then`.
            t.finished = true;
            let queue = std::mem::take(&mut t.queue);
            if let Some((next, rest)) = self.next_play(elem, queue) {
                if let Some(i) = self.track_index(elem, id) {
                    self.elems[elem].tracks.remove(i);
                }
                self.start_group(elem, next, rest);
            }
            self.fire_anim_stop(elem, anim, true);
        }
    }

    /// Writes the current frame of a track into its values.
    fn sample_track(&mut self, elem: Id, id: u32) {
        let Some(i) = self.track_index(elem, id) else {
            return;
        };
        let a = &self.elems[elem].tracks[i];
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

        let mut props: SmallVec<[PropId; 8]> = SmallVec::new();
        for (_, kf) in &a.keyframes {
            for (p, _) in kf {
                if !props.contains(p) {
                    props.push(*p);
                }
            }
        }
        let mut out = Vec::with_capacity(props.len());
        let mut errors = Vec::new();
        let mut get = |v: &KfVal| match self.keyframe_get(elem, v) {
            Ok(v) => v,
            Err(err) => {
                errors.push(err);
                Value::Null
            }
        };
        for p in props {
            fn find(k: &(f32, Vec<(PropId, KfVal)>), p: PropId) -> Option<(f32, &KfVal)> {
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
                    interpolate(&get(a0), &get(a1), lt)
                }
                (Some((_, v)), None) | (None, Some((_, v))) => get(v),
                (None, None) => continue,
            };
            out.push((p, v));
        }
        self.elems[elem].tracks[i].values = out;
        for err in errors {
            self.report(err);
        }
    }

    /// Merges the values of all tracks, the latest track winning, and marks
    /// the properties that changed. Properties showing a held value keep the
    /// animated value once the animation lets go of them.
    fn update_anim_values(&mut self, elem: Id) {
        let Some(e) = self.elems.get(elem) else {
            return;
        };
        let mut merged: Vec<(PropId, Value)> = Vec::new();
        let mut inherit: SmallVec<[PropId; 2]> = SmallVec::new();
        for t in &e.tracks {
            for (p, v) in &t.values {
                if v.is_null() {
                    continue;
                }
                match merged.iter_mut().find(|(q, _)| q == p) {
                    Some(m) => m.1 = v.clone(),
                    None => merged.push((*p, v.clone())),
                }
                inherit.retain(|q| q != p);
                if t.inherit.contains(p) {
                    inherit.push(*p);
                }
            }
        }

        // Finished tracks that are fully covered by newer tracks are gone
        // for good.
        let covered: SmallVec<[u32; 2]> = e
            .tracks
            .iter()
            .enumerate()
            .filter(|(i, t)| {
                t.finished
                    && t.queue.is_empty()
                    && t.values.iter().all(|(p, _)| {
                        e.tracks[i + 1..]
                            .iter()
                            .any(|u| u.values.iter().any(|(q, _)| q == p))
                    })
            })
            .map(|(_, t)| t.id)
            .collect();

        let mut changed: SmallVec<[PropId; 8]> = SmallVec::new();
        for (p, v) in &e.anim_values {
            let now = merged.iter().find(|(q, _)| q == p).map(|(_, v)| v);
            if now != Some(v) || inherit.contains(p) != e.anim_inherit.contains(p) {
                changed.push(*p);
            }
        }
        for (p, _) in &merged {
            if !e.anim_values.iter().any(|(q, _)| q == p) {
                changed.push(*p);
            }
        }
        let hold: SmallVec<[(PropId, Value); 4]> = merged
            .iter()
            .filter(|(p, _)| matches!(self.own_static(e, *p), Some((_, _, true))))
            .cloned()
            .collect();

        let e = &mut self.elems[elem];
        e.tracks.retain(|t| !covered.contains(&t.id));
        e.anim_values = merged;
        e.anim_inherit = inherit;
        for (p, v) in hold {
            match e.held.iter_mut().find(|(q, _)| *q == p) {
                Some(h) => h.1 = v,
                None => e.held.push((p, v)),
            }
        }
        for p in changed {
            self.mark_prop_dirty(elem, p);
        }
    }

    /// Runs the keyframe emits that a track passed since the last call.
    fn keyframe_emits(&mut self, elem: Id, id: u32) {
        let program = self.program.clone();
        let Some(i) = self.track_index(elem, id) else {
            return;
        };
        let e = &mut self.elems[elem];
        let entity = e.entity;
        let a = &mut e.tracks[i];
        let Some(anim) = a.anim else {
            return;
        };
        let emits = &program.animations[anim as usize].emits;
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
