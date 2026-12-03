/** @jest-environment jsdom */
import { setupMockedApis, resetMockedApis } from "./rendererHelpers";

jest.mock("../renderer/src/features/terminal/hooks/useTerminal", () => ({ destroyTerminalCache: jest.fn() }));

let useTabStore: typeof import("../renderer/src/features/terminal/useTabStore").useTabStore;
let unsubscribe: () => void;

beforeEach(() => {
  jest.resetModules();
  setupMockedApis();
  resetMockedApis();
  const store = require("../renderer/src/features/terminal/useTabStore");
  useTabStore = store.useTabStore;
  unsubscribe = store.subscribeToSessionAutosave();
});

afterEach(() => {
  unsubscribe();
  window.history.replaceState({}, "", "/");
  jest.restoreAllMocks();
});

const savedTabs = [
  { id: "tab-3", label: "Shell", root: { terminalId: "old-pty-1" }, focusedPath: [] },
  { id: "tab-4", label: "Logs", root: { terminalId: "old-pty-2" }, focusedPath: [] },
];

test("failed startup protects the original snapshot until a complete retry", async () => {
  const api = window.terminalApi;
  (api.getSession as jest.Mock).mockResolvedValue({ tabs: savedTabs, activeTabId: "tab-4" });
  (api.create as jest.Mock)
    .mockResolvedValueOnce({ id: "staged" }).mockRejectedValueOnce(new Error("Spawn failed"))
    .mockResolvedValueOnce({ id: "fallback" });
  const store = useTabStore.getState();
  await store.initializeTabs();
  expect(useTabStore.getState()).toMatchObject({ tabsReady: true, sessionRecoveryError: "Spawn failed" });
  expect(api.destroy).toHaveBeenCalledWith("staged");
  expect(useTabStore.getState().tabs.map((tab) => tab.root)).toEqual([{ terminalId: "fallback" }]);
  store.openEditorInNewTab("/temp", null);
  const editor = useTabStore.getState().tabs[1]!.root;
  const { setEditorDocument } = require("../renderer/src/features/workspace/editorDocumentStore");
  setEditorDocument(editor.editorId, editor.filePath, null, { content: "unsaved", isDirty: true });
  const confirm = jest.spyOn(window, "confirm").mockReturnValueOnce(false).mockReturnValueOnce(true);
  await store.retrySessionRestore();
  expect(confirm).toHaveBeenCalledTimes(1);
  expect(api.saveSession).not.toHaveBeenCalled();
  expect(api.destroy).not.toHaveBeenCalledWith("fallback");

  (api.create as jest.Mock).mockResolvedValueOnce({ id: "restored-1" }).mockResolvedValueOnce({ id: "restored-2" });
  await store.retrySessionRestore();
  const state = useTabStore.getState();
  expect(state.sessionRecoveryError).toBeNull();
  expect(state.tabs.map((tab) => tab.id)).toEqual(["tab-3", "tab-4"]);
  expect(api.destroy).toHaveBeenCalledWith("fallback");
  expect(api.saveSession).toHaveBeenCalledTimes(1);
  expect(api.saveSession).toHaveBeenCalledWith({ tabs: state.tabs, activeTabId: "tab-4" });
});

test("autosave resumes on explicit adoption even if the fallback layout hasn't changed", async () => {
  const api = window.terminalApi;
  (api.getSession as jest.Mock).mockRejectedValue(new Error("Read unavailable"));
  const store = useTabStore.getState();
  await store.initializeTabs();
  await store.retrySessionRestore();
  expect(api.saveSession).not.toHaveBeenCalled();
  store.useCurrentWorkspace();
  expect(api.saveSession).toHaveBeenCalledTimes(1);
  const { tabs, activeTabId } = useTabStore.getState();
  expect(api.saveSession).toHaveBeenCalledWith({ tabs, activeTabId });
});

test("a saved empty workspace restores without creating a fallback terminal", async () => {
  (window.terminalApi.getSession as jest.Mock).mockResolvedValueOnce({ tabs: [], activeTabId: null });
  await useTabStore.getState().initializeTabs();
  expect(window.terminalApi.create).not.toHaveBeenCalled();
  expect(useTabStore.getState()).toMatchObject({ tabs: [], tabsReady: true, sessionRecoveryError: null });
});

test.each(["legacy", "transfer"])("a %s detached tab reserves its ID before accepting another tab", async (mode) => {
  const api = window.terminalApi;
  const store = useTabStore.getState();
  window.history.replaceState({}, "", "?detached=tab-1&terminals=detached" + (mode === "transfer" ? "&transfer=receipt" : ""));
  let deliver!: (value: TabTransferState) => void;
  if (mode === "transfer") {
    (api.getTabTransfer as jest.Mock).mockReturnValueOnce(new Promise((resolve) => { deliver = resolve; }));
  }
  const initializing = store.initializeTabs();
  if (mode === "transfer") {
    await store.newTab();
    expect(api.create).not.toHaveBeenCalled();
    deliver({ label: "Detached", root: { terminalId: "detached" }, focusedPath: [], editorDocuments: [] });
  }
  await initializing;
  (api.create as jest.Mock).mockResolvedValueOnce({ id: "second-pty" });
  await store.newTab();
  expect(useTabStore.getState().tabs.map((tab) => tab.id)).toEqual(["tab-1", "tab-2"]);
  store.closeTab("tab-2");
  expect(useTabStore.getState().tabs.map((tab) => tab.root)).toEqual([{ terminalId: "detached" }]);
  expect(api.destroy).toHaveBeenCalledWith("second-pty");
  expect(api.destroy).not.toHaveBeenCalledWith("detached");
});

test("startup and new tabs enforce the configured terminal limit and foreground membership", async () => {
  const { useConfigStore } = require("../renderer/src/features/settings/useConfigStore");
  useConfigStore.setState({ config: { ...useConfigStore.getState().config, maxActiveTerminals: 1 } });
  const api = window.terminalApi;
  (api.getSession as jest.Mock).mockResolvedValueOnce({ tabs: savedTabs, activeTabId: "tab-4" });
  (api.create as jest.Mock).mockResolvedValueOnce({ id: "first" }).mockResolvedValueOnce({ id: "second" })
    .mockResolvedValueOnce({ id: "third" });
  const store = useTabStore.getState();
  await store.initializeTabs();
  expect(useTabStore.getState().hibernatedTabIds).toEqual(["tab-3"]);
  expect(api.setForeground).toHaveBeenLastCalledWith(["second"]);
  store.newBrowserTab();
  expect(useTabStore.getState().hibernatedTabIds).toEqual(["tab-3"]);
  expect(api.setForeground).toHaveBeenLastCalledWith([]);
  await store.newTab();
  expect(useTabStore.getState().hibernatedTabIds).toEqual(["tab-3", "tab-4"]);
  expect(api.setForeground).toHaveBeenLastCalledWith(["third"]);
  store.selectTab("tab-3");
  expect(useTabStore.getState().hibernatedTabIds).not.toContain("tab-3");
  expect(api.setForeground).toHaveBeenLastCalledWith(["first"]);
});
