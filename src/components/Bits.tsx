import type { Reading, Severity } from "../api/types";
import { readingValue } from "../api/types";

export function Metric({ label, value, unit = "%", note }: { label: string; value: number | null; unit?: string; note?: string }) {
  return (
    <div className="rounded-lg border border-slate-800 bg-slate-900 p-4">
      <div className="text-xs uppercase tracking-wide text-slate-400">{label}</div>
      <div className="mt-1 text-2xl font-semibold tabular-nums">
        {value === null ? <span className="text-slate-500">N/A</span> : `${value.toFixed(1)}${unit}`}
      </div>
      {value === null && <div className="text-xs text-slate-500">Not available on this system</div>}
      {note && value !== null && <div className="text-xs text-slate-500">{note}</div>}
    </div>
  );
}

export const fmtReading = (r: Reading) => readingValue(r);

const SEV: Record<Severity, string> = {
  critical: "bg-red-900 text-red-100",
  high: "bg-orange-900 text-orange-100",
  moderate: "bg-yellow-900 text-yellow-100",
  low: "bg-sky-900 text-sky-100",
  informational: "bg-slate-800 text-slate-300",
};

export function SeverityBadge({ s }: { s: Severity }) {
  return <span className={`rounded px-2 py-0.5 text-xs font-medium capitalize ${SEV[s]}`}>{s}</span>;
}

export const fmtBytes = (b: number) => {
  const u = ["B", "KB", "MB", "GB", "TB"];
  let i = 0;
  let v = b;
  while (v >= 1024 && i < u.length - 1) { v /= 1024; i++; }
  return `${v.toFixed(i === 0 ? 0 : 1)} ${u[i]}`;
};
