// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { CleanupOperation, CleanupPreview, Mode, StartupChange } from "../api/types";
import Activity from "../pages/Activity";
import Cleanup from "./Cleanup";

let mode: Mode;
const preview: CleanupPreview = {
  id: "p1",
  handler: { id: "oldTempFiles", title: "t", changes: "c", undoable: true, requiresAdmin: false },
  expiresMs: 0,
  minAgeDays: 15,
  folder: "C:\\Temp",
  items: [{ path: "C:\\Temp\\old.log", bytes: 1024, createdMs: 0, modifiedMs: 0 }],
  totalBytes: 1024,
  excluded: { tooNew: 5, usedByPrograms: 0, links: 0, unreadable: 0, overLimit: 0 },
};
const operation: CleanupOperation = {
  id: 3, createdMs: 0, handler: "oldTempFiles", held: 2, heldBytes: 2048, skipped: 0, restored: 0, deleted: 0, deletedBytes: 0,
};
const execute = vi.fn(async (_id: string) => ({ ...operation, held: 1, heldBytes: 1024 }));
const restore = vi.fn(async (_op: number) => operation);
const remove = vi.fn(async (_op: number, _files: number) => operation);
const startupChange: StartupChange = {
  id: 7, createdMs: 0, source: "runKeyUser", name: "Chat app", status: "turnedOff", reason: null, before: null,
};
const turnOn = vi.fn(async (_id: number) => ({ ...startupChange, status: "turnedOn" as const }));
vi.mock("../api/client", () => ({
  api: {
    settings: async () => ({ settings: { mode } }),
    previewCleanup: async () => preview,
    executeCleanup: (id: string) => execute(id),
    cleanupProgress: async () => ({ done: 0, total: 1 }),
    cancelCleanup: async () => {},
    cleanups: async () => [operation],
    cleanupItems: async () => [],
    restoreCleanup: (op: number) => restore(op),
    deleteHeldFiles: (op: number, files: number) => remove(op, files),
    startupChanges: async () => [startupChange],
    turnOnStartupItem: (id: number) => turnOn(id),
  },
}));

beforeEach(() => { execute.mockClear(); restore.mockClear(); remove.mockClear(); turnOn.mockClear(); });
afterEach(cleanup);

const show = (ui: React.ReactNode) =>
  render(<QueryClientProvider client={new QueryClient()}>{ui}</QueryClientProvider>);

it("moves nothing until the listed files are approved", async () => {
  mode = "guided";
  show(<Cleanup />);
  fireEvent.click(screen.getByRole("button", { name: "Review old temporary files" }));
  const move = (await screen.findByRole("button", { name: "Move files" })) as HTMLButtonElement;
  expect(screen.getByText("C:\\Temp\\old.log")).toBeTruthy();
  expect(move.disabled).toBe(true);
  expect(execute).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("checkbox"));
  fireEvent.click(move);
  await waitFor(() => expect(execute).toHaveBeenCalledWith("p1"));
  expect(await screen.findByText(/No space is freed until you delete them/)).toBeTruthy();
});

it("offers no way to move files in Analyze Only mode", async () => {
  mode = "analyzeOnly";
  show(<Cleanup />);
  fireEvent.click(screen.getByRole("button", { name: "Review old temporary files" }));
  expect(await screen.findByText(/Analyze Only mode, so it cannot move these/)).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Move files" })).toBeNull();
});

it("asks again before deleting for good, and names the number of files", async () => {
  mode = "guided";
  show(<Activity />);
  const start = (await screen.findByRole("button", { name: "Delete for good…" })) as HTMLButtonElement;
  await waitFor(() => expect(start.disabled).toBe(false));
  fireEvent.click(start);
  expect(remove).not.toHaveBeenCalled();
  expect(screen.getByText(/Permanently delete 2 files/)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Keep them" }));
  expect(remove).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "Delete for good…" }));
  fireEvent.click(screen.getByRole("button", { name: "Yes, delete 2 files" }));
  await waitFor(() => expect(remove).toHaveBeenCalledWith(3, 2));
});

it("cannot delete in Analyze Only mode, but can still restore", async () => {
  mode = "analyzeOnly";
  show(<Activity />);
  const start = (await screen.findByRole("button", { name: "Delete for good…" })) as HTMLButtonElement;
  expect(start.disabled).toBe(true);
  fireEvent.click(screen.getByRole("button", { name: "Restore 2 files" }));
  await waitFor(() => expect(restore).toHaveBeenCalledWith(3));
});

it("lists a turned-off startup program and turns it back on", async () => {
  mode = "analyzeOnly";
  show(<Activity />);
  expect(await screen.findByText(/“Chat app”: turned off at sign-in/)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Turn “Chat app” back on" }));
  await waitFor(() => expect(turnOn).toHaveBeenCalledWith(7));
});
