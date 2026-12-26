use crate::{
    DocumentId, IdGen, Pane, PaneId, PaneKind, RemoveOutcome, SessionId, SplitDirection, SplitNode,
    TabId, TransferId, WindowId,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

#[derive(Clone, Debug, PartialEq)]
pub struct TabState {
    pub id: TabId,
    pub label: Option<String>,
    pub root: SplitNode,
    pub focused: PaneId,
}

impl TabState {
    fn new(id: TabId, pane: Pane) -> Self {
        Self {
            id,
            label: None,
            root: SplitNode::leaf(pane),
            focused: pane.id,
        }
    }

    pub fn from_parts(id: TabId, label: Option<String>, root: SplitNode, focused: PaneId) -> Self {
        let focused = if root.contains_pane(focused) {
            focused
        } else {
            root.first_pane().id
        };
        Self {
            id,
            label: label.filter(|s| !s.trim().is_empty()),
            root,
            focused,
        }
    }

    pub fn panes(&self) -> Vec<Pane> {
        self.root.panes()
    }

    pub fn pane_count(&self) -> usize {
        self.root.pane_count()
    }

    pub fn focused_pane(&self) -> Option<Pane> {
        self.root.find_pane(self.focused)
    }

    pub fn has_session(&self, session: SessionId) -> bool {
        self.root.has_session(session)
    }

    pub fn has_document(&self, document: DocumentId) -> bool {
        self.root.has_document(document)
    }
}

#[derive(Clone, Debug)]
pub struct WindowState {
    pub id: WindowId,
    pub tabs: Vec<TabState>,
    pub active_tab: Option<TabId>,
}

impl WindowState {
    fn new(id: WindowId) -> Self {
        Self {
            id,
            tabs: Vec::new(),
            active_tab: None,
        }
    }

    pub fn active_tab(&self) -> Option<&TabState> {
        let id = self.active_tab?;
        self.tabs.iter().find(|t| t.id == id)
    }

    pub fn active_tab_mut(&mut self) -> Option<&mut TabState> {
        let id = self.active_tab?;
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    pub fn tab(&self, id: TabId) -> Option<&TabState> {
        self.tabs.iter().find(|t| t.id == id)
    }

    pub fn focused_pane(&self) -> Option<Pane> {
        self.active_tab().and_then(TabState::focused_pane)
    }

    pub fn pane(&self, id: PaneId) -> Option<Pane> {
        self.tabs.iter().find_map(|t| t.root.find_pane(id))
    }

    pub fn all_panes(&self) -> Vec<Pane> {
        let mut out = Vec::new();
        for tab in &self.tabs {
            out.extend(tab.panes());
        }
        out
    }

    pub fn has_session(&self, session: SessionId) -> bool {
        self.tabs.iter().any(|t| t.has_session(session))
    }

    pub fn has_document(&self, document: DocumentId) -> bool {
        self.tabs.iter().any(|t| t.has_document(document))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransferScope {
    Pane(PaneId),
    Tab(TabId),
    AllPanes,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingTransfer {
    pub id: TransferId,
    pub source: WindowId,
    pub destination: Option<WindowId>,
    pub scope: TransferScope,
    pub pane_ids: Vec<PaneId>,
    pub previous_tab: Option<TabId>,
    pub previous_focus: Option<PaneId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommittedTransfer {
    pub id: TransferId,
    pub source: WindowId,
    pub destination: WindowId,
    pub moved: Vec<Pane>,
    pub source_empty: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CancelledTransfer {
    pub id: TransferId,
    pub source: WindowId,
    pub destination: Option<WindowId>,
    pub restored_tab: Option<TabId>,
    pub restored_focus: Option<PaneId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowCloseEffect {
    pub cancelled_transfers: Vec<CancelledTransfer>,
    pub orphaned_sessions: Vec<SessionId>,
    pub orphaned_documents: Vec<DocumentId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TransferError {
    UnknownWindow(WindowId),
    UnknownTab(TabId),
    UnknownPane(PaneId),
    UnknownTransfer(TransferId),
    EmptySource(WindowId),
    CannotExtractSolePane(PaneId),
    AlreadyReserved(PaneId),
    DestinationAlreadyBound(TransferId),
    DestinationNotReady(TransferId),
    SameWindow(WindowId),
    DuplicateResource,
}

impl fmt::Display for TransferError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownWindow(id) => write!(f, "unknown window {id}"),
            Self::UnknownTab(id) => write!(f, "unknown tab {id}"),
            Self::UnknownPane(id) => write!(f, "unknown pane {id}"),
            Self::UnknownTransfer(id) => write!(f, "unknown transfer {id}"),
            Self::EmptySource(id) => write!(f, "source window {id} has no panes to move"),
            Self::CannotExtractSolePane(id) => {
                write!(f, "pane {id} is already the only pane in its tab")
            }
            Self::AlreadyReserved(id) => write!(f, "pane {id} is already reserved for transfer"),
            Self::DestinationAlreadyBound(id) => {
                write!(f, "transfer {id} already has a destination window")
            }
            Self::DestinationNotReady(id) => write!(f, "transfer {id} has no destination window"),
            Self::SameWindow(id) => write!(f, "cannot transfer panes onto the same window {id}"),
            Self::DuplicateResource => write!(f, "session or document is already attached"),
        }
    }
}

impl std::error::Error for TransferError {}

/// Single-owner multi-window, multi-tab, recursive split workspace model.
///
/// Sessions and documents live outside any window widget. Each resource is
/// owned by at most one window, and ownership moves atomically only when a
/// two-phase transfer commits.
#[derive(Debug, Default)]
pub struct Workspace {
    ids: IdGen,
    windows: BTreeMap<WindowId, WindowState>,
    transfers: BTreeMap<TransferId, PendingTransfer>,
}

impl Workspace {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn next_session_id(&mut self) -> SessionId {
        self.ids.session()
    }

    pub fn next_document_id(&mut self) -> DocumentId {
        self.ids.document()
    }

    pub fn next_pane_id(&mut self) -> PaneId {
        self.ids.pane()
    }

    pub fn next_tab_id(&mut self) -> TabId {
        self.ids.tab()
    }

    pub fn open_window(&mut self) -> WindowId {
        let id = self.ids.window();
        self.windows.insert(id, WindowState::new(id));
        id
    }

    pub fn window(&self, id: WindowId) -> Option<&WindowState> {
        self.windows.get(&id)
    }

    pub fn window_count(&self) -> usize {
        self.windows.len()
    }

    pub fn window_ids(&self) -> Vec<WindowId> {
        self.windows.keys().copied().collect()
    }

    pub fn pending_transfers(&self) -> impl Iterator<Item = &PendingTransfer> {
        self.transfers.values()
    }

    pub fn pending_transfer(&self, id: TransferId) -> Option<&PendingTransfer> {
        self.transfers.get(&id)
    }

    fn ensure_unique_resource(&self, kind: PaneKind) -> Result<(), TransferError> {
        match kind {
            PaneKind::Terminal(s) if self.owner_of_session(s).is_some() => {
                Err(TransferError::DuplicateResource)
            }
            PaneKind::Editor(d) if self.owner_of_document(d).is_some() => {
                Err(TransferError::DuplicateResource)
            }
            _ => Ok(()),
        }
    }

    /// Open a new tab containing a single leaf pane and activate it.
    pub fn open_tab(
        &mut self,
        window: WindowId,
        kind: PaneKind,
    ) -> Result<(TabId, PaneId), TransferError> {
        self.ensure_unique_resource(kind)?;
        if !self.windows.contains_key(&window) {
            return Err(TransferError::UnknownWindow(window));
        }
        let tab_id = self.ids.tab();
        let pane_id = self.ids.pane();
        let pane = Pane { id: pane_id, kind };
        let state = self.windows.get_mut(&window).unwrap();
        state.tabs.push(TabState::new(tab_id, pane));
        state.active_tab = Some(tab_id);
        Ok((tab_id, pane_id))
    }

    /// Attach a pane to `window`: opens the first tab if empty, or splits the
    /// active tab's focused pane horizontally.
    pub fn attach_pane(
        &mut self,
        window: WindowId,
        kind: PaneKind,
    ) -> Result<PaneId, TransferError> {
        let active_target = self
            .windows
            .get(&window)
            .ok_or(TransferError::UnknownWindow(window))?
            .active_tab()
            .map(|t| t.focused);
        match active_target {
            None => self.open_tab(window, kind).map(|(_, pane_id)| pane_id),
            Some(target) => self.split_pane(window, target, SplitDirection::Horizontal, kind),
        }
    }

    /// Split `target` pane along `direction` with a new pane and focus the new pane.
    pub fn split_pane(
        &mut self,
        window: WindowId,
        target: PaneId,
        direction: SplitDirection,
        kind: PaneKind,
    ) -> Result<PaneId, TransferError> {
        self.ensure_unique_resource(kind)?;
        let Some(state) = self.windows.get(&window) else {
            return Err(TransferError::UnknownWindow(window));
        };
        if state.pane(target).is_none() {
            return Err(TransferError::UnknownPane(target));
        }
        let pane_id = self.ids.pane();
        let new_pane = Pane { id: pane_id, kind };
        let state = self.windows.get_mut(&window).unwrap();
        for tab in &mut state.tabs {
            if tab.root.split_pane(target, direction, new_pane) {
                tab.focused = pane_id;
                state.active_tab = Some(tab.id);
                return Ok(pane_id);
            }
        }
        Err(TransferError::UnknownPane(target))
    }

    pub fn select_tab(&mut self, window: WindowId, tab_id: TabId) -> bool {
        let Some(state) = self.windows.get_mut(&window) else {
            return false;
        };
        if state.tabs.iter().any(|t| t.id == tab_id) {
            state.active_tab = Some(tab_id);
            true
        } else {
            false
        }
    }

    pub fn select_tab_index(&mut self, window: WindowId, index: usize) -> Option<TabId> {
        let state = self.windows.get_mut(&window)?;
        let id = state.tabs.get(index)?.id;
        state.active_tab = Some(id);
        Some(id)
    }

    pub fn next_tab(&mut self, window: WindowId) -> Option<TabId> {
        self.step_tab(window, 1)
    }

    pub fn prev_tab(&mut self, window: WindowId) -> Option<TabId> {
        self.step_tab(window, -1)
    }

    fn step_tab(&mut self, window: WindowId, delta: isize) -> Option<TabId> {
        let state = self.windows.get_mut(&window)?;
        if state.tabs.is_empty() {
            state.active_tab = None;
            return None;
        }
        let current_idx = state
            .active_tab
            .and_then(|id| state.tabs.iter().position(|t| t.id == id))
            .unwrap_or(0);
        let len = state.tabs.len() as isize;
        let next_idx = ((current_idx as isize + delta).rem_euclid(len)) as usize;
        let next_id = state.tabs[next_idx].id;
        state.active_tab = Some(next_id);
        Some(next_id)
    }

    pub fn reorder_tab(&mut self, window: WindowId, tab_id: TabId, new_index: usize) -> bool {
        let Some(state) = self.windows.get_mut(&window) else {
            return false;
        };
        let Some(old_index) = state.tabs.iter().position(|t| t.id == tab_id) else {
            return false;
        };
        let target = new_index.min(state.tabs.len().saturating_sub(1));
        if old_index == target {
            return true;
        }
        let tab = state.tabs.remove(old_index);
        state.tabs.insert(target, tab);
        true
    }

    pub fn rename_tab(&mut self, window: WindowId, tab_id: TabId, label: Option<String>) -> bool {
        let Some(state) = self.windows.get_mut(&window) else {
            return false;
        };
        let Some(tab) = state.tabs.iter_mut().find(|t| t.id == tab_id) else {
            return false;
        };
        tab.label = label.filter(|s| !s.trim().is_empty());
        true
    }

    pub fn focus_pane(&mut self, window: WindowId, pane: PaneId) -> bool {
        let Some(state) = self.windows.get_mut(&window) else {
            return false;
        };
        for tab in &mut state.tabs {
            if tab.root.contains_pane(pane) {
                tab.focused = pane;
                state.active_tab = Some(tab.id);
                return true;
            }
        }
        false
    }

    pub fn cycle_focus(&mut self, window: WindowId) -> Option<PaneId> {
        let state = self.windows.get_mut(&window)?;
        let tab = state.active_tab_mut()?;
        let panes = tab.panes();
        if panes.is_empty() {
            return None;
        }
        let idx = panes.iter().position(|p| p.id == tab.focused).unwrap_or(0);
        let next = panes[(idx + 1) % panes.len()].id;
        tab.focused = next;
        Some(next)
    }

    pub fn resize_divider(
        &mut self,
        window: WindowId,
        tab_id: TabId,
        path: &[usize],
        divider_index: usize,
        delta_fraction: f32,
    ) -> bool {
        let Some(state) = self.windows.get_mut(&window) else {
            return false;
        };
        let Some(tab) = state.tabs.iter_mut().find(|t| t.id == tab_id) else {
            return false;
        };
        tab.root.resize_divider(path, divider_index, delta_fraction)
    }

    pub fn reset_divider(&mut self, window: WindowId, tab_id: TabId, path: &[usize]) -> bool {
        let Some(state) = self.windows.get_mut(&window) else {
            return false;
        };
        let Some(tab) = state.tabs.iter_mut().find(|t| t.id == tab_id) else {
            return false;
        };
        tab.root.reset_divider(path)
    }

    pub fn swap_panes(&mut self, window: WindowId, tab_id: TabId, a: PaneId, b: PaneId) -> bool {
        let Some(state) = self.windows.get_mut(&window) else {
            return false;
        };
        let Some(tab) = state.tabs.iter_mut().find(|t| t.id == tab_id) else {
            return false;
        };
        tab.root.swap_panes(a, b)
    }

    /// Extract one split pane into its own tab in the same window without restarting it.
    /// Merge all panes from `from_tab_id` into `target_tab_id` as a split along `direction`.
    /// Removes `from_tab_id` and focuses its previously focused pane inside `target_tab_id`.
    pub fn merge_tab_as_split(
        &mut self,
        window: WindowId,
        from_tab_id: TabId,
        target_tab_id: TabId,
        direction: SplitDirection,
        insert_before: bool,
    ) -> bool {
        if from_tab_id == target_tab_id {
            return false;
        }
        let from_pane_ids: Vec<PaneId> = {
            let Some(state) = self.windows.get(&window) else {
                return false;
            };
            let Some(from_tab) = state.tab(from_tab_id) else {
                return false;
            };
            if state.tab(target_tab_id).is_none() {
                return false;
            }
            from_tab.panes().into_iter().map(|p| p.id).collect()
        };
        if self
            .transfers
            .values()
            .any(|t| from_pane_ids.iter().any(|pid| t.pane_ids.contains(pid)))
        {
            return false;
        }
        let Some(state) = self.windows.get_mut(&window) else {
            return false;
        };
        let Some(from_idx) = state.tabs.iter().position(|t| t.id == from_tab_id) else {
            return false;
        };
        let from_tab = state.tabs.remove(from_idx);
        let Some(target_tab) = state.tabs.iter_mut().find(|t| t.id == target_tab_id) else {
            state.tabs.insert(from_idx, from_tab);
            return false;
        };
        target_tab
            .root
            .merge_node(from_tab.root, direction, insert_before);
        target_tab.focused = from_tab.focused;
        state.active_tab = Some(target_tab_id);
        true
    }

    pub fn extract_pane_to_tab(
        &mut self,
        window: WindowId,
        pane_id: PaneId,
    ) -> Result<TabId, TransferError> {
        if !self.windows.contains_key(&window) {
            return Err(TransferError::UnknownWindow(window));
        }
        if self
            .transfers
            .values()
            .any(|t| t.pane_ids.contains(&pane_id))
        {
            return Err(TransferError::AlreadyReserved(pane_id));
        }
        let tab_idx = {
            let state = &self.windows[&window];
            state
                .tabs
                .iter()
                .position(|t| t.root.contains_pane(pane_id))
                .ok_or(TransferError::UnknownPane(pane_id))?
        };
        if self.windows[&window].tabs[tab_idx].pane_count() <= 1 {
            return Err(TransferError::CannotExtractSolePane(pane_id));
        }
        let new_tab_id = self.ids.tab();
        let state = self.windows.get_mut(&window).unwrap();
        let extracted = match state.tabs[tab_idx].root.remove_pane(pane_id) {
            RemoveOutcome::Removed(pane) => pane,
            _ => return Err(TransferError::UnknownPane(pane_id)),
        };
        if state.tabs[tab_idx].focused == pane_id {
            state.tabs[tab_idx].focused = state.tabs[tab_idx].root.first_pane().id;
        }
        state
            .tabs
            .insert(tab_idx + 1, TabState::new(new_tab_id, extracted));
        state.active_tab = Some(new_tab_id);
        Ok(new_tab_id)
    }

    /// Collapse `tab_id` to a single pane (`keep`), cancelling pending transfers on
    /// removed siblings and returning all removed panes for cleanup.
    pub fn unsplit_tab(
        &mut self,
        window: WindowId,
        tab_id: TabId,
        keep: PaneId,
    ) -> Option<Vec<Pane>> {
        let removed_ids: Vec<PaneId> = {
            let state = self.windows.get(&window)?;
            let tab = state.tab(tab_id)?;
            if !tab.root.contains_pane(keep) {
                return None;
            }
            tab.panes()
                .into_iter()
                .filter(|p| p.id != keep)
                .map(|p| p.id)
                .collect()
        };
        self.cancel_transfers_for_panes(window, &removed_ids);
        let state = self.windows.get_mut(&window)?;
        let tab = state.tabs.iter_mut().find(|t| t.id == tab_id)?;
        let removed = tab.root.unsplit_keep(keep)?;
        tab.focused = keep;
        Some(removed)
    }

    /// Remove a single pane from whichever tab owns it. If it was the last pane
    /// in its tab, removes the tab and selects an adjacent tab.
    pub fn remove_pane(&mut self, window: WindowId, pane: PaneId) -> Option<Pane> {
        self.cancel_transfers_for_panes(window, &[pane]);
        let state = self.windows.get_mut(&window)?;
        let tab_idx = state.tabs.iter().position(|t| t.root.contains_pane(pane))?;
        match state.tabs[tab_idx].root.remove_pane(pane) {
            RemoveOutcome::Removed(removed) => {
                if state.tabs[tab_idx].focused == pane {
                    state.tabs[tab_idx].focused = state.tabs[tab_idx].root.first_pane().id;
                }
                Some(removed)
            }
            RemoveOutcome::LastPane(removed) => {
                let removed_tab = state.tabs.remove(tab_idx);
                if state.active_tab == Some(removed_tab.id) {
                    state.active_tab = state
                        .tabs
                        .get(tab_idx)
                        .or_else(|| state.tabs.last())
                        .map(|t| t.id);
                }
                Some(removed)
            }
            RemoveOutcome::NotFound => None,
        }
    }

    /// Atomically replace all tabs in `window` with a staged set of tabs (may be empty).
    ///
    /// Cancels any pending transfers originating from `window` and returns all previously
    /// owned panes for caller cleanup. Rejects duplicate resources or malformed split trees
    /// without mutating `window`.
    pub fn replace_window_tabs(
        &mut self,
        window: WindowId,
        tabs: Vec<TabState>,
        active_tab: Option<TabId>,
    ) -> Result<Vec<Pane>, TransferError> {
        if !self.windows.contains_key(&window) {
            return Err(TransferError::UnknownWindow(window));
        }
        let mut seen_tabs = BTreeSet::new();
        let mut seen_panes = BTreeSet::new();
        let mut seen_sessions = BTreeSet::new();
        let mut seen_docs = BTreeSet::new();
        for tab in &tabs {
            if !seen_tabs.insert(tab.id) || tab.root.check_invariants().is_err() {
                return Err(TransferError::DuplicateResource);
            }
            if !tab.root.contains_pane(tab.focused) {
                return Err(TransferError::UnknownPane(tab.focused));
            }
            for pane in tab.panes() {
                if !seen_panes.insert(pane.id) {
                    return Err(TransferError::DuplicateResource);
                }
                match pane.kind {
                    PaneKind::Terminal(s) => {
                        if !seen_sessions.insert(s)
                            || self.owner_of_session(s).is_some_and(|w| w != window)
                        {
                            return Err(TransferError::DuplicateResource);
                        }
                    }
                    PaneKind::Editor(d) => {
                        if !seen_docs.insert(d)
                            || self.owner_of_document(d).is_some_and(|w| w != window)
                        {
                            return Err(TransferError::DuplicateResource);
                        }
                    }
                }
            }
        }

        let old_pane_ids: Vec<PaneId> = self.windows[&window]
            .all_panes()
            .into_iter()
            .map(|p| p.id)
            .collect();
        self.cancel_transfers_for_panes(window, &old_pane_ids);

        let resolved_active = if tabs.is_empty() {
            None
        } else {
            active_tab
                .filter(|id| tabs.iter().any(|t| t.id == *id))
                .or_else(|| tabs.first().map(|t| t.id))
        };

        let state = self.windows.get_mut(&window).unwrap();
        let old_tabs = std::mem::replace(&mut state.tabs, tabs);
        state.active_tab = resolved_active;
        Ok(old_tabs.into_iter().flat_map(|t| t.panes()).collect())
    }

    /// Close an entire tab, cancelling pending transfers on its panes and returning
    /// all removed panes for session/document cleanup.
    pub fn close_tab(&mut self, window: WindowId, tab_id: TabId) -> Option<Vec<Pane>> {
        let pane_ids: Vec<PaneId> = {
            let state = self.windows.get(&window)?;
            let tab = state.tab(tab_id)?;
            tab.panes().into_iter().map(|p| p.id).collect()
        };
        self.cancel_transfers_for_panes(window, &pane_ids);
        let state = self.windows.get_mut(&window)?;
        let idx = state.tabs.iter().position(|t| t.id == tab_id)?;
        let removed = state.tabs.remove(idx);
        if state.active_tab == Some(tab_id) {
            state.active_tab = state
                .tabs
                .get(idx)
                .or_else(|| state.tabs.last())
                .map(|t| t.id);
        }
        Some(removed.panes())
    }

    fn cancel_transfers_for_panes(&mut self, window: WindowId, pane_ids: &[PaneId]) {
        if pane_ids.is_empty() {
            return;
        }
        let matching: Vec<TransferId> = self
            .transfers
            .values()
            .filter(|t| t.source == window && t.pane_ids.iter().any(|pid| pane_ids.contains(pid)))
            .map(|t| t.id)
            .collect();
        for id in matching {
            let _ = self.cancel_transfer(id);
        }
    }

    pub fn owner_of_session(&self, session: SessionId) -> Option<WindowId> {
        self.windows
            .values()
            .find(|w| w.has_session(session))
            .map(|w| w.id)
    }

    pub fn owner_of_document(&self, document: DocumentId) -> Option<WindowId> {
        self.windows
            .values()
            .find(|w| w.has_document(document))
            .map(|w| w.id)
    }

    pub fn is_session_owner(&self, window: WindowId, session: SessionId) -> bool {
        self.owner_of_session(session) == Some(window)
    }

    pub fn is_document_owner(&self, window: WindowId, document: DocumentId) -> bool {
        self.owner_of_document(document) == Some(window)
    }

    /// Return all sessions currently visible in any window's active tab.
    pub fn foreground_sessions(&self) -> BTreeSet<SessionId> {
        let mut fg = BTreeSet::new();
        for win in self.windows.values() {
            if let Some(tab) = win.active_tab() {
                for pane in tab.panes() {
                    if let PaneKind::Terminal(sid) = pane.kind {
                        fg.insert(sid);
                    }
                }
            }
        }
        fg
    }

    /// Phase 1: reserve pane(s)/tab(s) for transfer without detaching them from source.
    pub fn reserve_transfer(
        &mut self,
        source: WindowId,
        scope: TransferScope,
    ) -> Result<TransferId, TransferError> {
        let state = self
            .windows
            .get(&source)
            .ok_or(TransferError::UnknownWindow(source))?;
        let pane_ids: Vec<PaneId> = match scope {
            TransferScope::Pane(pane) => {
                if state.pane(pane).is_some() {
                    vec![pane]
                } else {
                    return Err(TransferError::UnknownPane(pane));
                }
            }
            TransferScope::Tab(tab_id) => {
                let tab = state.tab(tab_id).ok_or(TransferError::UnknownTab(tab_id))?;
                tab.panes().into_iter().map(|p| p.id).collect()
            }
            TransferScope::AllPanes => {
                let all: Vec<PaneId> = state.all_panes().into_iter().map(|p| p.id).collect();
                if all.is_empty() {
                    return Err(TransferError::EmptySource(source));
                }
                all
            }
        };
        for &pane in &pane_ids {
            if self.transfers.values().any(|t| t.pane_ids.contains(&pane)) {
                return Err(TransferError::AlreadyReserved(pane));
            }
        }
        let id = self.ids.transfer();
        let previous_tab = state.active_tab;
        let previous_focus = state.focused_pane().map(|p| p.id);
        self.transfers.insert(
            id,
            PendingTransfer {
                id,
                source,
                destination: None,
                scope,
                pane_ids,
                previous_tab,
                previous_focus,
            },
        );
        Ok(id)
    }

    /// Phase 1b: bind the opened destination window once it is ready.
    pub fn bind_transfer_destination(
        &mut self,
        transfer: TransferId,
        destination: WindowId,
    ) -> Result<(), TransferError> {
        if !self.windows.contains_key(&destination) {
            return Err(TransferError::UnknownWindow(destination));
        }
        let entry = self
            .transfers
            .get_mut(&transfer)
            .ok_or(TransferError::UnknownTransfer(transfer))?;
        if entry.source == destination {
            return Err(TransferError::SameWindow(destination));
        }
        if entry.destination.is_some() {
            return Err(TransferError::DestinationAlreadyBound(transfer));
        }
        entry.destination = Some(destination);
        Ok(())
    }

    /// Phase 2a: atomically move ownership of reserved panes/tabs to the ready destination.
    pub fn commit_transfer(
        &mut self,
        transfer: TransferId,
    ) -> Result<CommittedTransfer, TransferError> {
        let pending = self
            .transfers
            .get(&transfer)
            .ok_or(TransferError::UnknownTransfer(transfer))?;
        let destination = pending
            .destination
            .ok_or(TransferError::DestinationNotReady(transfer))?;
        if !self.windows.contains_key(&pending.source) {
            return Err(TransferError::UnknownWindow(pending.source));
        }
        if !self.windows.contains_key(&destination) {
            return Err(TransferError::UnknownWindow(destination));
        }
        let pending = self.transfers.remove(&transfer).unwrap();

        let (moved_tabs, moved_panes, source_empty) = match pending.scope {
            TransferScope::Pane(pane_id) => {
                let source_state = self.windows.get_mut(&pending.source).unwrap();
                let tab_idx = source_state
                    .tabs
                    .iter()
                    .position(|t| t.root.contains_pane(pane_id))
                    .ok_or(TransferError::UnknownPane(pane_id))?;
                let extracted = match source_state.tabs[tab_idx].root.remove_pane(pane_id) {
                    RemoveOutcome::Removed(pane) => {
                        if source_state.tabs[tab_idx].focused == pane_id {
                            source_state.tabs[tab_idx].focused =
                                source_state.tabs[tab_idx].root.first_pane().id;
                        }
                        pane
                    }
                    RemoveOutcome::LastPane(pane) => {
                        let old_tab = source_state.tabs.remove(tab_idx);
                        if source_state.active_tab == Some(old_tab.id) {
                            source_state.active_tab = source_state
                                .tabs
                                .get(tab_idx)
                                .or_else(|| source_state.tabs.last())
                                .map(|t| t.id);
                        }
                        pane
                    }
                    RemoveOutcome::NotFound => return Err(TransferError::UnknownPane(pane_id)),
                };
                let empty = source_state.tabs.is_empty();
                let new_tab = TabState::new(self.ids.tab(), extracted);
                (vec![new_tab], vec![extracted], empty)
            }
            TransferScope::Tab(tab_id) => {
                let source_state = self.windows.get_mut(&pending.source).unwrap();
                let idx = source_state
                    .tabs
                    .iter()
                    .position(|t| t.id == tab_id)
                    .ok_or(TransferError::UnknownTab(tab_id))?;
                let tab = source_state.tabs.remove(idx);
                if source_state.active_tab == Some(tab_id) {
                    source_state.active_tab = source_state
                        .tabs
                        .get(idx)
                        .or_else(|| source_state.tabs.last())
                        .map(|t| t.id);
                }
                let empty = source_state.tabs.is_empty();
                let panes = tab.panes();
                (vec![tab], panes, empty)
            }
            TransferScope::AllPanes => {
                let source_state = self.windows.get_mut(&pending.source).unwrap();
                let tabs = std::mem::take(&mut source_state.tabs);
                source_state.active_tab = None;
                let panes: Vec<Pane> = tabs.iter().flat_map(TabState::panes).collect();
                (tabs, panes, true)
            }
        };

        let dest_state = self.windows.get_mut(&destination).unwrap();
        let preferred_tab = pending
            .previous_tab
            .filter(|tid| moved_tabs.iter().any(|t| t.id == *tid))
            .or_else(|| moved_tabs.last().map(|t| t.id));
        dest_state.tabs.extend(moved_tabs);
        if let Some(tid) = preferred_tab {
            dest_state.active_tab = Some(tid);
        }

        Ok(CommittedTransfer {
            id: transfer,
            source: pending.source,
            destination,
            moved: moved_panes,
            source_empty,
        })
    }

    /// Phase 2b: cancel a pending transfer and restore source tab/focus without data loss.
    pub fn cancel_transfer(
        &mut self,
        transfer: TransferId,
    ) -> Result<CancelledTransfer, TransferError> {
        let pending = self
            .transfers
            .remove(&transfer)
            .ok_or(TransferError::UnknownTransfer(transfer))?;
        let mut restored_tab = None;
        let mut restored_focus = None;
        if let Some(source) = self.windows.get_mut(&pending.source) {
            if let Some(prev_tab) = pending.previous_tab
                && source.tabs.iter().any(|t| t.id == prev_tab)
            {
                source.active_tab = Some(prev_tab);
                restored_tab = Some(prev_tab);
            } else {
                restored_tab = source.active_tab;
            }
            if let Some(prev_focus) = pending.previous_focus {
                for tab in &mut source.tabs {
                    if tab.root.contains_pane(prev_focus) {
                        tab.focused = prev_focus;
                        restored_focus = Some(prev_focus);
                        break;
                    }
                }
            } else {
                restored_focus = source.focused_pane().map(|p| p.id);
            }
        }
        Ok(CancelledTransfer {
            id: transfer,
            source: pending.source,
            destination: pending.destination,
            restored_tab,
            restored_focus,
        })
    }

    /// Close a window, automatically cancelling any transfer involving it and
    /// reporting resources that are no longer owned by any window.
    pub fn close_window(&mut self, window: WindowId) -> WindowCloseEffect {
        let affected: Vec<TransferId> = self
            .transfers
            .values()
            .filter(|t| t.source == window || t.destination == Some(window))
            .map(|t| t.id)
            .collect();
        let mut cancelled_transfers = Vec::with_capacity(affected.len());
        for id in affected {
            if let Ok(cancelled) = self.cancel_transfer(id) {
                cancelled_transfers.push(cancelled);
            }
        }
        let mut orphaned_sessions = Vec::new();
        let mut orphaned_documents = Vec::new();
        if let Some(removed) = self.windows.remove(&window) {
            for pane in removed.all_panes() {
                match pane.kind {
                    PaneKind::Terminal(s) => orphaned_sessions.push(s),
                    PaneKind::Editor(d) => orphaned_documents.push(d),
                }
            }
        }
        WindowCloseEffect {
            cancelled_transfers,
            orphaned_sessions,
            orphaned_documents,
        }
    }

    /// Validate all structural, focus, and single-owner invariants across all windows.
    pub fn check_invariants(&self) -> Result<(), String> {
        let mut sessions = BTreeSet::new();
        let mut docs = BTreeSet::new();
        let mut panes = BTreeSet::new();
        let mut tabs = BTreeSet::new();
        for win in self.windows.values() {
            if win.tabs.is_empty() {
                if win.active_tab.is_some() {
                    return Err(format!("empty window {} has active_tab", win.id));
                }
            } else {
                let Some(active) = win.active_tab else {
                    return Err(format!("non-empty window {} missing active_tab", win.id));
                };
                if !win.tabs.iter().any(|t| t.id == active) {
                    return Err(format!("window {} active_tab {} missing", win.id, active));
                }
            }
            for tab in &win.tabs {
                if !tabs.insert(tab.id) {
                    return Err(format!("duplicate tab {}", tab.id));
                }
                tab.root.check_invariants()?;
                if !tab.root.contains_pane(tab.focused) {
                    return Err(format!(
                        "tab {} focused pane {} missing",
                        tab.id, tab.focused
                    ));
                }
                for pane in tab.panes() {
                    if !panes.insert(pane.id) {
                        return Err(format!("duplicate pane {}", pane.id));
                    }
                    match pane.kind {
                        PaneKind::Terminal(s) => {
                            if !sessions.insert(s) {
                                return Err(format!("duplicate session {s}"));
                            }
                        }
                        PaneKind::Editor(d) => {
                            if !docs.insert(d) {
                                return Err(format!("duplicate document {d}"));
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commit_moves_mixed_panes_atomically_and_rejects_old_owner() {
        let mut ws = Workspace::new();
        let w1 = ws.open_window();
        let s1 = ws.next_session_id();
        let d1 = ws.next_document_id();
        let p_term = ws.attach_pane(w1, PaneKind::Terminal(s1)).unwrap();
        let p_edit = ws.attach_pane(w1, PaneKind::Editor(d1)).unwrap();
        assert!(ws.focus_pane(w1, p_edit));

        let xfer = ws.reserve_transfer(w1, TransferScope::AllPanes).unwrap();
        assert!(ws.is_session_owner(w1, s1));
        assert!(ws.is_document_owner(w1, d1));
        assert_eq!(
            ws.reserve_transfer(w1, TransferScope::Pane(p_term)),
            Err(TransferError::AlreadyReserved(p_term))
        );
        assert_eq!(
            ws.commit_transfer(xfer),
            Err(TransferError::DestinationNotReady(xfer))
        );

        let w2 = ws.open_window();
        ws.bind_transfer_destination(xfer, w2).unwrap();
        let committed = ws.commit_transfer(xfer).unwrap();
        assert!(committed.source_empty);
        assert_eq!(committed.moved.len(), 2);

        assert!(!ws.is_session_owner(w1, s1));
        assert!(!ws.is_document_owner(w1, d1));
        assert!(ws.is_session_owner(w2, s1));
        assert!(ws.is_document_owner(w2, d1));
        assert_eq!(ws.window(w2).unwrap().focused_pane().unwrap().id, p_edit);
        ws.check_invariants().unwrap();
    }

    #[test]
    fn closing_destination_before_commit_cancels_and_restores_source() {
        let mut ws = Workspace::new();
        let w1 = ws.open_window();
        let s1 = ws.next_session_id();
        let d1 = ws.next_document_id();
        let p_term = ws.attach_pane(w1, PaneKind::Terminal(s1)).unwrap();
        let p_edit = ws.attach_pane(w1, PaneKind::Editor(d1)).unwrap();
        assert!(ws.focus_pane(w1, p_edit));

        let xfer = ws
            .reserve_transfer(w1, TransferScope::Pane(p_edit))
            .unwrap();
        let w2 = ws.open_window();
        ws.bind_transfer_destination(xfer, w2).unwrap();

        assert!(ws.focus_pane(w1, p_term));
        let effect = ws.close_window(w2);
        assert_eq!(effect.cancelled_transfers.len(), 1);
        assert_eq!(effect.cancelled_transfers[0].id, xfer);
        assert_eq!(effect.cancelled_transfers[0].restored_focus, Some(p_edit));
        assert!(effect.orphaned_sessions.is_empty());
        assert!(effect.orphaned_documents.is_empty());

        assert!(ws.is_session_owner(w1, s1));
        assert!(ws.is_document_owner(w1, d1));
        assert_eq!(ws.window(w1).unwrap().all_panes().len(), 2);
        assert_eq!(ws.window(w1).unwrap().focused_pane().unwrap().id, p_edit);

        let retry = ws
            .reserve_transfer(w1, TransferScope::Pane(p_edit))
            .unwrap();
        let w3 = ws.open_window();
        ws.bind_transfer_destination(retry, w3).unwrap();
        let committed = ws.commit_transfer(retry).unwrap();
        assert!(!committed.source_empty);
        assert!(ws.is_session_owner(w1, s1));
        assert!(ws.is_document_owner(w3, d1));
        ws.check_invariants().unwrap();
    }

    #[test]
    fn duplicate_resource_attachment_is_rejected() {
        let mut ws = Workspace::new();
        let w1 = ws.open_window();
        let w2 = ws.open_window();
        let s1 = ws.next_session_id();
        ws.attach_pane(w1, PaneKind::Terminal(s1)).unwrap();
        assert_eq!(
            ws.attach_pane(w2, PaneKind::Terminal(s1)),
            Err(TransferError::DuplicateResource)
        );
    }

    #[test]
    fn nested_splits_resize_reset_extract_unsplit_and_tab_reorder() {
        let mut ws = Workspace::new();
        let w1 = ws.open_window();
        let s1 = ws.next_session_id();
        let (t1, p1) = ws.open_tab(w1, PaneKind::Terminal(s1)).unwrap();
        let s2 = ws.next_session_id();
        let p2 = ws
            .split_pane(w1, p1, SplitDirection::Horizontal, PaneKind::Terminal(s2))
            .unwrap();
        let d1 = ws.next_document_id();
        let p3 = ws
            .split_pane(w1, p2, SplitDirection::Vertical, PaneKind::Editor(d1))
            .unwrap();

        // Resize root horizontal divider, then double-click reset to 0.5/0.5.
        assert!(ws.resize_divider(w1, t1, &[], 0, 0.2));
        if let SplitNode::Branch { sizes, .. } = &ws.window(w1).unwrap().tab(t1).unwrap().root {
            assert!((sizes[0] - 0.7).abs() < 1e-3);
            assert!((sizes[1] - 0.3).abs() < 1e-3);
        } else {
            panic!("expected branch");
        }
        assert!(ws.reset_divider(w1, t1, &[]));
        if let SplitNode::Branch { sizes, .. } = &ws.window(w1).unwrap().tab(t1).unwrap().root {
            assert!((sizes[0] - 0.5).abs() < 1e-3);
        }

        // Extract editor pane p3 into its own tab (preserves DocumentId, no restart).
        let t2 = ws.extract_pane_to_tab(w1, p3).unwrap();
        assert_eq!(ws.window(w1).unwrap().tabs.len(), 2);
        assert_eq!(ws.window(w1).unwrap().active_tab, Some(t2));
        assert!(ws.is_document_owner(w1, d1));

        // Reorder tabs & switch next/prev.
        assert!(ws.reorder_tab(w1, t2, 0));
        assert_eq!(ws.window(w1).unwrap().tabs[0].id, t2);
        assert_eq!(ws.next_tab(w1), Some(t1));
        assert_eq!(ws.prev_tab(w1), Some(t2));

        // Unsplit t1 keeping p1 returns p2.
        let removed = ws.unsplit_tab(w1, t1, p1).unwrap();
        assert_eq!(removed.len(), 1);
        assert_eq!(removed[0].id, p2);
        assert_eq!(ws.owner_of_session(s2), None);
        ws.check_invariants().unwrap();
    }

    #[test]
    fn random_split_tab_and_transfer_sequences_preserve_invariants() {
        let mut ws = Workspace::new();
        let w1 = ws.open_window();
        let s0 = ws.next_session_id();
        ws.open_tab(w1, PaneKind::Terminal(s0)).unwrap();

        let mut seed = 0x5eed_cafe_u64;
        let mut next_u64 = || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            seed
        };

        for _ in 0..300 {
            let win_ids = ws.window_ids();
            let win = win_ids[(next_u64() as usize) % win_ids.len()];
            let op = next_u64() % 9;
            match op {
                0 => {
                    // Open new tab (terminal or editor)
                    let kind = if next_u64() % 2 == 0 {
                        PaneKind::Terminal(ws.next_session_id())
                    } else {
                        PaneKind::Editor(ws.next_document_id())
                    };
                    let _ = ws.open_tab(win, kind);
                }
                1 | 2 => {
                    // Nested H or V split on focused pane
                    if let Some(pane) = ws.window(win).and_then(WindowState::focused_pane) {
                        let dir = if op == 1 {
                            SplitDirection::Horizontal
                        } else {
                            SplitDirection::Vertical
                        };
                        let kind = if next_u64() % 2 == 0 {
                            PaneKind::Terminal(ws.next_session_id())
                        } else {
                            PaneKind::Editor(ws.next_document_id())
                        };
                        let _ = ws.split_pane(win, pane.id, dir, kind);
                    }
                }
                3 => {
                    // Resize or reset root divider
                    if let Some(tab_id) = ws.window(win).and_then(|w| w.active_tab) {
                        if next_u64() % 3 == 0 {
                            ws.reset_divider(win, tab_id, &[]);
                        } else {
                            let delta = ((next_u64() % 40) as f32 - 20.0) / 100.0;
                            ws.resize_divider(win, tab_id, &[], 0, delta);
                        }
                    }
                }
                4 => {
                    ws.cycle_focus(win);
                }
                5 => {
                    // Extract pane to tab
                    if let Some(pane) = ws.window(win).and_then(WindowState::focused_pane) {
                        let _ = ws.extract_pane_to_tab(win, pane.id);
                    }
                }
                6 => {
                    // Switch or reorder tabs
                    if next_u64() % 2 == 0 {
                        ws.next_tab(win);
                    } else if let Some(tid) = ws.window(win).and_then(|w| w.active_tab) {
                        let idx = (next_u64() as usize) % 4;
                        ws.reorder_tab(win, tid, idx);
                    }
                }
                7 => {
                    // Transfer active tab to another window (or cancel)
                    if let Some(tid) = ws.window(win).and_then(|w| w.active_tab)
                        && ws.window(win).unwrap().tabs.len() > 1
                        && let Ok(xfer) = ws.reserve_transfer(win, TransferScope::Tab(tid))
                    {
                        let dst = ws.open_window();
                        ws.bind_transfer_destination(xfer, dst).unwrap();
                        if next_u64() % 2 == 0 {
                            let _ = ws.commit_transfer(xfer);
                        } else {
                            let _ = ws.cancel_transfer(xfer);
                            ws.close_window(dst);
                        }
                    }
                }
                _ => {
                    // Remove a pane when there are multiple panes across the workspace
                    let total_panes: usize = ws
                        .window_ids()
                        .into_iter()
                        .filter_map(|id| ws.window(id))
                        .map(|w| w.all_panes().len())
                        .sum();
                    if total_panes > 2
                        && let Some(pane) = ws.window(win).and_then(WindowState::focused_pane)
                    {
                        ws.remove_pane(win, pane.id);
                        if ws.window(win).is_some_and(|w| w.tabs.is_empty())
                            && ws.window_count() > 1
                        {
                            ws.close_window(win);
                        }
                    }
                }
            }
            ws.check_invariants().unwrap();
        }
    }

    #[test]
    fn replace_window_tabs_swaps_atomically_and_supports_empty_workspace() {
        let mut ws = Workspace::new();
        let w1 = ws.open_window();
        let s1 = ws.next_session_id();
        ws.open_tab(w1, PaneKind::Terminal(s1)).unwrap();

        let s2 = ws.next_session_id();
        let d1 = ws.next_document_id();
        let p2 = Pane {
            id: ws.next_pane_id(),
            kind: PaneKind::Terminal(s2),
        };
        let p3 = Pane {
            id: ws.next_pane_id(),
            kind: PaneKind::Editor(d1),
        };
        let tree = SplitNode::Branch {
            direction: SplitDirection::Horizontal,
            children: vec![SplitNode::leaf(p2), SplitNode::leaf(p3)],
            sizes: vec![0.4, 0.6],
        };
        let t_new = ws.next_tab_id();
        let tab = TabState::from_parts(t_new, Some("restored".into()), tree, p3.id);

        let old = ws.replace_window_tabs(w1, vec![tab], Some(t_new)).unwrap();
        assert_eq!(old.len(), 1);
        assert_eq!(old[0].kind, PaneKind::Terminal(s1));
        assert_eq!(ws.owner_of_session(s1), None);
        assert_eq!(ws.owner_of_session(s2), Some(w1));
        assert_eq!(ws.owner_of_document(d1), Some(w1));
        assert_eq!(ws.window(w1).unwrap().focused_pane().unwrap().id, p3.id);
        ws.check_invariants().unwrap();

        // Replacing with an intentionally empty tab list clears active_tab cleanly.
        let removed = ws.replace_window_tabs(w1, Vec::new(), None).unwrap();
        assert_eq!(removed.len(), 2);
        assert!(ws.window(w1).unwrap().tabs.is_empty());
        assert_eq!(ws.window(w1).unwrap().active_tab, None);
        ws.check_invariants().unwrap();
    }
}
