import { focusManager } from "@tanstack/react-query";
import { listen } from "@tauri-apps/api/event";

/**
 * Pauses interval polling while the window is minimized. The backend reports this because
 * WebView2 leaves `document.visibilityState` at "visible". Sampling and diagnosis continue
 * in the backend regardless.
 */
export async function pauseWhileMinimized(): Promise<void> {
  await listen<boolean>("window-shown", ({ payload }) => focusManager.setFocused(payload));
}
