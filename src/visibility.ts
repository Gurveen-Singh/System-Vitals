import { focusManager } from "@tanstack/react-query";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

/** Applies the window state; also exposed on the page for diagnostics and tests. */
export function applyWindowShown(shown: boolean): void {
  focusManager.setFocused(shown);
  document.documentElement.dataset.windowShown = String(shown);
}

/**
 * Pauses interval polling while the window is minimized. WebView2 leaves
 * `document.visibilityState` at "visible", so the backend reports the real window state: on
 * every window event and every sampler tick, sending only changes. Sampling and diagnosis
 * continue in the backend regardless.
 */
export async function pauseWhileMinimized(): Promise<void> {
  await listen<boolean>("window-shown", ({ payload }) => applyWindowShown(payload));
  // Start from the backend's state instead of assuming the window is shown.
  applyWindowShown(await invoke<boolean>("window_shown"));
}
