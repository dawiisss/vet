import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { useConfigStore } from "./features/settings/useConfigStore";
import { useClipboardStore } from "./features/clipboard/useClipboardStore";
import "./styles/global.css";

// Initialize the global configuration store on startup
useConfigStore.getState().initialize();
// Initialize clipboard history from disk
useClipboardStore.getState().initialize();

import { useTabStore, subscribeToSessionAutosave } from "./features/terminal/useTabStore";

subscribeToSessionAutosave();
useConfigStore.subscribe((state, previous) => {
  if (state.config.maxActiveTerminals !== previous.config.maxActiveTerminals) {
    const tabs = useTabStore.getState();
    tabs.setActiveTabId(tabs.activeTabId);
  }
});

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);
