import type { Settings, Thresholds } from "./api/types";

type Key = "sampleIntervalSecs" | "retentionDays" | keyof Thresholds;

export interface Field {
  key: Key;
  label: string;
  help: string;
  /** Shown value = stored value × scale. */
  scale?: number;
}

// cpuHotC is not offered: no temperature sensor is read yet, so it would have no effect.
export const SECTIONS: { title: string; fields: Field[] }[] = [
  {
    title: "Monitoring",
    fields: [
      { key: "sampleIntervalSecs", label: "Sampling interval (seconds)", help: "2–30. Longer intervals use less CPU." },
      { key: "retentionDays", label: "History retention (days)", help: "1–30. Older samples are deleted at the next hourly cleanup." },
    ],
  },
  {
    title: "What counts as sustained",
    fields: [
      { key: "windowSecs", label: "Analysis window (seconds)", help: "60–3600. How far back the saturation rules look." },
      { key: "minSamples", label: "Minimum samples", help: "6–120. No diagnosis with fewer than this." },
      { key: "sustainedFraction", label: "Share of samples over the limit (%)", help: "50–100.", scale: 100 },
    ],
  },
  {
    title: "CPU and memory",
    fields: [
      { key: "cpuHighPercent", label: "High CPU (%)", help: "50–100." },
      { key: "cpuThrottleFreqPercent", label: "Reduced clock (% of nominal)", help: "20–100." },
      { key: "programCpuPercent", label: "Single program CPU (%)", help: "5–90. Share of the whole processor." },
      { key: "vmMemoryPercent", label: "WSL / virtual machine memory (%)", help: "5–90. Share of physical memory." },
      { key: "memLowAvailablePercent", label: "Low available memory (%)", help: "1–50." },
      { key: "hardFaultsHigh", label: "Heavy paging (pages read per second)", help: "10–100000." },
      { key: "leakGrowthBytesPerMin", label: "Memory growth (MB per minute)", help: "1–2048. Used by the leak rule.", scale: 1 / 1048576 },
    ],
  },
  {
    title: "Startup",
    fields: [
      { key: "signinSlowSecs", label: "Slow sign-in (seconds)", help: "5–300. Median of recent sign-ins." },
      { key: "startupItemsMany", label: "Many startup programs", help: "1–100. Enabled non-Microsoft programs." },
      { key: "appCrashesMany", label: "Repeated program crashes (30 days)", help: "1–100. Crashes or freezes of one program." },
    ],
  },
  {
    title: "Developer",
    fields: [
      { key: "devServersMany", label: "Development servers at once", help: "1–50." },
      { key: "virtualDiskLargeGb", label: "Large WSL or Docker virtual disk (GB)", help: "1–4000." },
    ],
  },
  {
    title: "Storage",
    fields: [
      { key: "diskBusyPercent", label: "Busy disk (%)", help: "50–100." },
      { key: "diskLatencyMs", label: "Slow disk latency (ms)", help: "5–2000." },
      { key: "diskQueue", label: "Long disk queue", help: "1–100." },
      { key: "reclaimableGb", label: "Reclaimable space worth reporting (GB)", help: "0.5–1000. Needs a storage scan." },
      { key: "freeSpaceLowPercent", label: "Low free space (%)", help: "1–50." },
    ],
  },
];

const FIELDS = SECTIONS.flatMap((s) => s.fields);
const INTEGERS: ReadonlySet<Key> = new Set(["sampleIntervalSecs", "retentionDays", "windowSecs", "minSamples", "startupItemsMany", "appCrashesMany", "devServersMany"]);

export type Draft = Partial<Record<Key, string>>;

const read = (s: Settings, k: Key): number =>
  k === "sampleIntervalSecs" || k === "retentionDays" ? s[k] : s.thresholds[k];

export function toDraft(s: Settings): Draft {
  return Object.fromEntries(
    FIELDS.map((f) => [f.key, String(Number((read(s, f.key) * (f.scale ?? 1)).toFixed(2)))]),
  );
}

/** Applies the draft on top of `base`, or explains which field is unusable. Ranges are checked by the backend. */
export function fromDraft(draft: Draft, base: Settings): { settings: Settings } | { error: string } {
  const settings: Settings = { ...base, thresholds: { ...base.thresholds } };
  const shown = toDraft(base);
  for (const f of FIELDS) {
    const text = (draft[f.key] ?? "").trim();
    // Keep the exact stored value for untouched fields, avoiding rounding drift.
    if (text === shown[f.key]) continue;
    const n = Number(text);
    if (text === "" || !Number.isFinite(n)) return { error: `${f.label}: enter a number` };
    if (INTEGERS.has(f.key) && !(Number.isInteger(n) && n >= 0)) {
      return { error: `${f.label}: enter a whole number` };
    }
    const value = n / (f.scale ?? 1);
    if (f.key === "sampleIntervalSecs" || f.key === "retentionDays") settings[f.key] = value;
    else settings.thresholds[f.key] = value;
  }
  return { settings };
}
