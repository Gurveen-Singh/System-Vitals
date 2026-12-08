import type { HistoryPoint } from "./api/types";

/** Saved samples are about 30 s apart (up to 60 s at long intervals); more than this is a gap. */
export const GAP_MS = 90_000;

export interface ChartRow {
  tsMs: number;
  cpu: number | null;
  mem: number | null;
}

/** Inserts an empty row wherever data is missing, so lines break instead of bridging the gap. */
export function toChartRows(points: HistoryPoint[]): { rows: ChartRow[]; gaps: number[] } {
  const rows: ChartRow[] = [];
  const gaps: number[] = [];
  points.forEach((p, i) => {
    const previous = points[i - 1];
    if (previous && Math.abs(p.tsMs - previous.tsMs) > GAP_MS) {
      const at = previous.tsMs + 1;
      rows.push({ tsMs: at, cpu: null, mem: null });
      gaps.push(at);
    }
    rows.push({ tsMs: p.tsMs, cpu: p.cpuPercent, mem: p.memUsedPercent });
  });
  return { rows, gaps };
}

/** Time of day, with the date added when the data covers more than one day. */
export function timeFormatter(points: HistoryPoint[]): (tsMs: number) => string {
  const days = new Set(points.map((p) => new Date(p.tsMs).toDateString()));
  return (tsMs) => {
    const d = new Date(tsMs);
    const time = d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
    return days.size > 1 ? `${d.toLocaleDateString([], { day: "numeric", month: "short" })} ${time}` : time;
  };
}
