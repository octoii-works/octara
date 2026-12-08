use super::{AppRuntime, HandlerEvent, Routed, SurfaceRuntime};
mod interaction;
mod wheel_handoff;

use crate::model::interaction::input::{GesturePhase, InputTimestamps, OverscrollEvent, WheelPhase, WheelStage};
use crate::model::scene::geometry::{Point, Vec2};
use crate::model::scene::identity::SurfaceId;
use crate::model::scene::motion::Animation;
use crate::model::scene::scroll::{ActiveScrollTrack, ScrollActivity, ScrollAnchorPolicy, ScrollChaining, ScrollState, ScrollTrack};
use crate::runtime::ReactiveWorld;
use crate::runtime::engine::ScrollRange;
use crate::runtime::scroll::{
    ActiveScrollSession, ScheduledScroll, ScrollWindow, SessionMode, ThumbDrag, add, exited, filter_axes, spring, sub,
};
use crate::runtime::surface::FeedbackSignal;
use crate::tree::arbiter::{InteractionPayload, ScrollbarPhase, ScrollbarScroll, TouchScrollIntent, TouchScrollPhase, TouchScrollStage};
use crate::tree::tables::{HandlerKind, ScrollSlot};
use crate::tree::{NodeFlags, NodeId, NodeRef, RuntimeOp, ScrollUpdate};
use std::collections::VecDeque;
use std::time::Duration;

use interaction::duration_at;

const KEYBOARD_DISMISS_DISTANCE: f32 = 24.0;
const REST: f32 = 0.25;

#[derive(Clone, Copy)]
pub(super) struct ScrollTime {
    pub now: Duration,
    pub reduced: bool,
}

impl AppRuntime {
    pub(super) fn scroll_time(&self) -> ScrollTime {
        ScrollTime { now: self.now(), reduced: self.prefers_reduced_motion() }
    }

    pub(super) fn advance_scrolls(&mut self) {
        let time = self.scroll_time();
        for window in self.windows.values_mut() {
            window.reconcile_scrolls(&mut self.world, time, false);
            window.update_thumb(time.now);
        }
    }

    pub(super) fn scroll_wheel(&mut self, id: SurfaceId, pos: Point, delta: Vec2, phase: WheelPhase, timestamps: InputTimestamps) -> bool {
        let time = ScrollTime { now: timestamps.last, ..self.scroll_time() };
        let window = self.windows.get_mut(&id).expect("scroll window");
        if window.engine.owns_scroll_physics() {
            return false;
        }
        if phase == WheelPhase::Discrete {
            let Some(hit) = window.hit_test(pos).and_then(|target| target.hit.node()) else { return false };
            let mut remaining = delta;
            let mut handled = false;
            for node in window.scroll_chain(hit) {
                let used = window.discrete_scroll(&mut self.world, node, remaining, time, false);
                handled |= used != Vec2::default();
                remaining = TouchScrollIntent::remaining(remaining, used);
                if remaining == Vec2::default() || window.tree.scroll(node).unwrap().policy.chaining == ScrollChaining::Stop {
                    break;
                }
            }
            return handled;
        }

        let (stage, momentum) = match phase {
            WheelPhase::Direct(stage) => (stage, false),
            WheelPhase::Momentum(stage) => (stage, true),
            WheelPhase::Discrete => unreachable!(),
        };
        let existing = window
            .scroll_engine
            .session
            .as_ref()
            .filter(|session| !matches!(session.mode, SessionMode::Touch(_)) && window.tree.is_interactive(session.target));
        let restart = !momentum
            && (stage == WheelStage::Start
                || stage == WheelStage::Move && existing.is_none_or(|session| session.mode != SessionMode::Direct));
        if restart {
            window.release_session(&mut self.world, time);
            let Some(node) = window.hit_test(pos).and_then(|target| target.hit.node()).and_then(|node| window.scroll_target(node, delta))
            else {
                return false;
            };
            window.begin_drag(node, SessionMode::Direct, timestamps.first);
        }

        let Some(session) = window.scroll_engine.session.as_ref().filter(|session| !matches!(session.mode, SessionMode::Touch(_))) else {
            return false;
        };
        let node = session.target;
        let mode = session.mode;
        if momentum && mode == SessionMode::MomentumImpact {
            if matches!(stage, WheelStage::End | WheelStage::Cancel) {
                window.scroll_engine.session = None;
            }
            return true;
        }

        if momentum && !matches!(stage, WheelStage::End | WheelStage::Cancel) {
            if mode != SessionMode::Momentum
                && let Some(state) = window.scroll_state(node)
            {
                window.write_scroll(node, ScrollState { activity: ScrollActivity::Momentum, ..state }, None);
            }
            window.scroll_engine.session.as_mut().unwrap().mode = SessionMode::Momentum;
        }

        let before = window.scroll_state(node).unwrap_or_default();
        let (mut handled, mut impact) = (false, false);
        if stage != WheelStage::Cancel {
            let delta = window.lock_delta(node, delta);
            let used = window.drag_viewport(node, delta);
            let stretch = sub(delta, used);
            handled = window.drag_overscroll(node, stretch, time) || used != Vec2::default();
            let after = window.scroll_state(node).unwrap_or_default();
            window.record_drag(node, delta, time.now);
            if momentum && (after.overscroll != Vec2::default() || stretch != Vec2::default()) {
                window.finish_drag(&mut self.world, node, time, false, false);
                window.scroll_engine.session.as_mut().unwrap().mode = SessionMode::MomentumImpact;
                impact = true;
            }
        }
        if matches!(stage, WheelStage::End | WheelStage::Cancel) {
            if !impact {
                window.finish_drag(&mut self.world, node, time, false, stage == WheelStage::Cancel);
            }
            if momentum || stage == WheelStage::Cancel {
                window.scroll_engine.session = None;
            } else {
                window.await_wheel_momentum(node, time.now);
            }
        }

        let after = window.scroll_state(node).unwrap_or_default();
        self.notify_drag_overscroll(id, node, before, after);
        handled || impact || matches!(stage, WheelStage::Start | WheelStage::End | WheelStage::Cancel)
    }

    pub(super) fn route_touch_scroll(&mut self, id: SurfaceId, scroll: TouchScrollIntent, routed: &mut VecDeque<Routed>) -> bool {
        let time = ScrollTime { now: scroll.at, ..self.scroll_time() };
        let Some(source) = scroll.target.node() else { return false };
        let Some(window) = self.windows.get_mut(&id).filter(|window| window.tree.contains_target(scroll.target)) else { return false };
        if scroll.phase == TouchScrollPhase::Start {
            window.release_session(&mut self.world, time);
            if !window.engine.owns_scroll_physics()
                && let Some(node) = window.scroll_target(source, scroll.delta)
            {
                window.begin_drag(node, SessionMode::Touch(scroll.contact), scroll.at);
                window.lock_delta(node, scroll.delta);
            }
            window.scroll_engine.keyboard_drag = 0.0;
        }
        if matches!(scroll.phase, TouchScrollPhase::End | TouchScrollPhase::Cancel) {
            let Some(node) = window.touch_target(scroll) else { return false };
            let displacement = window.scroll_state(node).unwrap_or_default().overscroll;
            let cancelled = scroll.phase == TouchScrollPhase::Cancel;
            window.finish_drag(&mut self.world, node, time, !cancelled, cancelled);
            window.scroll_engine.session = None;
            if displacement != Vec2::default() {
                let phase = if cancelled { GesturePhase::Cancelled } else { GesturePhase::Ended };
                self.notify_overscroll(id, node, OverscrollEvent { phase, displacement });
            }
            return true;
        }

        let mut dismiss = false;
        if window.keyboard_open
            && window.tree.focus().is_some_and(|focus| window.tree.editor(focus).is_some())
            && let Some(core) = window.tree.node(source)
        {
            let drag = &mut window.scroll_engine.keyboard_drag;
            *drag = (*drag - scroll.delta.y).max(0.0);
            dismiss = core.flags.contains(NodeFlags::DISMISS_KEYBOARD_IMMEDIATELY)
                || core.flags.contains(NodeFlags::DISMISS_KEYBOARD_INTERACTIVELY) && *drag >= KEYBOARD_DISMISS_DISTANCE;
            if dismiss {
                window.keyboard_open = false;
                self.apply_operation(id, RuntimeOp::SetFocus { node: None, visible: false }, routed);
            }
        }

        let handler = scroll.handler(&self.windows[&id].tree, TouchScrollStage::Pre, scroll.delta);
        let used = handler.map_or_default(|handler| self.invoke_intent(id, handler).scroll);
        let available = TouchScrollIntent::remaining(scroll.delta, used);
        if available != Vec2::default() {
            routed.push_front(Routed::ScrollViewport(id, scroll, available));
        }
        dismiss || used != Vec2::default()
    }

    pub(super) fn scroll_viewport(&mut self, id: SurfaceId, scroll: TouchScrollIntent, available: Vec2) -> Vec2 {
        let Some(window) = self.windows.get_mut(&id) else { return Vec2::default() };
        let Some(node) = window.touch_target(scroll) else { return Vec2::default() };
        let before = window.scroll_state(node).unwrap_or_default();
        let delta = window.lock_delta(node, available);
        let used = window.drag_viewport(node, delta);
        window.record_drag(node, used, scroll.at);
        let after = window.scroll_state(node).unwrap_or_default();
        self.notify_drag_overscroll(id, node, before, after);
        used
    }

    pub(super) fn scroll_post(&mut self, id: SurfaceId, scroll: TouchScrollIntent, available: Vec2) -> bool {
        let Some(window) = self.windows.get(&id) else { return false };
        let handler = scroll.handler(&window.tree, TouchScrollStage::Post, available);
        let outcome = handler.map_or_default(|handler| self.invoke_intent(id, handler));
        let mut handled = outcome.consumed || outcome.scroll != Vec2::default();
        let time = self.scroll_time();
        let Some(window) = self.windows.get_mut(&id) else { return handled };
        if let Some(node) = window.touch_target(scroll) {
            let before = window.scroll_state(node).unwrap_or_default();
            let delta = window.lock_delta(node, TouchScrollIntent::remaining(available, outcome.scroll));
            if window.drag_overscroll(node, delta, time) {
                window.record_drag(node, delta, scroll.at);
                handled = true;
            }
            let after = window.scroll_state(node).unwrap_or_default();
            self.notify_drag_overscroll(id, node, before, after);
        }
        handled
    }

    pub(super) fn route_scrollbar(&mut self, id: SurfaceId, intent: ScrollbarScroll) -> bool {
        let time = self.scroll_time();
        let window = self.windows.get_mut(&id).expect("scroll window");
        let frame_interval = window.frame_interval();
        let node = if intent.phase == ScrollbarPhase::Cancel {
            let Some(node) = intent.target.node() else { return false };
            node
        } else {
            let Some(node) = intent.resolve(&window.tree) else { return false };
            node
        };
        match intent.phase {
            ScrollbarPhase::Start { travel } => {
                let Some(range) = window.engine.scroll_range(node) else { return false };
                if !travel.is_finite() || travel <= 0.0 {
                    return false;
                }
                window.release_session(&mut self.world, time);
                let state = window.scroll_state(node).unwrap_or_default();
                let max = intent.axis.offset(range.max);
                let origin = if max > 0.0 { (intent.axis.offset(state.offset) / max).clamp(0.0, 1.0) } else { 0.0 };
                window.scroll_engine.thumb = Some(ThumbDrag {
                    node,
                    axis: intent.axis,
                    origin,
                    travel,
                    progress: origin,
                    sampled_at: time.now,
                    progress_per_second: 0.0,
                });
                window.update_thumb(time.now);
            }
            ScrollbarPhase::Move { distance } => {
                let Some(thumb) = window.scroll_engine.thumb.as_mut().filter(|thumb| thumb.node == node && thumb.axis == intent.axis)
                else {
                    return false;
                };
                thumb.move_to(distance, time.now, frame_interval);
                window.update_thumb(time.now);
            }
            ScrollbarPhase::End | ScrollbarPhase::Cancel => {
                if !window.scroll_engine.thumb.is_some_and(|thumb| thumb.node == node && thumb.axis == intent.axis) {
                    return false;
                }
                window.scroll_engine.thumb = None;
                if let Some(state) = window.scroll_state(node) {
                    window.write_scroll(node, resting(state.offset), None);
                }
            }
            ScrollbarPhase::Page { delta } => {
                return window.discrete_scroll(&mut self.world, node, intent.axis.vector(delta), time, true) != Vec2::default();
            }
        }
        true
    }

    fn notify_drag_overscroll(&mut self, id: SurfaceId, node: NodeId, before: ScrollState, after: ScrollState) {
        if before.overscroll != after.overscroll {
            let phase = if before.overscroll == Vec2::default() { GesturePhase::Started } else { GesturePhase::Changed };
            self.notify_overscroll(id, node, OverscrollEvent { phase, displacement: after.overscroll });
        }
    }

    fn notify_overscroll(&mut self, id: SurfaceId, node: NodeId, overscroll: OverscrollEvent) {
        let tree = &self.windows[&id].tree;
        if tree.is_interactive(node) {
            let kind = HandlerKind::Overscroll;
            self.invoke_node(
                id,
                node,
                kind,
                HandlerEvent::Interaction {
                    target: tree.guard(node),
                    kind,
                    payload: InteractionPayload::Overscroll(overscroll),
                    local_pos: None,
                },
            );
        }
    }
}

fn resting(offset: Vec2) -> ScrollState {
    ScrollState { offset, ..Default::default() }
}

impl SurfaceRuntime {
    fn install_track(
        &mut self,
        world: &mut ReactiveWorld,
        node: NodeId,
        state: ScrollState,
        track: ScrollTrack,
        range: ScrollRange,
        time: ScrollTime,
    ) {
        let now = time.now.as_secs_f64();
        let rest = track.rest_time(REST);
        let bounds = motion_bounds(track, range);
        let mut horizon_time = rest.min(track.crossing_after(bounds, now).unwrap_or(f64::INFINITY));
        let mut eager = !self.engine.samples_scroll_tracks();
        let velocity = logical_velocity(state, range);
        for binding in &self.feedback {
            if !world.is_scope_alive(binding.scope) || !matches!(binding.node, NodeRef::Existing { id, .. } if id == node) {
                continue;
            }
            match binding.signal {
                FeedbackSignal::Scroll(_) | FeedbackSignal::ScrollState(_) | FeedbackSignal::ScrollAnchor(_) => eager = true,
                FeedbackSignal::ScrollWindow(subscription) if world.is_alive(subscription.window.id()) => {
                    let band = world.read().get(subscription.window);
                    if !exited(band, state.offset, velocity) {
                        let band = logical_bounds(band, range);
                        if let Some(exit) = track.crossing_after(band, now) {
                            horizon_time = horizon_time.min(exit);
                        }
                    }
                }
                _ => {}
            }
        }
        let Some(horizon) = duration_at(horizon_time) else {
            self.write_scroll(node, resting(state.offset), None);
            return;
        };
        let policy = self.tree.scroll(node).unwrap().policy;
        let mut scheduled = ScheduledScroll { deadline: horizon, horizon, range, sampled_at: time.now, policy, eager };
        scheduled.set_frame_interval(self.frame_interval);
        self.scroll_engine.tracks.insert(node, scheduled);
        self.write_scroll(node, state, Some(ActiveScrollTrack { track, horizon_time }));
    }

    pub(super) fn apply_scroll_feedback(&mut self, world: &mut ReactiveWorld, update: RuntimeOp, time: ScrollTime) {
        let RuntimeOp::UpdateScroll { node, update: ScrollUpdate::Resolve { offset, .. } } = update else {
            self.apply(update);
            return;
        };
        let Some(slot) = self.tree.scroll(node).copied().filter(|slot| slot.requested.is_some()) else {
            self.apply(update);
            return;
        };

        let mut state = self.scroll_state(node).unwrap();
        if let Some(active) = slot.track {
            let (raw, velocity) = active.track.sample(time.now.as_secs_f64());
            if let Some(range) = self.engine.scroll_range(node) {
                state = split_sample(raw, velocity, range, slot.activity);
            }
        }
        self.apply(update);
        if self.scroll_engine.session.as_ref().is_some_and(|session| session.target == node) {
            self.scroll_engine.session = None;
        }
        if self.scroll_engine.thumb.is_some_and(|thumb| thumb.node == node) {
            self.scroll_engine.thumb = None;
        }
        if !time.reduced
            && !self.engine.owns_scroll_physics()
            && let Some(range) = self.engine.scroll_range(node)
            && let Animation::Spring(authored) = self.tree.visual(node).layout_animation
            && let Some(params) = self.scroll_engine.physics.programmatic_spring(slot.policy, authored)
            && (state.offset != offset || state.overscroll != Vec2::default())
        {
            let origin = add(state.offset, state.overscroll);
            let track = spring(origin, offset, state.velocity, params, time.now.as_secs_f64());
            self.install_track(world, node, ScrollState { activity: ScrollActivity::Programmatic, ..state }, track, range, time);
        } else {
            self.write_scroll(node, resting(offset), None);
        }
    }

    pub(super) fn apply_external_scroll(&mut self, node: NodeId, offset: Vec2) {
        self.apply(RuntimeOp::UpdateScroll { node, update: ScrollUpdate::Resolve { offset, clamped: false } });
        self.write_scroll(node, resting(offset), None);
    }

    pub(super) fn reconcile_scrolls(&mut self, world: &mut ReactiveWorld, time: ScrollTime, force: bool) -> bool {
        if self.scroll_engine.session.as_ref().is_some_and(|session| !self.tree.is_live(session.target)) {
            self.scroll_engine.session = None;
        }
        if self.scroll_engine.thumb.is_some_and(|thumb| !self.tree.is_interactive(thumb.node))
            && let Some(thumb) = self.scroll_engine.thumb.take()
            && let Some(state) = self.scroll_state(thumb.node)
        {
            self.write_scroll(thumb.node, resting(state.offset), None);
        }
        let mut changed = self.settle_wheel_handoff(time.now);
        let nodes: Vec<_> = self.scroll_engine.tracks.keys().copied().collect();
        for node in nodes {
            let scheduled = self.scroll_engine.tracks[&node];
            let Some(slot) = self.tree.scroll(node).copied() else {
                self.scroll_engine.tracks.remove(&node);
                continue;
            };
            let Some(active) = slot.track else {
                self.scroll_engine.tracks.remove(&node);
                continue;
            };
            let Some(range) = self.engine.scroll_range(node) else {
                self.write_scroll(node, resting(slot.offset), None);
                changed = true;
                continue;
            };
            let resized = range != scheduled.range || slot.policy != scheduled.policy;
            let eager_now = scheduled.eager && self.frame_interval.is_zero();
            if !time.reduced && !resized && time.now < scheduled.deadline && (!(force || eager_now) || time.now == scheduled.sampled_at) {
                continue;
            }
            let previous = self.scroll_state(node).unwrap();
            let (state, track) = self.sample_motion(node, previous, active.track, range, time, resized);
            if previous.activity == ScrollActivity::Momentum {
                self.follow_after_user_scroll(node, previous.offset, state.offset, range);
            }
            if let Some(track) = track {
                self.install_track(world, node, state, track, range, time);
            } else {
                self.write_scroll(node, state, None);
            }
            changed |= previous != state || slot.track != self.tree.scroll(node).and_then(|slot| slot.track);
        }
        changed
    }

    pub(super) fn refresh_scroll_windows(&mut self, world: &mut ReactiveWorld, time: ScrollTime) {
        if !self.feedback.iter().any(|binding| matches!(binding.signal, FeedbackSignal::ScrollWindow(_))) {
            return;
        }
        let nodes: Vec<_> = self.scroll_engine.tracks.keys().copied().collect();
        for node in nodes {
            let scheduled = self.scroll_engine.tracks[&node];
            let Some(active) = self.tree.scroll(node).and_then(|slot| slot.track) else { continue };
            if self.tree.scroll(node).is_some_and(|slot| slot.policy != scheduled.policy) {
                continue;
            }
            let state = self.scroll_state(node).unwrap();
            let sampled = ScrollTime { now: scheduled.sampled_at, ..time };
            self.install_track(world, node, state, active.track, scheduled.range, sampled);
        }
    }

    fn sample_motion(
        &self,
        node: NodeId,
        previous: ScrollState,
        mut track: ScrollTrack,
        range: ScrollRange,
        time: ScrollTime,
        range_changed: bool,
    ) -> (ScrollState, Option<ScrollTrack>) {
        let now = time.now.as_secs_f64();
        let zero = Vec2::default();
        if time.reduced {
            let target = match track {
                ScrollTrack::Spring { target, .. } => target,
                ScrollTrack::Decay { .. } => track.sample(now).0,
            };
            return (resting(range.clamp(target)), None);
        }
        let policy = self.tree.scroll(node).unwrap().policy;
        let mut activity = previous.activity;
        if range_changed {
            let (position, velocity) = track.sample(now);
            let origin = range.clamp(position);
            let velocity = filter_axes(velocity, policy.axes);
            track = match track {
                ScrollTrack::Spring { target, params, .. } => {
                    let target = range.clamp(target);
                    if origin == target && activity == ScrollActivity::Rebounding {
                        return (resting(target), None);
                    }
                    spring(origin, target, logical_velocity(split_sample(origin, velocity, range, activity), range), params, now)
                }
                ScrollTrack::Decay { rate_per_ms, .. } => ScrollTrack::Decay { origin, velocity, rate_per_ms, start_s: now },
            };
        }
        let mut after = track.start_time();
        loop {
            let rest = track.rest_time(REST);
            let bounds = motion_bounds(track, range);
            let boundary = track.crossing_after(bounds, after).unwrap_or(f64::INFINITY);
            if rest <= now && rest <= boundary {
                let target = match track {
                    ScrollTrack::Spring { target, .. } => target,
                    ScrollTrack::Decay { .. } => track.sample(rest).0,
                };
                return (resting(range.clamp(target)), None);
            }
            if boundary > now {
                let (raw, velocity) = track.sample(now);
                return (split_sample(raw, velocity, range, activity), Some(track));
            }
            let (position, velocity) = track.sample(boundary);
            let offset = range.clamp(position);
            match track {
                ScrollTrack::Decay { rate_per_ms, .. } => {
                    let outward =
                        |pos: f32, speed: f32, max: f32| if pos <= 0.0 && speed < 0.0 || pos >= max && speed > 0.0 { speed } else { 0.0 };
                    let impact = Vec2::new(outward(position.x, velocity.x, range.max.x), outward(position.y, velocity.y, range.max.y));
                    let remaining = sub(velocity, impact);
                    if impact != zero && self.scroll_engine.physics.bounce(policy) {
                        let rate = (-1000.0 * rate_per_ms.ln()) as f32;
                        let target = range.clamp(add(offset, Vec2::new(remaining.x / rate, remaining.y / rate)));
                        let coefficient = self.scroll_engine.physics.rubber_band_coefficient();
                        let velocity = add(remaining, Vec2::new(impact.x * coefficient, impact.y * coefficient));
                        track = spring(offset, target, velocity, self.scroll_engine.physics.rebound_spring(), boundary);
                        activity = ScrollActivity::Rebounding;
                    } else if impact != zero && remaining != zero {
                        track = ScrollTrack::Decay { origin: offset, velocity: remaining, rate_per_ms, start_s: boundary };
                    } else {
                        return (resting(offset), None);
                    }
                }
                ScrollTrack::Spring { target, params, .. } => {
                    let target = range.clamp(target);
                    if target == offset || activity == ScrollActivity::Rebounding {
                        return (resting(target), None);
                    }
                    track = spring(offset, target, zero, params, boundary);
                    // The retained spring can overshoot when authored with bounce.
                    if params.bounce > 0.0 {
                        track = spring(offset, target, zero, crate::model::scene::motion::Spring::new(params.duration, 0.0), boundary);
                    }
                }
            }
            after = boundary;
        }
    }
}

fn motion_bounds(track: ScrollTrack, range: ScrollRange) -> ScrollWindow {
    let mut bounds = ScrollWindow { min: Vec2::default(), max: range.max };
    if let ScrollTrack::Spring { origin, target, velocity, .. } = track {
        if origin.x < 0.0 || origin.x <= 0.0 && target.x == 0.0 && velocity.x < 0.0 {
            bounds.min.x = f32::NEG_INFINITY;
        }
        if origin.x > range.max.x || origin.x >= range.max.x && target.x == range.max.x && velocity.x > 0.0 {
            bounds.max.x = f32::INFINITY;
        }
        if origin.y < 0.0 || origin.y <= 0.0 && target.y == 0.0 && velocity.y < 0.0 {
            bounds.min.y = f32::NEG_INFINITY;
        }
        if origin.y > range.max.y || origin.y >= range.max.y && target.y == range.max.y && velocity.y > 0.0 {
            bounds.max.y = f32::INFINITY;
        }
    }
    bounds
}

fn logical_bounds(mut band: ScrollWindow, range: ScrollRange) -> ScrollWindow {
    if band.min.x <= 0.0 {
        band.min.x = f32::NEG_INFINITY;
    }
    if band.min.y <= 0.0 {
        band.min.y = f32::NEG_INFINITY;
    }
    if band.max.x >= range.max.x {
        band.max.x = f32::INFINITY;
    }
    if band.max.y >= range.max.y {
        band.max.y = f32::INFINITY;
    }
    band
}

pub(super) fn logical_velocity(state: ScrollState, range: ScrollRange) -> Vec2 {
    let axis = |offset, velocity, max| {
        if offset == 0.0 && velocity < 0.0 || offset == max && velocity > 0.0 { 0.0 } else { velocity }
    };
    Vec2::new(axis(state.offset.x, state.velocity.x, range.max.x), axis(state.offset.y, state.velocity.y, range.max.y))
}

fn split_sample(raw: Vec2, velocity: Vec2, range: ScrollRange, activity: ScrollActivity) -> ScrollState {
    let offset = range.clamp(raw);
    ScrollState { offset, overscroll: sub(raw, offset), velocity, activity }
}
