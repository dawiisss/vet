jest.mock("electron", () => ({
  contextBridge: { exposeInMainWorld: jest.fn() },
  ipcRenderer: new (require("node:events").EventEmitter)(),
}));

import "../preload";

test("only subscribers to the emitting terminal receive data and exit events", () => {
  const { contextBridge, ipcRenderer } = require("electron");
  const api: TerminalApi = contextBridge.exposeInMainWorld.mock.calls.find(
    ([name]: [string]) => name === "terminalApi",
  )[1];
  const a = jest.fn();
  const b = jest.fn();
  const exit = jest.fn();
  const off = api.onData("a", a);
  const offB = api.onData("b", b);
  const offExit = api.onExit("a", exit);
  ipcRenderer.emit("terminal:data", {}, { id: "a", data: "first" });
  ipcRenderer.emit("terminal:exit", {}, { id: "b", exitCode: 1 });
  expect(a).toHaveBeenCalledWith("first");
  expect(b).not.toHaveBeenCalled();
  expect(exit).not.toHaveBeenCalled();

  off();
  const replacement = jest.fn();
  const offReplacement = api.onData("a", replacement);
  off();
  ipcRenderer.emit("terminal:data", {}, { id: "a", data: "second" });
  ipcRenderer.emit("terminal:exit", {}, { id: "a", exitCode: 0 });
  expect(a).toHaveBeenCalledTimes(1);
  expect(replacement).toHaveBeenCalledWith("second");
  expect(exit).toHaveBeenCalledWith(0);
  offB();
  offExit();
  offReplacement();
});
