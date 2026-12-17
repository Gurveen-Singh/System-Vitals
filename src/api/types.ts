// Mirrors src-tauri/src/model.rs (serde camelCase). Keep in sync.
export type Reading =
  | { state: "value"; value: number }
  | { state: "unsupported" }
  | { state: "unavailable" };

export interface HistoryPoint {
  tsMs: number;
  cpuPercent: number;
  memUsedPercent: number;
}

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
  baselineSamples: number;
  checksPending: boolean;
}

export type SignatureStatus =
  | "trusted" | "untrusted" | "invalid" | "unsigned" | "pending" | "unavailable";

export type ProcessClass =
  | "essentialWindows" | "userApplication" | "backgroundApplication" | "thirdPartyService"
  | "developmentTool" | "unknown" | "potentiallySuspicious";

export interface ProcessInfo {
  pid: number;
  parentPid: number | null;
  name: string;
  exePath: string | null;
  pathFromService: boolean;
  signature: { status: SignatureStatus; publisher: string | null };
  services: string[];
  class: ProcessClass;
  classReasons: string[];
  cpuPercent: number;
  memBytes: number;
  diskReadBps: number;
  diskWriteBps: number;
  uptimeSecs: number;
}

export const readingValue = (r: Reading): number | null =>
  r.state === "value" ? r.value : null;

export interface Thresholds {
  windowSecs: number;
  minSamples: number;
  sustainedFraction: number;
  cpuHighPercent: number;
  cpuThrottleFreqPercent: number;
  cpuHotC: number;
  memLowAvailablePercent: number;
  hardFaultsHigh: number;
  diskBusyPercent: number;
  diskLatencyMs: number;
  diskQueue: number;
  freeSpaceLowPercent: number;
  leakGrowthBytesPerMin: number;
  vmMemoryPercent: number;
  programCpuPercent: number;
  signinSlowSecs: number;
  startupItemsMany: number;
  appCrashesMany: number;
  reclaimableGb: number;
  devServersMany: number;
  virtualDiskLargeGb: number;
}

export interface Settings {
  mode: Mode;
  sampleIntervalSecs: number;
  retentionDays: number;
  thresholds: Thresholds;
}

export interface SettingsView {
  settings: Settings;
  defaults: Settings;
  warning: string | null;
  logFile: string | null;
}

export type StartupSource =
  | "runKeyUser" | "runKeyMachine" | "startupFolderUser" | "startupFolderAllUsers" | "scheduledTask" | "service";
export type StartupTrigger = "signIn" | "startUp" | "automatic" | "automaticDelayed";

export interface StartupItem {
  source: StartupSource;
  trigger: StartupTrigger;
  name: string;
  command: string;
  exePath: string | null;
  enabled: boolean;
  signature: { status: SignatureStatus; publisher: string | null };
  microsoft: boolean;
  running: { processes: number; memBytes: number | null } | null;
}

export interface StartupReport {
  collectedMs: number;
  items: StartupItem[];
  signIns: { atMs: number; startupAfterMs: number | null }[];
  boots: number[];
  unexpectedShutdowns: number[];
  problems: string[];
}

export type HealthKind =
  | "appCrash" | "appHang" | "blueScreen" | "serviceFailedToStart" | "serviceCrashed" | "driverFailed"
  | "hardwareError" | "diskError" | "fileSystemError" | "updateFailed" | "storeAppUpdateFailed";

export interface HealthEvent {
  kind: HealthKind;
  timeMs: number;
  subject: string;
  detail: string;
  resolved: boolean;
}

export interface WindowsHealth {
  collectedMs: number;
  events: HealthEvent[];
  restartPending: boolean | null;
  problems: string[];
}

export interface Drive {
  mount: string;
  fileSystem: string;
  totalBytes: number;
  freeBytes: number;
  removable: boolean;
  system: boolean;
  media: "ssd" | "hdd" | "unknown";
  bus: string | null;
  model: string | null;
}

export type Safety = "safe" | "moderate" | "advanced" | "never";
export type StorageKind =
  | "tempFiles" | "recycleBin" | "crashReports" | "browserCaches" | "developerCaches"
  | "windowsUpdateCache" | "previousWindows" | "virtualDisks" | "systemFiles" | "personalFiles";
export type LocationStatus = "measured" | "partial" | "absent" | "needsAdministrator" | "incomplete";

export interface FileItem {
  path: string;
  bytes: number;
  modifiedMs: number | null;
}

export interface StorageCategory {
  kind: StorageKind;
  safety: Safety;
  bytes: number;
  reclaimableBytes: number;
  reclaimableFiles: number;
  locations: { path: string; bytes: number; files: number; status: LocationStatus }[];
  preview: FileItem[];
  advice: string;
}

export interface StorageReport {
  startedMs: number;
  finishedMs: number;
  profilePath: string;
  profileBytes: number;
  filesScanned: number;
  complete: boolean;
  unreadableFolders: number;
  categories: StorageCategory[];
  folders: { path: string; bytes: number; depth: number }[];
  largestFiles: FileItem[];
}

export interface StorageStatus {
  running: boolean;
  files: number;
  bytes: number;
  elapsedMs: number;
  drives: Drive[];
  last: StorageReport | null;
}

export type DockerState = "notInstalled" | "notRunning" | "running" | "unreachable";
export type DevKind = "devServer" | "buildDaemon" | "database" | "runtime";

export interface DevReport {
  collectedMs: number;
  wsl: {
    distros: { name: string; version: number; default: boolean }[];
    virtualDisks: { path: string; bytes: number; owner: string }[];
    vmRunning: boolean;
    vmMemoryBytes: number | null;
    memoryLimit: string | null;
    configFound: boolean;
  };
  docker: {
    state: DockerState;
    version: string | null;
    detail: string | null;
    space: {
      images: number; imagesBytes: number; unusedImagesBytes: number; buildCacheBytes: number;
      buildCacheReclaimable: number; volumes: number; volumesBytes: number; stoppedContainersBytes: number;
    } | null;
    containers: { name: string; image: string; state: string; status: string; writableBytes: number }[];
  };
  apps: { name: string; processes: number; memBytes: number }[];
  processes: {
    pid: number; name: string; kind: DevKind; tool: string | null; ports: number[];
    memBytes: number; uptimeSecs: number; orphaned: boolean; command: string;
  }[];
  problems: string[];
}

export type Mode = "analyzeOnly" | "guided";

export interface CleanupFile {
  path: string;
  bytes: number;
  createdMs: number;
  modifiedMs: number;
}

export interface CleanupPreview {
  id: string;
  handler: { id: string; title: string; changes: string; undoable: boolean; requiresAdmin: boolean };
  expiresMs: number;
  minAgeDays: number;
  folder: string;
  items: CleanupFile[];
  totalBytes: number;
  excluded: { tooNew: number; usedByPrograms: number; links: number; unreadable: number; overLimit: number };
}

export interface CleanupOperation {
  id: number;
  createdMs: number;
  held: number;
  heldBytes: number;
  skipped: number;
  restored: number;
  deleted: number;
  deletedBytes: number;
}

export type CleanupReason =
  | "inUse" | "accessDenied" | "changed" | "missing" | "outsideFolder"
  | "conflict" | "cancelled" | "interrupted" | "failed";

export interface CleanupItem {
  id: number;
  operationId: number;
  path: string;
  bytes: number;
  status: "pending" | "moved" | "skipped" | "restored" | "deleted";
  reason: CleanupReason | null;
}

export interface StartupPreview {
  handler: { id: string; title: string; changes: string; undoable: boolean; requiresAdmin: boolean };
  source: StartupSource;
  name: string;
  /** The command, or the shortcut's path, that Windows would no longer start. */
  details: string;
  fingerprint: string;
}

export type StartupChangeStatus = "pending" | "turnedOff" | "turnedOn" | "failed";
export type StartupChangeReason = "accessDenied" | "interrupted" | "notVerified" | "failed";

export interface StartupChange {
  id: number;
  createdMs: number;
  source: StartupSource;
  name: string;
  status: StartupChangeStatus;
  reason: StartupChangeReason | null;
}
