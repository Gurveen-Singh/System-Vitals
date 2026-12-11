// @vitest-environment jsdom
import { focusManager } from "@tanstack/react-query";
import { beforeEach, expect, it, vi } from "vitest";

let handler: ((e: { payload: boolean }) => void) | undefined;
let backendState = false;
const invoked: string[] = [];
vi.mock("@tauri-apps/api/event", () => ({
  listen: async (_: string, h: (e: { payload: boolean }) => void) => { handler = h; return () => {}; },
}));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: async (cmd: string) => { invoked.push(cmd); return backendState; },
}));

const { pauseWhileMinimized } = await import("./visibility");

beforeEach(() => { handler = undefined; invoked.length = 0; focusManager.setFocused(true); });

it("starts from the backend's reading, not from an assumption", async () => {
  backendState = false;
  await pauseWhileMinimized();
  expect(invoked).toEqual(["sync_window"]);
  expect(focusManager.isFocused()).toBe(false);
  expect(document.documentElement.dataset.windowShown).toBe("false");
});

it("follows later changes reported by the backend", async () => {
  backendState = true;
  await pauseWhileMinimized();
  handler?.({ payload: false });
  expect(focusManager.isFocused()).toBe(false);
  handler?.({ payload: true });
  expect(focusManager.isFocused()).toBe(true);
});

it("resumes on user input when wrongly paused, and asks the backend to read again", async () => {
  backendState = true;
  await pauseWhileMinimized();
  handler?.({ payload: false }); // a wrong "minimized"
  invoked.length = 0;
  window.dispatchEvent(new MouseEvent("pointerdown"));
  expect(focusManager.isFocused()).toBe(true);
  expect(invoked).toContain("sync_window");
  // Input while already shown does not cause extra calls.
  invoked.length = 0;
  window.dispatchEvent(new KeyboardEvent("keydown"));
  expect(invoked).toEqual([]);
});
