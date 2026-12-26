use crate::{DocumentId, PaneId, SessionId};
use std::collections::BTreeSet;

/// Minimum normalized fraction a single child in a split container can occupy.
pub const MIN_PANE_RATIO: f32 = 0.1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PaneKind {
    Terminal(SessionId),
    Editor(DocumentId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pane {
    pub id: PaneId,
    pub kind: PaneKind,
}

/// Layout axis for a split container (matches Vet Electron's `splitTree.ts`).
///
/// - `Horizontal` splits columns side-by-side.
/// - `Vertical` splits rows top-to-bottom.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitDirection {
    Horizontal,
    Vertical,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SplitNode {
    Leaf(Pane),
    Branch {
        direction: SplitDirection,
        children: Vec<SplitNode>,
        sizes: Vec<f32>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemoveOutcome {
    Removed(Pane),
    LastPane(Pane),
    NotFound,
}

impl SplitNode {
    pub fn leaf(pane: Pane) -> Self {
        Self::Leaf(pane)
    }

    pub fn panes(&self) -> Vec<Pane> {
        let mut out = Vec::new();
        self.collect_panes(&mut out);
        out
    }

    fn collect_panes(&self, out: &mut Vec<Pane>) {
        match self {
            Self::Leaf(pane) => out.push(*pane),
            Self::Branch { children, .. } => {
                for child in children {
                    child.collect_panes(out);
                }
            }
        }
    }

    pub fn pane_count(&self) -> usize {
        match self {
            Self::Leaf(_) => 1,
            Self::Branch { children, .. } => children.iter().map(Self::pane_count).sum(),
        }
    }

    pub fn first_pane(&self) -> Pane {
        match self {
            Self::Leaf(pane) => *pane,
            Self::Branch { children, .. } => children[0].first_pane(),
        }
    }

    pub fn find_pane(&self, id: PaneId) -> Option<Pane> {
        match self {
            Self::Leaf(pane) if pane.id == id => Some(*pane),
            Self::Leaf(_) => None,
            Self::Branch { children, .. } => children.iter().find_map(|c| c.find_pane(id)),
        }
    }

    pub fn contains_pane(&self, id: PaneId) -> bool {
        self.find_pane(id).is_some()
    }

    pub fn has_session(&self, session: SessionId) -> bool {
        match self {
            Self::Leaf(p) => p.kind == PaneKind::Terminal(session),
            Self::Branch { children, .. } => children.iter().any(|c| c.has_session(session)),
        }
    }

    pub fn has_document(&self, document: DocumentId) -> bool {
        match self {
            Self::Leaf(p) => p.kind == PaneKind::Editor(document),
            Self::Branch { children, .. } => children.iter().any(|c| c.has_document(document)),
        }
    }

    /// Split `target` along `direction`, placing `new_pane` immediately after it.
    pub fn split_pane(
        &mut self,
        target: PaneId,
        direction: SplitDirection,
        new_pane: Pane,
    ) -> bool {
        match self {
            Self::Leaf(pane) if pane.id == target => {
                let existing = *pane;
                *self = Self::Branch {
                    direction,
                    children: vec![Self::Leaf(existing), Self::Leaf(new_pane)],
                    sizes: vec![0.5, 0.5],
                };
                true
            }
            Self::Leaf(_) => false,
            Self::Branch {
                direction: branch_dir,
                children,
                sizes,
            } => {
                if *branch_dir == direction
                    && let Some(idx) = children
                        .iter()
                        .position(|c| matches!(c, Self::Leaf(p) if p.id == target))
                {
                    let share = sizes[idx] * 0.5;
                    if share >= MIN_PANE_RATIO {
                        sizes[idx] = share;
                        sizes.insert(idx + 1, share);
                    } else {
                        sizes.insert(idx + 1, MIN_PANE_RATIO);
                        normalize_sizes(sizes);
                    }
                    children.insert(idx + 1, Self::Leaf(new_pane));
                    return true;
                }
                for child in children.iter_mut() {
                    if child.split_pane(target, direction, new_pane) {
                        return true;
                    }
                }
                false
            }
        }
    }

    /// Remove `target` from the tree, collapsing single-child branches automatically.
    pub fn remove_pane(&mut self, target: PaneId) -> RemoveOutcome {
        match self {
            Self::Leaf(pane) if pane.id == target => RemoveOutcome::LastPane(*pane),
            Self::Leaf(_) => RemoveOutcome::NotFound,
            Self::Branch {
                children, sizes, ..
            } => {
                for i in 0..children.len() {
                    match children[i].remove_pane(target) {
                        RemoveOutcome::NotFound => continue,
                        RemoveOutcome::Removed(pane) => return RemoveOutcome::Removed(pane),
                        RemoveOutcome::LastPane(pane) => {
                            children.remove(i);
                            sizes.remove(i);
                            if children.len() == 1 {
                                let only = children.pop().unwrap();
                                *self = only;
                            } else {
                                normalize_sizes(sizes);
                            }
                            return RemoveOutcome::Removed(pane);
                        }
                    }
                }
                RemoveOutcome::NotFound
            }
        }
    }

    /// Adjust the divider between `divider_index` and `divider_index + 1` in the branch at `path`.
    pub fn resize_divider(
        &mut self,
        path: &[usize],
        divider_index: usize,
        delta_fraction: f32,
    ) -> bool {
        if !delta_fraction.is_finite() {
            return false;
        }
        let Some(Self::Branch { sizes, .. }) = self.node_mut(path) else {
            return false;
        };
        if divider_index + 1 >= sizes.len() {
            return false;
        }
        let pair_total = sizes[divider_index] + sizes[divider_index + 1];
        let min_each = MIN_PANE_RATIO.min(pair_total * 0.5);
        let new_left =
            (sizes[divider_index] + delta_fraction).clamp(min_each, pair_total - min_each);
        let new_right = pair_total - new_left;
        sizes[divider_index] = new_left;
        sizes[divider_index + 1] = new_right;
        normalize_sizes(sizes);
        true
    }

    /// Reset all child proportions in the branch at `path` to equal shares (double-click reset).
    pub fn reset_divider(&mut self, path: &[usize]) -> bool {
        let Some(Self::Branch { sizes, .. }) = self.node_mut(path) else {
            return false;
        };
        if sizes.is_empty() {
            return false;
        }
        let share = 1.0 / sizes.len() as f32;
        for s in sizes.iter_mut() {
            *s = share;
        }
        true
    }

    /// Swap two leaf panes in place anywhere in the tree.
    pub fn swap_panes(&mut self, a: PaneId, b: PaneId) -> bool {
        if a == b {
            return true;
        }
        let (Some(pane_a), Some(pane_b)) = (self.find_pane(a), self.find_pane(b)) else {
            return false;
        };
        self.replace_both(a, pane_b, b, pane_a);
        true
    }

    fn replace_both(&mut self, id_a: PaneId, with_a: Pane, id_b: PaneId, with_b: Pane) {
        match self {
            Self::Leaf(pane) => {
                if pane.id == id_a {
                    *pane = with_a;
                } else if pane.id == id_b {
                    *pane = with_b;
                }
            }
            Self::Branch { children, .. } => {
                for child in children {
                    child.replace_both(id_a, with_a, id_b, with_b);
                }
            }
        }
    }

    /// Merge `incoming` into this split tree along `direction` (before or after existing content).
    pub fn merge_node(
        &mut self,
        incoming: SplitNode,
        direction: SplitDirection,
        insert_before: bool,
    ) {
        match self {
            Self::Branch {
                direction: branch_dir,
                children,
                sizes,
            } if *branch_dir == direction => {
                let existing_count = children.len();
                match incoming {
                    Self::Branch {
                        direction: in_dir,
                        children: in_children,
                        sizes: in_sizes,
                    } if in_dir == direction => {
                        let in_count = in_children.len();
                        let total = (existing_count + in_count) as f32;
                        let existing_scale = existing_count as f32 / total;
                        let in_scale = in_count as f32 / total;
                        for s in sizes.iter_mut() {
                            *s *= existing_scale;
                        }
                        let scaled_in: Vec<f32> =
                            in_sizes.into_iter().map(|s| s * in_scale).collect();
                        if insert_before {
                            let mut next_children = in_children;
                            next_children.append(children);
                            *children = next_children;
                            let mut next_sizes = scaled_in;
                            next_sizes.append(sizes);
                            *sizes = next_sizes;
                        } else {
                            children.extend(in_children);
                            sizes.extend(scaled_in);
                        }
                        normalize_sizes(sizes);
                    }
                    other => {
                        let new_share = 1.0 / (existing_count + 1) as f32;
                        let scale = 1.0 - new_share;
                        for s in sizes.iter_mut() {
                            *s *= scale;
                        }
                        if insert_before {
                            children.insert(0, other);
                            sizes.insert(0, new_share);
                        } else {
                            children.push(other);
                            sizes.push(new_share);
                        }
                        normalize_sizes(sizes);
                    }
                }
            }
            _ => {
                let placeholder = Self::Leaf(incoming.first_pane());
                let existing = std::mem::replace(self, placeholder);
                let children = if insert_before {
                    vec![incoming, existing]
                } else {
                    vec![existing, incoming]
                };
                *self = Self::Branch {
                    direction,
                    children,
                    sizes: vec![0.5, 0.5],
                };
            }
        }
    }

    /// Collapse the split tree to a single leaf (`keep`) and return all other removed panes.
    pub fn unsplit_keep(&mut self, keep: PaneId) -> Option<Vec<Pane>> {
        let kept = self.find_pane(keep)?;
        let removed: Vec<Pane> = self.panes().into_iter().filter(|p| p.id != keep).collect();
        *self = Self::Leaf(kept);
        Some(removed)
    }

    fn node_mut(&mut self, path: &[usize]) -> Option<&mut Self> {
        let mut current = self;
        for &idx in path {
            match current {
                Self::Branch { children, .. } => {
                    current = children.get_mut(idx)?;
                }
                Self::Leaf(_) => return None,
            }
        }
        Some(current)
    }

    /// Verify structural tree invariants (used in tests and validation).
    pub fn check_invariants(&self) -> Result<(), String> {
        let mut seen = BTreeSet::new();
        self.check_node(&mut seen)
    }

    fn check_node(&self, seen: &mut BTreeSet<PaneId>) -> Result<(), String> {
        match self {
            Self::Leaf(pane) => {
                if !seen.insert(pane.id) {
                    return Err(format!("duplicate pane {}", pane.id));
                }
                Ok(())
            }
            Self::Branch {
                children, sizes, ..
            } => {
                if children.len() < 2 {
                    return Err(format!(
                        "degenerate branch with {} children",
                        children.len()
                    ));
                }
                if children.len() != sizes.len() {
                    return Err("children/sizes length mismatch".to_owned());
                }
                let sum: f32 = sizes.iter().sum();
                if (sum - 1.0).abs() > 1e-3 {
                    return Err(format!("sizes sum to {sum}, expected 1.0"));
                }
                for &s in sizes {
                    if !s.is_finite() || s <= 0.0 {
                        return Err(format!("invalid size {s}"));
                    }
                }
                for child in children {
                    child.check_node(seen)?;
                }
                Ok(())
            }
        }
    }
}

fn normalize_sizes(sizes: &mut [f32]) {
    if sizes.is_empty() {
        return;
    }
    let min_allowed = MIN_PANE_RATIO.min(1.0 / sizes.len() as f32);
    for s in sizes.iter_mut() {
        if !s.is_finite() || *s < min_allowed {
            *s = min_allowed;
        }
    }
    let sum: f32 = sizes.iter().sum();
    if sum > 0.0 {
        for s in sizes.iter_mut() {
            *s /= sum;
        }
    } else {
        let equal = 1.0 / sizes.len() as f32;
        for s in sizes.iter_mut() {
            *s = equal;
        }
    }
}
