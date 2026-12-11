import { invoke } from "@tauri-apps/api/core";
import type { DevReport, HealthReport, HistoryPoint, ProcessInfo, Sample, Settings, SettingsView, StartupReport, StorageStatus, WindowsHealth } from "./types";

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
  settings: () => invoke<SettingsView>("get_settings"),
  saveSettings: (settings: Settings) => invoke<void>("save_settings", { settings }),
};
