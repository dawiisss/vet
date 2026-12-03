import { create } from "zustand";
import { leafNode, browserLeafNode, collectTerminalIds } from "./splitTree";
import type { SplitNode } from "./splitTree";
import {
  retrySessionRestoreAction,
  initializeTabsAction,
  loadProfileStateAction,
  onReattachTabAction,
  pollTabLabelsAction,
  newTabAction,
  newBrowserTabAction,
  closeTabAction,
  renameTabAction,
  updateBrowserUrlAction,
  handleRunScriptAction,
  handleInjectSnippetAction,
  reorderTabsAction,
} from "./actions/tabActions";
import {
  splitTabAction,
  unsplitTabAction,
  closeSplitAction,
  extractToTabAction,
  navigateSplitAction,
  onResizeAction,
  onFocusSplitAction,
  mergeTabAsSplitAction,
  openEditorInSplitAction,
  openEditorInNewTabAction,
} from "./actions/splitActions";
import { detachTabAction, reattachMeAction } from "./actions/windowActions";
import { useConfigStore } from "../settings/useConfigStore";
import { destroyTerminalCache } from "./hooks/useTerminal";
import { hasPendingTabOperation, isWorkspaceLocked } from "./tabLifecycle";

export interface TabState {
  id: string;
  label: string;
  root: SplitNode;
  focusedPath: number[];
}

export type DropZone = "none" | "right" | "bottom" | "outside";

export interface DragState {
  tabId: string;
  zone: DropZone;
}

export interface TabStore {
  tabs: TabState[];
  tabsReady: boolean;
  sessionRecoveryError: string | null;
  activeTabId: string | null;
  isDetached: boolean;
  detachedTabId: string | null;
  detachedTerminalIds: string[];
  dragState: DragState | null;
  tabActivationOrder: string[];
  hibernatedTabIds: string[];
  error: string | null;
  nextTabId: number;
  tabCounter: number;

  // Basic helpers accessible inside actions
  generateTabId: () => string;
  newTabState: (tabId: string, terminalId: string, label?: string) => TabState;
  newBrowserTabState: (tabId: string, browserId: string, label?: string) => TabState;
  newEditorTabState: (tabId: string, editorId: string, filePath: string, sshHostId: string | null, label?: string, editorOptions?: EditorOpenOptions) => TabState;
  getTabCounter: () => number;

  // UI state setters
  setDragState: (
    dragState:
      | DragState
      | null
      | ((prev: DragState | null) => DragState | null),
  ) => void;
  setActiveTabId: (id: string | null) => void;
  setTabs: (tabs: TabState[] | ((prev: TabState[]) => TabState[])) => void;

  // Logical Actions
  initializeTabs: () => Promise<void>;
  retrySessionRestore: () => Promise<void>;
  useCurrentWorkspace: () => void;
  loadProfileState: (state: unknown) => Promise<boolean>;
  onReattachTab: () => () => void;
  pollTabLabels: () => () => void;
  newTab: (profileId?: string, sshHostId?: string) => Promise<void>;
  newBrowserTab: (url?: string) => void;
  closeTab: (tabId: string) => void;
  selectTab: (id: string) => void;
  detachTab: (tabId: string) => Promise<void>;
  reattachMe: () => Promise<void>;
  mergeTabAsSplit: (
    fromTabId: string,
    direction: "horizontal" | "vertical",
  ) => void;
  splitTab: (
    direction: "horizontal" | "vertical",
    targetTabId?: string,
    targetPath?: number[],
  ) => Promise<void>;
  unsplitTab: () => void;
  closeSplit: (tabId: string, terminalId: string) => void;
  extractToTab: (tabId: string, path: number[]) => Promise<void>;
  navigateSplit: (delta: number) => void;
  onResize: (tabId: string, path: number[], newSizes: number[]) => void;
  onFocusSplit: (tabId: string, path: number[]) => void;
  renameTab: (tabId: string, newLabel: string) => void;
  updateBrowserUrl: (browserId: string, url: string) => void;
  openEditorInSplit: (filePath: string, sshHostId: string | null, editorOptions?: EditorOpenOptions) => void;
  openEditorInNewTab: (filePath: string, sshHostId: string | null, editorOptions?: EditorOpenOptions) => void;
  handleRunScript: (cmd: string, cwd: string) => Promise<void>;
  handleInjectSnippet: (snippet: string) => void;
  reorderTabs: (draggedTabId: string, targetTabId: string) => void;
}

export type TabStoreSet = (
  partial: Partial<TabStore> | ((state: TabStore) => Partial<TabStore> | TabStore),
) => void;
export type TabStoreGet = () => TabStore;

export const useTabStore = create<TabStore>((commit, get) => {
  // Commit tab membership, selection and hibernation together for every layout action.
  const set: TabStoreSet = (update) => {
    const previous = get();
    const change = typeof update === "function" ? update(previous) : update;
    const tabs = change.tabs ?? previous.tabs;
    if (change === previous) return;
    const layoutChanged = tabs !== previous.tabs && (tabs.length !== previous.tabs.length ||
      tabs.some((tab, i) => tab.id !== previous.tabs[i]?.id || tab.root !== previous.tabs[i]?.root));
    if (change.activeTabId === undefined && !layoutChanged) {
      commit(change);
      return;
    }
    const activeId = change.activeTabId === undefined ? previous.activeTabId : change.activeTabId;
    const terminals = new Map(tabs.map((tab) => [tab.id, collectTerminalIds(tab.root)]));
    const order = [...new Set([activeId, ...(change.tabActivationOrder ?? previous.tabActivationOrder), ...terminals.keys()])]
      .filter((id): id is string => id !== null && terminals.has(id));
    const sleeping = new Set((change.hibernatedTabIds ?? previous.hibernatedTabIds)
      .filter((id) => id !== activeId && terminals.get(id)?.length));
    const limit = useConfigStore.getState().config.maxActiveTerminals ?? 4;
    let awake = 0;
    for (const id of order) {
      const termIds = terminals.get(id)!;
      if (!termIds.length || sleeping.has(id)) continue;
      awake++;
      if (limit > 0 && awake > limit) {
        sleeping.add(id);
        termIds.forEach(destroyTerminalCache);
      }
    }
    commit({ ...change, tabActivationOrder: order, hibernatedTabIds: [...sleeping] });
    const foreground = activeId ? terminals.get(activeId) ?? [] : [];
    const oldTab = previous.tabs.find((tab) => tab.id === previous.activeTabId);
    const oldForeground = oldTab ? collectTerminalIds(oldTab.root) : [];
    if (activeId !== previous.activeTabId || foreground.length !== oldForeground.length ||
        foreground.some((id, index) => id !== oldForeground[index])) {
      void window.terminalApi?.setForeground(foreground).catch((error: unknown) =>
        console.error("Failed to set foreground terminals:", error));
    }
  };
  const initializedRef = { current: false };

  return {
    tabs: [],
    tabsReady: false,
    sessionRecoveryError: null,
    activeTabId: null,
    isDetached: false,
    detachedTabId: null,
    detachedTerminalIds: [],
    dragState: null,
    tabActivationOrder: [],
    hibernatedTabIds: [],
    error: null,
    nextTabId: 1,
    tabCounter: 1,

    // Helper implementations
    generateTabId: () => {
      const { tabs, nextTabId, detachedTabId } = get();
      const used = new Set(tabs.map((tab) => tab.id));
      let number = nextTabId;
      let id: string;
      do {
        id = `tab-${number}`;
        number = number < Number.MAX_SAFE_INTEGER ? number + 1 : 1;
      } while (used.has(id) || id === detachedTabId);
      set({ nextTabId: number });
      return id;
    },
    newTabState: (tabId: string, terminalId: string, label?: string) => ({
      id: tabId,
      label: label || `shell ${get().getTabCounter()}`,
      root: leafNode(terminalId),
      focusedPath: [],
    }),
    newBrowserTabState: (tabId: string, browserId: string, label?: string) => ({
      id: tabId,
      label: label || "Web Browser",
      root: browserLeafNode(browserId),
      focusedPath: [],
    }),
    newEditorTabState: (tabId: string, editorId: string, filePath: string, sshHostId: string | null, label?: string, editorOptions?: EditorOpenOptions) => ({
      id: tabId,
      label: label || `Edit: ${filePath.split("/").pop() || "Untitled"}`,
      root: {
        editorId,
        filePath,
        sshHostId,
        editorOptions: editorOptions ?? {},
      },
      focusedPath: [],
    }),
    getTabCounter: () => {
      const current = get().tabCounter;
      set({ tabCounter: current + 1 });
      return current;
    },

    setDragState: (dragState) =>
      set((state) => ({
        dragState:
          typeof dragState === "function"
            ? dragState(state.dragState)
            : dragState,
      })),
    setActiveTabId: (activeTabId) => set({ activeTabId }),
    setTabs: (tabs) => {
      if (hasPendingTabOperation()) return;
      set((state) => ({
        tabs: typeof tabs === "function" ? tabs(state.tabs) : tabs,
      }));
    },

    initializeTabs: () => initializeTabsAction(set, get, initializedRef),
    retrySessionRestore: () => retrySessionRestoreAction(set, get),
    useCurrentWorkspace: () => {
      if (get().tabsReady && !isWorkspaceLocked()) set({ sessionRecoveryError: null });
    },
    loadProfileState: (state) => loadProfileStateAction(set, get, state),
    onReattachTab: () => onReattachTabAction(set, get),
    pollTabLabels: () => pollTabLabelsAction(set, get),
    newTab: (profileId, sshHostId) => newTabAction(set, get, profileId, sshHostId),
    newBrowserTab: (url) => newBrowserTabAction(set, get, url),
    closeTab: (tabId) => closeTabAction(set, get, tabId),
    selectTab: (id) => get().setActiveTabId(id),
    detachTab: (tabId) => detachTabAction(set, get, tabId),
    reattachMe: () => reattachMeAction(set, get),
    mergeTabAsSplit: (fromTabId, direction) =>
      mergeTabAsSplitAction(set, get, fromTabId, direction),
    splitTab: (direction, targetTabId, targetPath) =>
      splitTabAction(set, get, direction, targetTabId, targetPath),
    unsplitTab: () => unsplitTabAction(set, get),
    closeSplit: (tabId, terminalId) => closeSplitAction(set, get, tabId, terminalId),
    extractToTab: (tabId, path) => extractToTabAction(set, get, tabId, path),
    navigateSplit: (delta) => navigateSplitAction(set, get, delta),
    onResize: (tabId, path, newSizes) => onResizeAction(set, get, tabId, path, newSizes),
    onFocusSplit: (tabId, path) => onFocusSplitAction(set, get, tabId, path),
    renameTab: (tabId, newLabel) => renameTabAction(set, get, tabId, newLabel),
    updateBrowserUrl: (browserId, url) => updateBrowserUrlAction(set, get, browserId, url),
    openEditorInSplit: (filePath, sshHostId, editorOptions) => openEditorInSplitAction(set, get, filePath, sshHostId, editorOptions),
    openEditorInNewTab: (filePath, sshHostId, editorOptions) => openEditorInNewTabAction(set, get, filePath, sshHostId, editorOptions),
    handleRunScript: (cmd, cwd) => handleRunScriptAction(set, get, cmd, cwd),
    handleInjectSnippet: (snippet) => handleInjectSnippetAction(set, get, snippet),
    reorderTabs: (draggedTabId, targetTabId) => reorderTabsAction(set, get, draggedTabId, targetTabId),
  };
});

export function subscribeToSessionAutosave(): () => void {
  return useTabStore.subscribe((state, previous) => {
    if (!window.terminalApi || !state.tabsReady || state.isDetached || state.sessionRecoveryError !== null) return;
    if (previous.sessionRecoveryError === null &&
        state.tabs === previous.tabs && state.activeTabId === previous.activeTabId) return;
    void window.terminalApi.saveSession({ tabs: state.tabs, activeTabId: state.activeTabId })
      .catch((error: unknown) => console.error("Could not send workspace snapshot:", error));
  });
}
