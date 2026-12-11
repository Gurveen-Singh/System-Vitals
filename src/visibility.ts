import { focusManager } from "@tanstack/react-query";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

/** Applies the window state; also exposed on the page for diagnostics and tests. */
export function applyWindowShown(shown: boolean): void {
  focusManager.setFocused(shown);
  document.documentElement.dataset.windowShown = String(shown);
}

/** Input a minimized window cannot receive. */
const USER_INPUT = ["pointerdown", "keydown", "click", "focus"] as const;

/**
 * Pauses interval polling while the window is minimized. WebView2 leaves
 * `document.visibilityState` at "visible", so the backend reports the real window state: on
 * every window event and every sampler tick, sending only changes. Sampling and diagnosis
 * continue in the backend regardless.
 *
 * Errs toward "shown": user input proves the window is visible, so a paused page resumes at
 * once and asks the backend to read the state again.
 */
export async function pauseWhileMinimized(): Promise<void> {
  await listen<boolean>("window-shown", ({ payload }) => applyWindowShown(payload));
  const resync = async () => applyWindowShown(await invoke<boolean>("sync_window"));
  for (const type of USER_INPUT) {
    window.addEventListener(
      type,
      () => {
        if (!focusManager.isFocused()) {
          applyWindowShown(true);
          resync().catch(() => {});
        }
      },
      { capture: true, passive: true },
    );
  }
  // Start from the backend's reading instead of assuming the window is shown.
  await resync();
}
