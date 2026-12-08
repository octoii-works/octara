use super::*;
use crate::model::scene::geometry::Size;
use crate::runtime::scroll::{release_drag, stretch};
use crate::runtime::surface::ScrollSnapshot;

impl SurfaceRuntime {
    pub(crate) fn scroll_state(&self, node: NodeId) -> Option<ScrollState> {
        self.tree.scroll(node).map(ScrollSlot::state)
    }

    pub(crate) fn scroll_state_at(&self, node: NodeId, now: Duration) -> Option<ScrollState> {
        Some(self.sample_scroll(node, self.tree.scroll(node)?, now))
    }

    pub(crate) fn scroll_snapshot_at(&self, node: NodeId, now: Duration) -> Option<ScrollSnapshot> {
        let slot = self.tree.scroll(node)?;
        Some(ScrollSnapshot {
            state: self.sample_scroll(node, slot, now),
            maintain_anchor: slot.maintains_anchor(),
            follow_tail: slot.follow_tail_active && slot.requested.is_none(),
        })
    }

    pub(super) fn sample_scroll(&self, node: NodeId, slot: &ScrollSlot, now: Duration) -> ScrollState {
        if let Some(active) = slot.track
            && let Some(range) = self.engine.scroll_range(node)
        {
            let (offset, velocity) = active.track.sample(now.as_secs_f64().min(active.horizon_time));
            split_sample(offset, velocity, range, slot.activity)
        } else {
            slot.state()
        }
    }

    pub(super) fn write_scroll(&mut self, node: NodeId, state: ScrollState, track: Option<ActiveScrollTrack>) {
        if track.is_none() {
            self.scroll_engine.tracks.remove(&node);
        }
        self.apply(RuntimeOp::UpdateScroll { node, update: ScrollUpdate::Motion { state, track } });
    }

    pub(super) fn scroll_chain(&self, hit: NodeId) -> Vec<NodeId> {
        std::iter::successors(Some(hit), |&node| self.tree.physical_parent(node))
            .filter(|&node| self.tree.is_interactive(node) && self.tree.scroll(node).is_some() && self.engine.scroll_range(node).is_some())
            .collect()
    }

    pub(super) fn scroll_target(&self, hit: NodeId, delta: Vec2) -> Option<NodeId> {
        let mut bounce = None;
        let mut fallback = None;
        for node in self.scroll_chain(hit) {
            let slot = self.tree.scroll(node).unwrap();
            let axis_delta = filter_axes(delta, slot.policy.axes);
            let range = self.engine.scroll_range(node).unwrap();
            if axis_delta == Vec2::default() && delta != Vec2::default() {
                if slot.policy.chaining == ScrollChaining::Stop {
                    break;
                }
                continue;
            }
            fallback.get_or_insert(node);
            if range.clamp(add(slot.offset, axis_delta)) != slot.offset
                || slot.overscroll != Vec2::default()
                || delta == Vec2::default() && range.max != Vec2::default()
            {
                return Some(node);
            }
            if bounce.is_none() && self.scroll_engine.physics.bounce(slot.policy) {
                bounce = Some(node);
            }
            if slot.policy.chaining == ScrollChaining::Stop {
                return bounce.or(Some(node));
            }
        }
        bounce.or(fallback)
    }

    pub(super) fn begin_drag(&mut self, node: NodeId, mode: SessionMode, at: Duration) {
        self.scroll_engine.session = Some(ActiveScrollSession::new(node, mode, at));
        self.interrupt_drag(node);
    }

    pub(super) fn interrupt_drag(&mut self, node: NodeId) {
        if let Some(mut state) = self.scroll_state(node) {
            state.activity = ScrollActivity::DirectDrag;
            self.write_scroll(node, state, None);
        }
    }

    pub(super) fn release_session(&mut self, world: &mut ReactiveWorld, time: ScrollTime) {
        if let Some(session) = self.scroll_engine.session.take()
            && matches!(session.mode, SessionMode::Direct | SessionMode::Momentum | SessionMode::Touch(_))
        {
            self.finish_drag(world, session.target, time, false, true);
        }
    }

    pub(super) fn touch_target(&self, scroll: TouchScrollIntent) -> Option<NodeId> {
        self.scroll_engine
            .session
            .as_ref()
            .filter(|session| session.mode == SessionMode::Touch(scroll.contact))
            .map(|session| session.target)
    }

    pub(super) fn lock_delta(&mut self, node: NodeId, delta: Vec2) -> Vec2 {
        let Some(slot) = self.tree.scroll(node) else { return Vec2::default() };
        self.scroll_engine.session.as_mut().map_or(Vec2::default(), |session| session.lock_delta(delta, slot.policy.axes))
    }

    pub(super) fn record_drag(&mut self, node: NodeId, used: Vec2, at: Duration) {
        let Some(mut state) = self.scroll_state(node) else { return };
        if let Some(session) = self.scroll_engine.session.as_mut() {
            state.velocity = session.velocity.push(at, used);
            self.write_scroll(node, state, None);
        }
    }

    fn viewport_extent(&self, node: NodeId) -> Size {
        self.engine.geometry(node).map_or(self.options.viewport.unobscured_size(), |layout| {
            Size::new(layout.rect.w - layout.border.left - layout.border.right, layout.rect.h - layout.border.top - layout.border.bottom)
        })
    }

    pub(super) fn drag_viewport(&mut self, node: NodeId, delta: Vec2) -> Vec2 {
        let (Some(state), Some(range)) = (self.scroll_state(node), self.engine.scroll_range(node)) else { return Vec2::default() };
        let (offset, overscroll, used) = release_drag(
            state.offset,
            state.overscroll,
            delta,
            range,
            self.viewport_extent(node),
            self.scroll_engine.physics.rubber_band_coefficient(),
        );
        self.follow_after_user_scroll(node, state.offset, offset, range);
        self.write_scroll(node, ScrollState { offset, overscroll, ..state }, None);
        used
    }

    pub(super) fn drag_overscroll(&mut self, node: NodeId, delta: Vec2, time: ScrollTime) -> bool {
        if time.reduced || delta == Vec2::default() {
            return false;
        }
        let Some(slot) = self.tree.scroll(node).filter(|slot| self.scroll_engine.physics.bounce(slot.policy)) else { return false };
        let state = self.scroll_state(node).unwrap();
        let overscroll = stretch(slot.overscroll, delta, self.viewport_extent(node), self.scroll_engine.physics.rubber_band_coefficient());
        if overscroll == state.overscroll {
            return false;
        }
        self.write_scroll(node, ScrollState { overscroll, ..state }, None);
        true
    }

    pub(super) fn finish_drag(&mut self, world: &mut ReactiveWorld, node: NodeId, time: ScrollTime, fling: bool, cancelled: bool) {
        let Some(mut state) = self.scroll_state(node) else { return };
        let Some(range) = self.engine.scroll_range(node) else {
            self.write_scroll(node, resting(state.offset), None);
            return;
        };
        if fling && let Some(session) = self.scroll_engine.session.as_mut() {
            state.velocity = session.velocity.push(time.now, Vec2::default());
        }
        if cancelled {
            state.velocity = Vec2::default();
        }
        let now = time.now.as_secs_f64();
        if !time.reduced && state.overscroll != Vec2::default() {
            let c = self.scroll_engine.physics.rubber_band_coefficient();
            let extent = self.viewport_extent(node);
            let outward = |over: f32, speed: f32, extent: f32| {
                if over * speed > 0.0 && extent > 0.0 { c * speed * (1.0 - over.abs() / extent).max(0.0).powi(2) } else { 0.0 }
            };
            let velocity = Vec2::new(
                outward(state.overscroll.x, state.velocity.x, extent.width),
                outward(state.overscroll.y, state.velocity.y, extent.height),
            );
            let track =
                spring(add(state.offset, state.overscroll), state.offset, velocity, self.scroll_engine.physics.rebound_spring(), now);
            state.activity = ScrollActivity::Rebounding;
            state.velocity = velocity;
            self.install_track(world, node, state, track, range, time);
        } else if !time.reduced && fling && state.velocity != Vec2::default() {
            let rate_per_ms = self.scroll_engine.physics.decay_rate_per_ms();
            if !(0.0..1.0).contains(&rate_per_ms) || rate_per_ms == 0.0 {
                self.write_scroll(node, resting(state.offset), None);
                return;
            }
            let track = ScrollTrack::Decay { origin: state.offset, velocity: state.velocity, rate_per_ms, start_s: now };
            state.activity = ScrollActivity::Momentum;
            self.install_track(world, node, state, track, range, time);
        } else {
            self.write_scroll(node, resting(state.offset), None);
        }
    }

    pub(super) fn discrete_scroll(&mut self, world: &mut ReactiveWorld, node: NodeId, delta: Vec2, time: ScrollTime, page: bool) -> Vec2 {
        let (Some(slot), Some(range)) = (self.tree.scroll(node).copied(), self.engine.scroll_range(node)) else { return Vec2::default() };
        let delta = filter_axes(delta, slot.policy.axes);
        let previous = slot
            .track
            .and_then(|active| match active.track {
                ScrollTrack::Spring { target, .. } if slot.activity == ScrollActivity::Momentum => Some(target),
                _ => None,
            })
            .unwrap_or(slot.offset);
        let target = range.clamp(add(previous, delta));
        let used = sub(target, previous);
        if used == Vec2::default() {
            return used;
        }
        self.release_session(world, time);
        self.follow_after_user_scroll(node, previous, target, range);
        let mut state = self.scroll_state(node).unwrap();
        if !time.reduced
            && !page
            && slot.policy.smooth_wheel
            && let Some(params) = self.scroll_engine.physics.wheel_spring(slot.policy)
            && params.duration.is_finite()
            && params.duration > 0.0
            && (-1.0..1.0).contains(&params.bounce)
        {
            let origin = add(state.offset, state.overscroll);
            let distance = sub(target, origin);
            let angular_rate = std::f64::consts::TAU / f64::from(params.duration);
            let carry_velocity = |velocity: f32, distance: f32| {
                // Keep retargeting continuous while avoiding a crossing of the new target.
                let direction = distance.signum();
                let limit = (angular_rate * f64::from(distance.abs())) as f32;
                (velocity * direction).max(0.0).min(limit) * direction
            };
            state.velocity = Vec2::new(carry_velocity(state.velocity.x, distance.x), carry_velocity(state.velocity.y, distance.y));
            let track = spring(origin, target, state.velocity, params, time.now.as_secs_f64());
            state.activity = ScrollActivity::Momentum;
            self.install_track(world, node, state, track, range, time);
        } else {
            self.write_scroll(node, resting(target), None);
        }
        used
    }

    pub(in crate::runtime::cycle) fn update_thumb(&mut self, now: Duration) {
        let Some(thumb) = self.scroll_engine.thumb else { return };
        let (Some(state), Some(range)) = (self.scroll_state(thumb.node), self.engine.scroll_range(thumb.node)) else {
            self.scroll_engine.thumb = None;
            return;
        };
        let offset = range.clamp(thumb.offset(state.offset, range));
        self.follow_after_user_scroll(thumb.node, state.offset, offset, range);
        self.write_scroll(
            thumb.node,
            ScrollState {
                velocity: thumb.velocity(range, now),
                activity: ScrollActivity::ThumbDrag { anchor_ratio: thumb.progress },
                ..resting(offset)
            },
            None,
        );
    }

    pub(super) fn follow_after_user_scroll(&mut self, node: NodeId, previous: Vec2, offset: Vec2, range: ScrollRange) {
        let Some(ScrollAnchorPolicy::FollowTail { threshold_px }) = self.tree.scroll(node).map(|slot| slot.policy.anchor) else {
            return;
        };
        if offset.y < previous.y {
            self.apply(RuntimeOp::ReleaseFollowTail { node });
        } else if offset.y > previous.y && offset.y >= range.max.y - threshold_px.max(0.0) {
            self.apply(RuntimeOp::ResumeFollowTail { node });
        }
    }
}

pub(super) fn duration_at(seconds: f64) -> Option<Duration> {
    let timestamp = Duration::try_from_secs_f64(seconds).ok()?;
    Some(if timestamp.as_secs_f64() < seconds { timestamp.saturating_add(Duration::from_nanos(1)) } else { timestamp })
}
