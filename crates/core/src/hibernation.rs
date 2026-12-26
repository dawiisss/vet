use crate::SessionId;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivityState {
    /// Visible in at least one window's active tab — never hibernated.
    Foreground,
    /// Hidden in a background tab, within the active terminal budget.
    Warm,
    /// Hidden in a background tab and over the active terminal budget.
    Hibernated,
}

/// Foreground-priority LRU policy for bounding active background terminal work.
#[derive(Clone, Debug)]
pub struct HibernationPolicy {
    max_active: usize,
    tick: u64,
    last_used: BTreeMap<SessionId, u64>,
}

impl Default for HibernationPolicy {
    fn default() -> Self {
        Self::new(8)
    }
}

impl HibernationPolicy {
    pub fn new(max_active: usize) -> Self {
        Self {
            max_active: max_active.max(1),
            tick: 0,
            last_used: BTreeMap::new(),
        }
    }

    pub fn max_active(&self) -> usize {
        self.max_active
    }

    pub fn set_max_active(&mut self, limit: usize) {
        self.max_active = limit.max(1);
    }

    pub fn touch(&mut self, session: SessionId) {
        self.tick = self.tick.saturating_add(1);
        self.last_used.insert(session, self.tick);
    }

    pub fn remove(&mut self, session: SessionId) {
        self.last_used.remove(&session);
    }

    /// Classify every live session given the set of currently visible foreground sessions.
    ///
    /// Foreground sessions are always `Foreground` even if there are more visible panes than
    /// `max_active`. Remaining budget slots are granted to the most recently used hidden sessions;
    /// all older hidden sessions become `Hibernated`.
    pub fn evaluate(
        &self,
        all_sessions: impl IntoIterator<Item = SessionId>,
        foreground: &BTreeSet<SessionId>,
    ) -> BTreeMap<SessionId, ActivityState> {
        let mut states = BTreeMap::new();
        let mut hidden: Vec<(u64, SessionId)> = Vec::new();
        let mut fg_count = 0usize;

        for sid in all_sessions {
            if foreground.contains(&sid) {
                states.insert(sid, ActivityState::Foreground);
                fg_count += 1;
            } else {
                let recency = self.last_used.get(&sid).copied().unwrap_or(0);
                hidden.push((recency, sid));
            }
        }

        // Most recently used hidden sessions first; tie-break deterministically by SessionId.
        hidden.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
        let warm_slots = self.max_active.saturating_sub(fg_count);
        for (idx, (_, sid)) in hidden.into_iter().enumerate() {
            let state = if idx < warm_slots {
                ActivityState::Warm
            } else {
                ActivityState::Hibernated
            };
            states.insert(sid, state);
        }
        states
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn foreground_priority_and_lru_hibernation() {
        let mut policy = HibernationPolicy::new(2);
        let s1 = SessionId::new(1);
        let s2 = SessionId::new(2);
        let s3 = SessionId::new(3);
        let s4 = SessionId::new(4);

        policy.touch(s1);
        policy.touch(s2);
        policy.touch(s3);
        policy.touch(s4);

        let fg: BTreeSet<SessionId> = [s4].into_iter().collect();
        let states = policy.evaluate([s1, s2, s3, s4], &fg);
        assert_eq!(states[&s4], ActivityState::Foreground);
        assert_eq!(states[&s3], ActivityState::Warm);
        assert_eq!(states[&s2], ActivityState::Hibernated);
        assert_eq!(states[&s1], ActivityState::Hibernated);

        // Bringing s1 to foreground restores it and hibernates older hidden tabs.
        policy.touch(s1);
        let fg2: BTreeSet<SessionId> = [s1].into_iter().collect();
        let states2 = policy.evaluate([s1, s2, s3, s4], &fg2);
        assert_eq!(states2[&s1], ActivityState::Foreground);
        assert_eq!(states2[&s4], ActivityState::Warm);
        assert_eq!(states2[&s3], ActivityState::Hibernated);
        assert_eq!(states2[&s2], ActivityState::Hibernated);
    }

    #[test]
    fn multiple_visible_panes_never_hibernate_even_above_limit() {
        let policy = HibernationPolicy::new(1);
        let s1 = SessionId::new(1);
        let s2 = SessionId::new(2);
        let s3 = SessionId::new(3);
        let fg: BTreeSet<SessionId> = [s1, s2].into_iter().collect();
        let states = policy.evaluate([s1, s2, s3], &fg);
        assert_eq!(states[&s1], ActivityState::Foreground);
        assert_eq!(states[&s2], ActivityState::Foreground);
        assert_eq!(states[&s3], ActivityState::Hibernated);
    }
}
