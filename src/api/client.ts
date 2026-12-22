import { invoke } from "@tauri-apps/api/core";
import type { AssistantKeys, Brief, ModelInfo, Provider, Reply, Turn, BootTiming, HelperStatus, CachePreview, TrendPoint, BatteryHealth, CleanupItem, CleanupOperation, CleanupPreview, DevReport, HealthReport, HistoryPoint, ProcessInfo, Sample, Settings, SettingsView, StartupChange, StartupPreview, StartupReport, StartupSource, StorageStatus, WindowsHealth } from "./types";

export const api = {
  currentSample: () => invoke<Sample>("current_sample"),
  history: (limit: number) => invoke<HistoryPoint[]>("history", { limit }),
  report: () => invoke<HealthReport>("analyze_now"),
  trend: (hours: number) => invoke<TrendPoint[]>("trend", { hours }),
  savedSampleCount: () => invoke<number>("saved_sample_count"),
  clearHistory: (approvedSamples: number) => invoke<number>("clear_history", { approvedSamples }),
  assistantBrief: (includePrograms: boolean) => invoke<Brief>("assistant_brief", { includePrograms }),
  assistantAsk: (provider: Provider, model: string, briefId: string, history: Turn[], question: string) =>
    invoke<Reply>("assistant_ask", { provider, model, briefId, history, question }),
  assistantModels: (provider: Provider) => invoke<ModelInfo[]>("assistant_models", { provider }),
  assistantKeys: () => invoke<AssistantKeys>("assistant_keys"),
  assistantSaveKey: (provider: Provider, key: string) => invoke<void>("assistant_save_key", { provider, key }),
  assistantForgetKey: (provider: Provider) => invoke<void>("assistant_forget_key", { provider }),
  adminStatus: () => invoke<HelperStatus>("admin_status"),
  readBootTiming: () => invoke<BootTiming>("read_boot_timing"),
  bootTiming: () => invoke<BootTiming | null>("boot_timing"),
  batteryHealth: () => invoke<BatteryHealth | null>("battery_health"),
  processes: () => invoke<ProcessInfo[]>("list_processes"),
  startup: (refresh: boolean) => invoke<StartupReport>("startup_report", { refresh }),
  windowsHealth: (refresh: boolean) => invoke<WindowsHealth>("windows_health", { refresh }),
  storageStatus: () => invoke<StorageStatus>("storage_status"),
  startStorageScan: () => invoke<void>("start_storage_scan"),
  cancelStorageScan: () => invoke<void>("cancel_storage_scan"),
  devReport: (refresh: boolean) => invoke<DevReport>("dev_report", { refresh }),
  previewCleanup: () => invoke<CleanupPreview>("preview_cleanup"),
  executeCleanup: (previewId: string) => invoke<CleanupOperation>("execute_cleanup", { previewId }),
  previewCaches: () => invoke<CachePreview>("preview_caches"),
  executeCaches: (previewId: string, selected: string[]) => invoke<CleanupOperation>("execute_caches", { previewId, selected }),
  cleanupProgress: () => invoke<{ done: number; total: number }>("cleanup_progress"),
  cancelCleanup: () => invoke<void>("cancel_cleanup"),
  cleanups: () => invoke<CleanupOperation[]>("list_cleanups"),
  cleanupItems: (operation: number) => invoke<CleanupItem[]>("cleanup_items", { operation }),
  restoreCleanup: (operation: number) => invoke<CleanupOperation>("restore_cleanup", { operation }),
  deleteHeldFiles: (operation: number, approvedFiles: number) =>
    invoke<CleanupOperation>("delete_held_files", { operation, approvedFiles }),
  previewStartupChange: (source: StartupSource, name: string) =>
    invoke<StartupPreview>("preview_startup_change", { source, name }),
  turnOffStartupItem: (source: StartupSource, name: string, fingerprint: string) =>
    invoke<StartupChange>("turn_off_startup_item", { source, name, fingerprint }),
  startupChanges: () => invoke<StartupChange[]>("list_startup_changes"),
  turnOnStartupItem: (id: number) => invoke<StartupChange>("turn_on_startup_item", { id }),
  settings: () => invoke<SettingsView>("get_settings"),
  saveSettings: (settings: Settings) => invoke<void>("save_settings", { settings }),
};
