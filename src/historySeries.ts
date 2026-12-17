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

// Creating a formatter is expensive, and the chart formats a label for every point on each redraw
// to decide which labels fit. Formatters are made once and labels remembered.
const TIME = new Intl.DateTimeFormat(undefined, { hour: "2-digit", minute: "2-digit" });
const DATE = new Intl.DateTimeFormat(undefined, { day: "numeric", month: "short" });
const labels = new Map<string, string>();
const MAX_LABELS = 4000;

/** Time of day, with the date added when the data covers more than one day. */
export function timeFormatter(points: { tsMs: number }[]): (tsMs: number) => string {
  // Earliest and latest rather than first and last: a clock change can put points out of order.
  const times = points.map((p) => p.tsMs);
  const multiDay =
    times.length > 0 &&
    new Date(Math.min(...times)).toDateString() !== new Date(Math.max(...times)).toDateString();
  return (tsMs) => {
    const key = `${multiDay ? "d" : "t"}${tsMs}`;
    let label = labels.get(key);
    if (label === undefined) {
      const time = TIME.format(tsMs);
      label = multiDay ? `${DATE.format(tsMs)} ${time}` : time;
      if (labels.size >= MAX_LABELS) labels.clear();
      labels.set(key, label);
    }
    return label;
  };
}
