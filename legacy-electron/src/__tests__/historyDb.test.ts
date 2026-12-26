jest.mock("better-sqlite3", () => {
  const { DatabaseSync } = require("node:sqlite");

  class MockDatabase {
    private _db: InstanceType<typeof DatabaseSync>;
    private _closed = false;

    constructor(filename: string) {
      this._db = new DatabaseSync(filename);
    }

    get inTransaction() {
      return this._db.isTransaction;
    }

    pragma(input: string, options?: { simple?: boolean }) {
      if (options?.simple) {
        const result = this._db.prepare(`PRAGMA ${input}`).all();
        const val = result.length > 0 ? Object.values(result[0] as Record<string, unknown>)[0] : undefined;
        return Number(val);
      }
      this._db.exec(`PRAGMA ${input}`);
    }

    exec(sql: string) {
      this._db.exec(sql);
    }

    prepare(sql: string) {
      return this._db.prepare(sql);
    }

    transaction(fn: (...args: any[]) => void) {
      return (...args: any[]) => {
        this._db.exec("BEGIN TRANSACTION");
        try {
          fn(...args);
          this._db.exec("COMMIT");
        } catch (err) {
          try { this._db.exec("ROLLBACK"); } catch { /* intentional ignore */ }
          throw err;
        }
      };
    }

    close() {
      if (!this._closed) {
        this._db.close();
        this._closed = true;
      }
    }
  }

  return MockDatabase;
});

jest.mock("electron", () => ({
  app: {
    getPath: jest.fn(() => "/tmp/test-vet-history"),
  },
}));

jest.mock("../main/config", () => ({
  getConfig: jest.fn(() => ({
    historyLoggingEnabled: true,
    historyDatabaseLimitMb: 500,
    historyKeepDays: 30,
  })),
}));

import {
  initHistoryDb,
  getDbInitError,
  isHistoryAvailable,
  startSession,
  closeSession,
  logOutput,
  searchHistory,
  getSessionDetails,
  getSessionTranscript,
  getScrollbackChunk,
  clearHistory,
  deleteSession,
  getHistorySessions,
  cleanupHistoryDb,
  addBrowserVisit,
  getBrowserHistory,
  searchBrowserHistory,
  deleteBrowserVisit,
  clearBrowserHistory,
} from "../main/historyDb";

describe("historyDb", () => {
  beforeAll(() => {
    initHistoryDb();
  });

  afterAll(() => {
    clearHistory();
    cleanupHistoryDb();
  });

  describe("startSession", () => {
    const sessionId = "test-session-1";

    it("creates a session record", () => {
      startSession(sessionId, "Test Session", "local", "localhost");
      const sessions = getHistorySessions();
      const found = sessions.filter((s: any) => s.id === sessionId);
      expect(found).toHaveLength(1);
      expect(found[0].title).toBe("Test Session");
    });
  });

  describe("logOutput", () => {
    it("buffers output", () => {
      logOutput("test-session-1", "Hello World\n");
    });
  });

  describe("getSessionDetails", () => {
    it("returns session details", () => {
      const details = getSessionDetails("test-session-1");
      expect(details).not.toBeNull();
      expect(details.id).toBe("test-session-1");
    });

    it("returns null for non-existent session", () => {
      expect(getSessionDetails("nonexistent")).toBeNull();
    });
  });

  describe("searchHistory", () => {
    beforeAll(() => {
      logOutput("test-session-1", "echo hello search test");
      closeSession("test-session-1");
    });

    it("searches and finds matching sessions", () => {
      const results = searchHistory("hello");
      expect(results.length).toBeGreaterThan(0);
    });

    it("returns empty for non-matching query", () => {
      const results = searchHistory("zzznomatchzzz");
      expect(results).toHaveLength(0);
    });
  });

  describe("getSessionTranscript", () => {
    it("returns transcript data", () => {
      const transcript = getSessionTranscript("test-session-1");
      expect(transcript).toContain("echo hello search test");
    });

    it("returns empty string for non-existent session", () => {
      expect(getSessionTranscript("nonexistent")).toBe("");
    });
  });

  describe("getScrollbackChunk", () => {
    it("pages through batched output with identical timestamps without gaps or duplicates", () => {
      const clock = jest.spyOn(Date, "now").mockReturnValue(Date.now());
      const lines = Array.from({ length: 105 }, (_, i) => `line${i}\n`);
      try {
        startSession("paged", "Shell", "local", "localhost");
        startSession("other", "Other", "local", "localhost");
        for (const line of lines) {
          logOutput("paged", line);
          logOutput("other", "unrelated\n");
        }
        closeSession("paged");
        closeSession("other");
        const latest = getScrollbackChunk("paged", Date.now() + 1);
        const middle = getScrollbackChunk("paged", latest[0]!.timestamp, latest[0]!.id);
        const first = getScrollbackChunk("paged", middle[0]!.timestamp, middle[0]!.id);
        expect([first.length, middle.length, latest.length]).toEqual([5, 50, 50]);
        expect([...first, ...middle, ...latest].map(row => row.data)).toEqual(lines);
        expect(getSessionTranscript("paged")).toBe(lines.join(""));
        expect(searchHistory("line75").map(row => row.id)).toEqual(["paged"]);
      } finally {
        clock.mockRestore();
        deleteSession("paged");
        deleteSession("other");
      }
    });

    it("returns chunk for matching session", () => {
      const chunks = getScrollbackChunk("test-session-1", Date.now() + 10000);
      expect(Array.isArray(chunks)).toBe(true);
    });

    it("returns empty for non-existent session", () => {
      expect(getScrollbackChunk("nonexistent", Date.now())).toEqual([]);
    });
  });

  describe("deleteSession", () => {
    it("deletes a session", () => {
      startSession("to-delete", "Delete Me", "local", "localhost");
      logOutput("to-delete", "some data");
      closeSession("to-delete");
      deleteSession("to-delete");
      expect(getSessionDetails("to-delete")).toBeNull();
    });
  });

  describe("clearHistory", () => {
    it("clears all history", () => {
      clearHistory();
      expect(getHistorySessions()).toHaveLength(0);
    });
  });

  describe("config disabled", () => {
    beforeEach(() => {
      const config = require("../main/config");
      config.getConfig.mockReturnValue({
        historyLoggingEnabled: false,
        historyDatabaseLimitMb: 500,
        historyKeepDays: 30,
      });
    });

    afterEach(() => {
      const config = require("../main/config");
      config.getConfig.mockReturnValue({
        historyLoggingEnabled: true,
        historyDatabaseLimitMb: 500,
        historyKeepDays: 30,
      });
    });

    it("records only enabled intervals for terminals opened while logging was off", () => {
      const { getConfig } = require("../main/config");
      const id = "enabled-later";
      startSession(id, "Existing shell", "local", "localhost");
      logOutput(id, "disabled output");
      expect(getSessionDetails(id)).toBeNull();
      getConfig.mockReturnValue({ historyLoggingEnabled: true });
      logOutput(id, "first");
      getConfig.mockReturnValue({ historyLoggingEnabled: false });
      logOutput(id, "disabled again");
      getConfig.mockReturnValue({ historyLoggingEnabled: true });
      logOutput(id, "second");
      closeSession(id);
      expect(getSessionDetails(id)).toMatchObject({ title: "Existing shell", closed_at: expect.any(Number) });
      expect(getSessionTranscript(id)).toBe("firstsecond");
    });

    it("does not start session when logging is disabled", () => {
      const before = getHistorySessions().length;
      startSession("disabled-test", "Disabled", "local", "localhost");
      logOutput("disabled-test", "should not be logged");
      const after = getHistorySessions().length;
      expect(after).toBe(before);
    });
  });

  describe("browser history", () => {
    beforeEach(() => {
      clearBrowserHistory();
    });

    it("can add browser visits and get history", () => {
      addBrowserVisit("https://google.com", "Google");
      addBrowserVisit("https://wikipedia.org", "Wikipedia");

      const history = getBrowserHistory();
      expect(history).toHaveLength(2);
      expect(history[0].url).toBe("https://wikipedia.org");
      expect(history[0].title).toBe("Wikipedia");
      expect(history[1].url).toBe("https://google.com");
      expect(history[1].title).toBe("Google");
    });

    it("deduplicates rapid consecutive identical URLs", () => {
      addBrowserVisit("https://google.com", "Google");
      addBrowserVisit("https://google.com", "Google Search");

      const history = getBrowserHistory();
      expect(history).toHaveLength(1);
      expect(history[0].title).toBe("Google Search"); // updated title
    });

    it("can search browser history", () => {
      addBrowserVisit("https://google.com", "Google");
      addBrowserVisit("https://wikipedia.org", "Wikipedia");

      const results = searchBrowserHistory("wiki");
      expect(results).toHaveLength(1);
      expect(results[0].url).toBe("https://wikipedia.org");

      const resultsUrl = searchBrowserHistory("google.com");
      expect(resultsUrl).toHaveLength(1);
      expect(resultsUrl[0].title).toBe("Google");
    });

    it("can delete browser visits", () => {
      addBrowserVisit("https://google.com", "Google");
      addBrowserVisit("https://wikipedia.org", "Wikipedia");

      let history = getBrowserHistory();
      const toDeleteId = history[0].id;

      deleteBrowserVisit(toDeleteId);

      history = getBrowserHistory();
      expect(history).toHaveLength(1);
      expect(history[0].url).toBe("https://google.com");
    });

    it("can clear browser history", () => {
      addBrowserVisit("https://google.com", "Google");
      addBrowserVisit("https://wikipedia.org", "Wikipedia");

      clearBrowserHistory();

      const history = getBrowserHistory();
      expect(history).toHaveLength(0);
    });
  });
  it("drops output while initialization is unavailable and resumes cleanly after retry", () => {
    cleanupHistoryDb();
    const database = require("better-sqlite3");
    jest.spyOn(database.prototype, "prepare").mockImplementationOnce(() => { throw new Error("Cannot prepare statements"); });
    const report = jest.spyOn(console, "error").mockImplementation(() => {});
    try {
      initHistoryDb();
      expect(getDbInitError()).toContain("Cannot prepare statements");
      expect(isHistoryAvailable()).toBe(false);
      startSession("db-recovery", "Shell", "local", "localhost");
      for (let i = 0; i < 1000; i++) logOutput("db-recovery", "unavailable");
      initHistoryDb();
      expect(isHistoryAvailable()).toBe(true);
      logOutput("db-recovery", "recovered");
      closeSession("db-recovery");
      expect(getSessionTranscript("db-recovery")).toBe("recovered");
    } finally {
      report.mockRestore();
      jest.restoreAllMocks();
    }
  });

});
