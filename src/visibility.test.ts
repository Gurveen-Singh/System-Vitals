// @vitest-environment jsdom
import { focusManager } from "@tanstack/react-query";
import { beforeEach, expect, it, vi } from "vitest";

let handler: ((e: { payload: boolean }) => void) | undefined;
let backendState = false;
vi.mock("@tauri-apps/api/event", () => ({
  listen: async (_: string, h: (e: { payload: boolean }) => void) => { handler = h; return () => {}; },
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => backendState }));

const { pauseWhileMinimized } = await import("./visibility");

beforeEach(() => { handler = undefined; focusManager.setFocused(true); });

it("starts from the backend's state, not from an assumption", async () => {
  backendState = false;
  await pauseWhileMinimized();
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
