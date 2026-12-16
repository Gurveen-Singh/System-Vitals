import { invoke } from "@tauri-apps/api/core";
import type { CleanupItem, CleanupOperation, CleanupPreview, DevReport, HealthReport, HistoryPoint, ProcessInfo, Sample, Settings, SettingsView, StartupReport, StorageStatus, WindowsHealth } from "./types";

export const api = {
  currentSample: () => invoke<Sample>("current_sample"),
  history: (limit: number) => invoke<HistoryPoint[]>("history", { limit }),
  report: () => invoke<HealthReport>("analyze_now"),
  processes: () => invoke<ProcessInfo[]>("list_processes"),
  startup: (refresh: boolean) => invoke<StartupReport>("startup_report", { refresh }),
  windowsHealth: (refresh: boolean) => invoke<WindowsHealth>("windows_health", { refresh }),
  storageStatus: () => invoke<StorageStatus>("storage_status"),
  startStorageScan: () => invoke<void>("start_storage_scan"),
  cancelStorageScan: () => invoke<void>("cancel_storage_scan"),
  devReport: (refresh: boolean) => invoke<DevReport>("dev_report", { refresh }),
  previewCleanup: () => invoke<CleanupPreview>("preview_cleanup"),
  executeCleanup: (previewId: string) => invoke<CleanupOperation>("execute_cleanup", { previewId }),
  cleanupProgress: () => invoke<{ done: number; total: number }>("cleanup_progress"),
  cancelCleanup: () => invoke<void>("cancel_cleanup"),
  cleanups: () => invoke<CleanupOperation[]>("list_cleanups"),
  cleanupItems: (operation: number) => invoke<CleanupItem[]>("cleanup_items", { operation }),
  restoreCleanup: (operation: number) => invoke<CleanupOperation>("restore_cleanup", { operation }),
  deleteHeldFiles: (operation: number, approvedFiles: number) =>
    invoke<CleanupOperation>("delete_held_files", { operation, approvedFiles }),
  settings: () => invoke<SettingsView>("get_settings"),
  saveSettings: (settings: Settings) => invoke<void>("save_settings", { settings }),
};
