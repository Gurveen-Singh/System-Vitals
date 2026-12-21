// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { CachePreview, Mode } from "../api/types";
import CacheCleanup from "./CacheCleanup";

let mode: Mode;
const entry = (id: string, program: string, running: boolean) => ({
  id, program, label: "Package cache", path: `C:\\${program}`, files: 10, bytes: 1048576, programRunning: running,
  links: 0, unreadable: 0, overLimit: 0,
});
const preview: CachePreview = {
  id: "c1",
  handler: { id: "caches", title: "t", changes: "c", undoable: true, requiresAdmin: false },
  expiresMs: 0,
  caches: [entry("npm", "npm", false), entry("chrome", "Chrome", true)],
};
const execute = vi.fn(async (_id: string, _sel: string[]) => ({
  id: 1, createdMs: 0, handler: "caches", held: 10, heldBytes: 1048576, skipped: 0, restored: 0, deleted: 0, deletedBytes: 0,
}));
vi.mock("../api/client", () => ({
  api: {
    settings: async () => ({ settings: { mode } }),
    previewCaches: async () => preview,
    executeCaches: (id: string, sel: string[]) => execute(id, sel),
    cleanupProgress: async () => ({ done: 0, total: 10 }),
    cancelCleanup: async () => {},
  },
}));
beforeEach(() => { execute.mockClear(); mode = "guided"; });
afterEach(cleanup);

const show = () => render(<QueryClientProvider client={new QueryClient()}><CacheCleanup /></QueryClientProvider>);

it("moves only the caches selected and approved", async () => {
  show();
  fireEvent.click(screen.getByRole("button", { name: "Review caches" }));
  const npm = (await screen.findByRole("checkbox", { name: "npm: Package cache" })) as HTMLInputElement;
  // A running program's cache cannot be selected.
  expect((screen.getByRole("checkbox", { name: "Chrome: Package cache" }) as HTMLInputElement).disabled).toBe(true);
  expect(screen.getByText(/Chrome is running/)).toBeTruthy();
  fireEvent.click(npm);
  const move = screen.getByRole("button", { name: "Move cache files" }) as HTMLButtonElement;
  expect(move.disabled).toBe(true);
  fireEvent.click(screen.getByRole("checkbox", { name: /I approve moving 10 files/ }));
  fireEvent.click(move);
  await waitFor(() => expect(execute).toHaveBeenCalledWith("c1", ["npm"]));
  expect(await screen.findByText(/No space is freed until you delete them/)).toBeTruthy();
});

it("cannot select anything in Analyze Only mode", async () => {
  mode = "analyzeOnly";
  show();
  fireEvent.click(screen.getByRole("button", { name: "Review caches" }));
  expect(((await screen.findByRole("checkbox", { name: "npm: Package cache" })) as HTMLInputElement).disabled).toBe(true);
  expect(screen.getByText(/Analyze Only mode/)).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Move cache files" })).toBeNull();
});
