import { invoke } from "@tauri-apps/api/core";
import type { HealthReport, ProcessInfo, Sample, Settings, SettingsView } from "./types";

export const api = {
  currentSample: () => invoke<Sample>("current_sample"),
  history: (limit: number) => invoke<Sample[]>("history", { limit }),
  report: () => invoke<HealthReport>("analyze_now"),
  processes: () => invoke<ProcessInfo[]>("list_processes"),
  settings: () => invoke<SettingsView>("get_settings"),
  saveSettings: (settings: Settings) => invoke<void>("save_settings", { settings }),
};
