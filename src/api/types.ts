// Mirrors src-tauri/src/model.rs (serde camelCase). Keep in sync.
export type Reading =
  | { state: "value"; value: number }
  | { state: "unsupported" }
  | { state: "unavailable" };

export interface ProcSample {
  pid: number;
  name: string;
  cpuPercent: number;
  memBytes: number;
}

export interface Sample {
  tsMs: number;
  cpuPercent: number;
  cpuFreqPercent: Reading;
  cpuTempC: Reading;
  memTotalBytes: number;
  memAvailableBytes: number;
  commitPercent: Reading;
  hardFaultsPerSec: Reading;
  diskActivePercent: Reading;
  diskLatencyMs: Reading;
  diskQueueLen: Reading;
  systemFreePercent: Reading;
  topProcs: ProcSample[];
}

export type Severity = "informational" | "low" | "moderate" | "high" | "critical";
export type Category =
  | "cpu" | "memory" | "storage" | "thermal" | "startup"
  | "background" | "stability" | "drivers" | "power";
export type FixClass = "safe" | "moderate" | "advanced" | "hardware";

export interface Fix {
  class: FixClass;
  summary: string;
  risk: string;
  requiresAdmin: boolean;
  requiresRestart: boolean;
  reversible: boolean;
  automated: boolean;
}

export interface Finding {
  id: string;
  category: Category;
  title: string;
  description: string;
  evidence: string[];
  hypothesis: string;
  alternatives: string[];
  confidence: number;
  severity: Severity;
  affectedProcesses: string[];
  fixes: Fix[];
  estimatedImpact: string;
  verification: string;
}

export interface CategoryScore {
  category: Category;
  score: number | null;
  weight: number;
}

export interface HealthReport {
  overall: number | null;
  categories: CategoryScore[];
  findings: Finding[];
  samplesAnalyzed: number;
  windowSecs: number;
}

export interface ProcessInfo {
  pid: number;
  parentPid: number | null;
  name: string;
  exePath: string | null;
  cpuPercent: number;
  memBytes: number;
  diskReadBps: number;
  diskWriteBps: number;
  uptimeSecs: number;
}

export const readingValue = (r: Reading): number | null =>
  r.state === "value" ? r.value : null;
