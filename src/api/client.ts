import { invoke } from "@tauri-apps/api/core";
import type { HealthReport, HistoryPoint, ProcessInfo, Sample, Settings, SettingsView, StartupReport, WindowsHealth } from "./types";

export const api = {
  currentSample: () => invoke<Sample>("current_sample"),
  history: (limit: number) => invoke<HistoryPoint[]>("history", { limit }),
  report: () => invoke<HealthReport>("analyze_now"),
  processes: () => invoke<ProcessInfo[]>("list_processes"),
  startup: (refresh: boolean) => invoke<StartupReport>("startup_report", { refresh }),
  windowsHealth: (refresh: boolean) => invoke<WindowsHealth>("windows_health", { refresh }),
  settings: () => invoke<SettingsView>("get_settings"),
  saveSettings: (settings: Settings) => invoke<void>("save_settings", { settings }),
};
