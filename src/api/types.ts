// Types shared with the backend. They are generated from the Rust model by `cargo test` (ts-rs) into
// ./generated, so they cannot drift from it: never edit those files, change the Rust type and re-run
// `cd src-tauri && cargo test --lib export_bindings`, then `npx tsc --noEmit`.
export type { BatteryHealth } from "./generated/BatteryHealth";
export type { CacheEntry } from "./generated/CacheEntry";
export type { CachePreview } from "./generated/CachePreview";
export type { Category } from "./generated/Category";
export type { CategoryScore } from "./generated/CategoryScore";
export type { ChangeReason } from "./generated/ChangeReason";
export type { ChangeStatus } from "./generated/ChangeStatus";
export type { CleanupProgress } from "./generated/CleanupProgress";
export type { Container } from "./generated/Container";
export type { DevApp } from "./generated/DevApp";
export type { DevKind } from "./generated/DevKind";
export type { DevProcess } from "./generated/DevProcess";
export type { DevReport } from "./generated/DevReport";
export type { DockerInfo } from "./generated/DockerInfo";
export type { DockerSpace } from "./generated/DockerSpace";
export type { DockerState } from "./generated/DockerState";
export type { Drive } from "./generated/Drive";
export type { Excluded } from "./generated/Excluded";
export type { FileItem } from "./generated/FileItem";
export type { Finding } from "./generated/Finding";
export type { Fix } from "./generated/Fix";
export type { FixClass } from "./generated/FixClass";
export type { FolderSize } from "./generated/FolderSize";
export type { HandlerInfo } from "./generated/HandlerInfo";
export type { HealthEvent } from "./generated/HealthEvent";
export type { HealthKind } from "./generated/HealthKind";
export type { HealthReport } from "./generated/HealthReport";
export type { HistoryPoint } from "./generated/HistoryPoint";
export type { ItemStatus } from "./generated/ItemStatus";
export type { Location } from "./generated/Location";
export type { LocationStatus } from "./generated/LocationStatus";
export type { Media } from "./generated/Media";
export type { Mode } from "./generated/Mode";
export type { Operation } from "./generated/Operation";
export type { OperationItem } from "./generated/OperationItem";
export type { PowerMode } from "./generated/PowerMode";
export type { PowerPlan } from "./generated/PowerPlan";
export type { PowerState } from "./generated/PowerState";
export type { Preview } from "./generated/Preview";
export type { PreviewItem } from "./generated/PreviewItem";
export type { ProcSample } from "./generated/ProcSample";
export type { ProcessClass } from "./generated/ProcessClass";
export type { ProcessInfo } from "./generated/ProcessInfo";
export type { Reading } from "./generated/Reading";
export type { Reason } from "./generated/Reason";
export type { RunningInfo } from "./generated/RunningInfo";
export type { Safety } from "./generated/Safety";
export type { Sample } from "./generated/Sample";
export type { Settings } from "./generated/Settings";
export type { SettingsView } from "./generated/SettingsView";
export type { Severity } from "./generated/Severity";
export type { SignIn } from "./generated/SignIn";
export type { SignatureInfo } from "./generated/SignatureInfo";
export type { SignatureStatus } from "./generated/SignatureStatus";
export type { StartupBefore } from "./generated/StartupBefore";
export type { StartupChange } from "./generated/StartupChange";
export type { StartupItem } from "./generated/StartupItem";
export type { StartupPreview } from "./generated/StartupPreview";
export type { StartupReport } from "./generated/StartupReport";
export type { StartupSource } from "./generated/StartupSource";
export type { StartupTrigger } from "./generated/StartupTrigger";
export type { StorageCategory } from "./generated/StorageCategory";
export type { StorageKind } from "./generated/StorageKind";
export type { StorageReport } from "./generated/StorageReport";
export type { StorageStatus } from "./generated/StorageStatus";
export type { Thresholds } from "./generated/Thresholds";
export type { TrendPoint } from "./generated/TrendPoint";
export type { VirtualDisk } from "./generated/VirtualDisk";
export type { WindowsHealth } from "./generated/WindowsHealth";
export type { WslDistro } from "./generated/WslDistro";
export type { WslInfo } from "./generated/WslInfo";

// Names the interface uses for remediation types.
export type { PreviewItem as CleanupFile } from "./generated/PreviewItem";
export type { Preview as CleanupPreview } from "./generated/Preview";
export type { Operation as CleanupOperation } from "./generated/Operation";
export type { Reason as CleanupReason } from "./generated/Reason";
export type { OperationItem as CleanupItem } from "./generated/OperationItem";
export type { ChangeStatus as StartupChangeStatus } from "./generated/ChangeStatus";
export type { ChangeReason as StartupChangeReason } from "./generated/ChangeReason";

import type { Reading } from "./generated/Reading";

/** The value of a reading, or null when the sensor is unsupported or unavailable. */
export const readingValue = (r: Reading): number | null => (r.state === "value" ? r.value : null);
