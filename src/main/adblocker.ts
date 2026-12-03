import {
  ElectronBlocker,
  fromElectronDetails,
  fullLists,
  adsAndTrackingLists,
} from "@ghostery/adblocker-electron";
import { session, ipcMain, BrowserWindow, app } from "electron";
import { promises as fs } from "fs";
import { join } from "path";
import { pathToFileURL } from "node:url";
import { parse } from "tldts-experimental";
import { getConfig } from "./config";
import { isTrustedSender } from "./ipc/ipcUtils";

let blocker: ElectronBlocker | null = null;
let adblockerPromise: Promise<void> | null = null;
const blockedCounts = new Map<string, number>();
const lastHostname = new Map<string, string>();
let isAdblockEnabled = true;
let blockedListener: ((request: any) => void) | null = null;
let getMainWindow: () => BrowserWindow | null = () => null;

/** Send an IPC event to the main window without iterating all windows. */
function sendToMainWindow(channel: string, ...args: unknown[]) {
  const win = getMainWindow();
  if (win && !win.isDestroyed()) {
    win.webContents.send(channel, ...args);
  }
}

const BLOCKER_CONFIG = {
  enableHtmlFiltering: true,
  guessRequestTypeFromUrl: true,
};

// Filter lists: fullLists from Ghostery CDN
const EXTENDED_LISTS = fullLists;

function patchScriptletsForYouTube(b: ElectronBlocker) {
  const origInject = b.onInjectCosmeticFilters.bind(b);
  b.onInjectCosmeticFilters = async (event, url, msg) => {
    try {
      const hostname = new URL(url).hostname;
      if (hostname.endsWith("youtube.com") || hostname.endsWith("youtu.be")) {
        const p = parse(url);
        const host = p.hostname || "";
        const domain = p.domain || "";
        const isFirstRun = msg === undefined;
        const { active, styles } = b.getCosmeticsFilters({
          domain,
          hostname: host,
          url,
          classes: msg?.classes,
          hrefs: msg?.hrefs,
          ids: msg?.ids,
          getBaseRules: isFirstRun,
          getInjectionRules: isFirstRun,
          getExtendedRules: false,
          getRulesFromHostname: isFirstRun,
        });
        if (active === false) return;
        if (styles.length > 0) {
          event.sender.insertCSS(styles, { cssOrigin: "user" });
        }
        // Skip scripts for YouTube — they break video playback
        return;
      }
    } catch { /* intentional ignore */ }
    return origInject(event, url, msg);
  };
}

/**
 * Register IPC handlers and event listeners that don't depend on the engine.
 * Call this early so BrowserView can get the preload path before the engine loads.
 */
export function registerAdblockerIpcHandlers(
  mainWindowGetter: () => BrowserWindow | null,
) {
  getMainWindow = mainWindowGetter;
  // Listen for new WebContents creation to reset adblocker count when navigating
  app.on("web-contents-created", (_, wc) => {
    if (wc.getType() === "webview") {
      ensureAdblocker();
      const wcId = String(wc.id);
      wc.on("did-start-navigation", (details) => {
        if (details.isMainFrame) {
          let newHost = "";
          try {
            newHost = new URL(details.url).hostname;
          } catch { /* intentional ignore */ }
          const oldHost = lastHostname.get(wcId) || "";
          if (newHost && newHost !== oldHost) {
            lastHostname.set(wcId, newHost);
            blockedCounts.set(wcId, 0);

            sendToMainWindow("adblocker:blocked-event", {
              webContentsId: wc.id,
              url: details.url,
              count: 0,
            });
          }
        }
      });
      wc.on("destroyed", () => {
        blockedCounts.delete(wcId);
        lastHostname.delete(wcId);
      });
    }
  });

  ipcMain.handle("adblocker:toggle", async (event, enabled: boolean) => {
    if (!isTrustedSender(event)) return false;
    isAdblockEnabled = enabled;
    if (enabled) {
      await enableAdblocker();
    } else {
      disableAdblocker();
    }
    return isAdblockEnabled;
  });

  ipcMain.handle("adblocker:get-stats", (event, webContentsId: number) => {
    if (!isTrustedSender(event)) return 0;
    return blockedCounts.get(String(webContentsId)) || 0;
  });

  ipcMain.handle("adblocker:clear-stats", (event, webContentsId: number) => {
    if (!isTrustedSender(event)) return 0;
    blockedCounts.delete(String(webContentsId));
    return 0;
  });

  ipcMain.handle("adblocker:get-app-preload-path", (event) => {
    if (!isTrustedSender(event)) return "";
    // Dedicated browser-only preload shim — NEVER the full app preload.
    // The full preload exposes terminal/workspace/config/sftp APIs to guest pages.
    return pathToFileURL(join(__dirname, "../preload/browser.js")).href;
  });

  ipcMain.handle("adblocker:get-html-replace-rules", async (_, url: string) => {
    if (
      typeof url !== "string" ||
      url.length === 0 ||
      url.length > 8192 ||
      !/^https?:\/\//i.test(url)
    ) {
      return { pruneKeys: [], replaceRules: [] };
    }
    await ensureAdblocker();
    if (!blocker) return { pruneKeys: [], replaceRules: [] };
    try {
      const request = fromElectronDetails({
        id: 0,
        url,
        resourceType: "xhr",
        referrer: url,
        webContentsId: 0,
      } as any);
      const htmlFilters = blocker.getHtmlFilters(request);
      const pruneKeys: string[] = [];
      const replaceRules: Array<{
        regex: string;
        flags: string;
        replacement: string;
      }> = [];
      for (const filter of htmlFilters) {
        if (Array.isArray(filter) && filter[0] === "replace") {
          const [regex, replacement] = filter[1] as [RegExp, string];
          const src = regex.source;
          const keyMatch = src.match(/^"(\w+)"$/);
          if (keyMatch) {
            pruneKeys.push(keyMatch[1]!);
          } else {
            replaceRules.push({
              regex: src,
              flags: regex.flags.includes("g")
                ? regex.flags
                : regex.flags + "g",
              replacement,
            });
          }
        }
      }
      if (pruneKeys.length > 0) {
        console.log(
          "[adblocker] HTML prune keys for",
          url,
          ":",
          pruneKeys.join(", "),
        );
      }
      return { pruneKeys, replaceRules };
    } catch (e) {
      console.error("[adblocker] Error getting html replace rules:", e);
      return { pruneKeys: [], replaceRules: [] };
    }
  });
}

/**
 * Lazy-loads the adblocker engine on first use. Safe to call multiple times;
 * subsequent calls return the same promise or resolve immediately.
 */
export async function ensureAdblocker() {
  if (blocker) return;
  if (adblockerPromise) return adblockerPromise;
  adblockerPromise = initAdblocker(app.getPath("userData"));
  return adblockerPromise;
}

/**
 * Loads the adblocker engine (from cache or network) and enables blocking.
 * Call this after IPC handlers are registered; it can run in the background.
 */
export async function initAdblocker(userDataPath: string) {
  isAdblockEnabled = getConfig().browserAdblockEnabled !== false;
  const cachePath = join(userDataPath, "adblocker_v4.bin");

  try {
    const buffer = await fs.readFile(cachePath);
    blocker = ElectronBlocker.deserialize(buffer);
    (blocker.config as any).enableHtmlFiltering = true;
    (blocker.config as any).guessRequestTypeFromUrl = true;
    patchScriptletsForYouTube(blocker);
    console.log(
      "[adblocker] Loaded uBlock Origin and EasyList filters from local cache",
    );
  } catch {
    console.log(
      "[adblocker] Local cache missing. Fetching uBlock Origin and EasyList filters...",
    );
    try {
      blocker = await ElectronBlocker.fromLists(
        fetch,
        EXTENDED_LISTS,
        BLOCKER_CONFIG,
      );
      patchScriptletsForYouTube(blocker);
      const buffer = blocker.serialize();
      await fs.writeFile(cachePath, buffer);
      console.log(
        "[adblocker] Adblocking lists successfully loaded and cached",
      );
    } catch (err) {
      console.error(
        "[adblocker] Failed to fetch lists, loading prebuilt fallback:",
        err,
      );
      try {
        blocker = await ElectronBlocker.fromLists(
          fetch,
          adsAndTrackingLists,
          BLOCKER_CONFIG,
        );
        patchScriptletsForYouTube(blocker);
      } catch (fallbackErr) {
        console.error("[adblocker] Fallback loading failed:", fallbackErr);
      }
    }
  }

  if (blocker && isAdblockEnabled) {
    enableAdblocker();
  }
}

async function enableAdblocker() {
  await ensureAdblocker();
  if (!blocker) return;

  try {
    // Enable adblocking only on the partitioned session for web browser tabs.
    // This avoids redundant registration on the defaultSession and duplicate IPC handler conflicts.
    blocker.enableBlockingInSession(session.fromPartition("persist:browser"));
    console.log("[adblocker] Enabled adblocking in browser partition");
  } catch (e) {
    console.error("[adblocker] Error enabling in persist:browser:", e);
  }

  // Remove existing listener to avoid duplicates
  if (blockedListener) {
    blocker.unsubscribe("request-blocked", blockedListener);
  }

  // Track blocked requests
  blockedListener = (request: any) => {
    const wcId = request.tabId || request.webContentsId;
    if (wcId) {
      const current = blockedCounts.get(String(wcId)) || 0;
      const nextCount = current + 1;
      blockedCounts.set(String(wcId), nextCount);

      // Notify the active window of the blocked request
      sendToMainWindow("adblocker:blocked-event", {
        webContentsId: wcId,
        url: request.url,
        count: nextCount,
      });
    }
  };

  blocker.on("request-blocked", blockedListener);
}

async function disableAdblocker() {
  if (!blocker) return;
  try {
    blocker.disableBlockingInSession(session.fromPartition("persist:browser"));
  } catch (e) {
    console.warn("[adblocker] Error disabling in persist:browser:", e);
  }

  if (blockedListener) {
    blocker.unsubscribe("request-blocked", blockedListener);
    blockedListener = null;
  }
}

export function cleanupAdblocker() {
  if (blocker && blockedListener) {
    blocker.unsubscribe("request-blocked", blockedListener);
    blockedListener = null;
  }
}
