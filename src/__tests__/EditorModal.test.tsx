/** @jest-environment jsdom */
import React from "react";
import "@testing-library/jest-dom";
import { render, fireEvent, screen, act, cleanup } from "@testing-library/react";

jest.mock("@uiw/react-codemirror", () => ({
  __esModule: true,
  default: (props: { value: string; onChange: (value: string) => void; onKeyDown: React.KeyboardEventHandler }) =>
    React.createElement("textarea", {
      "data-testid": "modal-editor",
      value: props.value,
      onChange: (event: React.ChangeEvent<HTMLTextAreaElement>) => props.onChange(event.target.value),
      onKeyDown: props.onKeyDown,
    }),
}));
jest.mock("@codemirror/language-data", () => ({ languages: [] }));

import { EditorModal } from "../renderer/src/features/workspace/components/EditorModal";
import { registerWindowCloseGuard } from "../renderer/src/features/terminal/tabLifecycle";
import { setEditorDocument } from "../renderer/src/features/workspace/editorDocumentStore";

let removeGuard: () => void;
beforeEach(() => {
  window.workspaceApi = {
    readFile: jest.fn(async () => "disk content"),
    writeFile: jest.fn(async () => undefined),
  } as unknown as WorkspaceApi;
  window.sftpApi = {
    readFile: jest.fn(async () => ({ content: "remote content", connectionId: "revision-1" })),
    writeFile: jest.fn(async () => undefined),
  } as unknown as SftpApi;
  jest.spyOn(window, "confirm").mockReturnValue(false);
  removeGuard = registerWindowCloseGuard(() => []);
});

afterEach(() => {
  cleanup();
  removeGuard();
  jest.restoreAllMocks();
});

function closeWindow() {
  const event = new Event("beforeunload", { cancelable: true });
  window.dispatchEvent(event);
  return event;
}

test.each([null, "remote-host"])("window closure checks dirty modal edits for host %s", async (sshHostId) => {
  const onClose = jest.fn();
  await act(async () => { render(<EditorModal filePath="/tmp/modal.txt" sshHostId={sshHostId} onClose={onClose} />); });
  expect(closeWindow().defaultPrevented).toBe(false);
  expect(window.confirm).not.toHaveBeenCalled();
  fireEvent.change(screen.getByTestId("modal-editor"), { target: { value: "valuable unsaved text" } });
  expect(closeWindow().defaultPrevented).toBe(true);
  expect(window.confirm).toHaveBeenCalledTimes(1);
  expect(screen.getByTestId("modal-editor")).toHaveValue("valuable unsaved text");
  expect(onClose).not.toHaveBeenCalled();
  (window.confirm as jest.Mock).mockReturnValueOnce(true);
  expect(closeWindow().defaultPrevented).toBe(false);
});

test("saving a modal clears its window-close warning", async () => {
  await act(async () => { render(<EditorModal filePath="/tmp/modal.txt" onClose={jest.fn()} />); });
  fireEvent.change(screen.getByTestId("modal-editor"), { target: { value: "saved text" } });
  await act(async () => { fireEvent.click(screen.getByRole("button", { name: "Save" })); });
  expect(window.workspaceApi.writeFile).toHaveBeenCalledWith("/tmp/modal.txt", "saved text");
  expect(closeWindow().defaultPrevented).toBe(false);
  expect(window.confirm).not.toHaveBeenCalled();
});

test("newer modal edits remain protected after an earlier save completes", async () => {
  let finishSave!: () => void;
  (window.workspaceApi.writeFile as jest.Mock).mockImplementation(() => new Promise<void>((resolve) => { finishSave = resolve; }));
  await act(async () => { render(<EditorModal filePath="/tmp/modal.txt" onClose={jest.fn()} />); });
  fireEvent.change(screen.getByTestId("modal-editor"), { target: { value: "version A" } });
  await act(async () => { fireEvent.click(screen.getByRole("button", { name: "Save" })); });
  expect(closeWindow().defaultPrevented).toBe(true);
  fireEvent.change(screen.getByTestId("modal-editor"), { target: { value: "version B" } });
  await act(async () => { finishSave(); });
  expect(screen.getByTestId("modal-editor")).toHaveValue("version B");
  expect(screen.getByRole("button", { name: "Save" })).toBeEnabled();
  expect(closeWindow().defaultPrevented).toBe(true);
});

test("a failed modal save retains its buffer and window-close warning", async () => {
  (window.workspaceApi.writeFile as jest.Mock).mockRejectedValueOnce(new Error("Write denied"));
  jest.spyOn(console, "error").mockImplementation(() => {});
  await act(async () => { render(<EditorModal filePath="/tmp/modal.txt" onClose={jest.fn()} />); });
  fireEvent.change(screen.getByTestId("modal-editor"), { target: { value: "unsaved text" } });
  await act(async () => { fireEvent.click(screen.getByRole("button", { name: "Save" })); });
  expect(screen.getByTestId("modal-editor")).toHaveValue("unsaved text");
  expect(closeWindow().defaultPrevented).toBe(true);
});

test("unmounting a dirty modal removes its window-close registration", async () => {
  let view!: ReturnType<typeof render>;
  await act(async () => { view = render(<EditorModal filePath="/tmp/modal.txt" onClose={jest.fn()} />); });
  fireEvent.change(screen.getByTestId("modal-editor"), { target: { value: "unsaved text" } });
  expect(closeWindow().defaultPrevented).toBe(true);
  view.unmount();
  (window.confirm as jest.Mock).mockClear();
  expect(closeWindow().defaultPrevented).toBe(false);
  expect(window.confirm).not.toHaveBeenCalled();
});

test("dirty modal and tab editors share a single window-close confirmation", async () => {
  removeGuard();
  setEditorDocument("modal-guard-tab", "/tmp/tab.txt", null, { content: "tab edits", isDirty: true });
  removeGuard = registerWindowCloseGuard(() => [{ editorId: "modal-guard-tab", filePath: "/tmp/tab.txt" }]);
  await act(async () => { render(<EditorModal filePath="/tmp/modal.txt" onClose={jest.fn()} />); });
  fireEvent.change(screen.getByTestId("modal-editor"), { target: { value: "modal edits" } });
  (window.confirm as jest.Mock).mockReturnValueOnce(true);
  expect(closeWindow().defaultPrevented).toBe(false);
  expect(window.confirm).toHaveBeenCalledTimes(1);
});

test("a remote modal saves against the connection used to open its literal path", async () => {
  await act(async () => {
    render(<EditorModal filePath="/remote/notes#draft.txt" sshHostId="remote-host"
      editorOptions={{ sshConnectionId: "terminal-revision" }} onClose={jest.fn()} />);
  });
  expect(window.sftpApi.readFile).toHaveBeenCalledWith("remote-host", "/remote/notes#draft.txt", "terminal-revision");
  fireEvent.change(screen.getByTestId("modal-editor"), { target: { value: "new content" } });
  await act(async () => { fireEvent.click(screen.getByRole("button", { name: "Save" })); });
  expect(window.sftpApi.writeFile).toHaveBeenCalledWith("remote-host", "/remote/notes#draft.txt", "new content", "revision-1");
});

test("Ctrl+S saves an emptied file instead of reverting to prior content", async () => {
  (window.workspaceApi.readFile as jest.Mock).mockResolvedValueOnce("non-empty initial");
  await act(async () => { render(<EditorModal filePath="/tmp/empty.txt" onClose={jest.fn()} />); });
  const editor = screen.getByTestId("modal-editor");
  fireEvent.change(editor, { target: { value: "" } });
  await act(async () => {
    fireEvent.keyDown(editor, { key: "s", ctrlKey: true });
  });
  expect(window.workspaceApi.writeFile).toHaveBeenCalledWith("/tmp/empty.txt", "");
});

test("a failed modal read prevents all saves until a retry loads the file", async () => {
  const read = window.workspaceApi.readFile as jest.Mock;
  read.mockRejectedValueOnce(new Error("File too large")).mockResolvedValueOnce("");
  await act(async () => { render(<EditorModal filePath="/tmp/retry" onClose={jest.fn()} />); });
  expect(screen.getByRole("alert")).toHaveTextContent("File too large");
  expect(screen.queryByTestId("modal-editor")).toBeNull();
  expect(screen.getByRole("button", { name: "Save" })).toBeDisabled();
  fireEvent.keyDown(screen.getByRole("dialog"), { key: "s", ctrlKey: true });
  expect(window.workspaceApi.writeFile).not.toHaveBeenCalled();

  await act(async () => { fireEvent.click(screen.getByRole("button", { name: "Retry" })); });
  const editor = screen.getByTestId("modal-editor");
  expect(editor).toHaveValue("");
  fireEvent.change(editor, { target: { value: "first line" } });
  await act(async () => { fireEvent.keyDown(editor, { key: "s", ctrlKey: true }); });
  expect(window.workspaceApi.writeFile).toHaveBeenCalledWith("/tmp/retry", "first line");
});

test("overlapping keyboard saves write the latest requested revision after the in-flight write", async () => {
  const finish: Array<() => void> = [];
  let disk = "";
  const write = window.workspaceApi.writeFile as jest.Mock;
  write.mockImplementation((_path: string, text: string) => new Promise<void>((resolve) => {
    finish.push(() => { disk = text; resolve(); });
  }));
  await act(async () => { render(<EditorModal filePath="/tmp/queued" onClose={jest.fn()} />); });
  const editor = screen.getByTestId("modal-editor");
  for (const text of ["first", "second", "third"]) {
    fireEvent.change(editor, { target: { value: text } });
    await act(async () => { fireEvent.keyDown(editor, { key: "s", ctrlKey: true }); });
  }
  expect(write.mock.calls.map(([, content]) => content)).toEqual(["first"]);
  await act(async () => { finish[0]!(); });
  expect(write.mock.calls.map(([, content]) => content)).toEqual(["first", "third"]);
  expect(screen.queryByText("All changes saved")).toBeNull();
  expect(closeWindow().defaultPrevented).toBe(true);
  await act(async () => { finish[1]!(); });
  expect(disk).toBe("third");
  expect(screen.getByText("All changes saved")).toBeInTheDocument();
  expect(closeWindow().defaultPrevented).toBe(false);
});
