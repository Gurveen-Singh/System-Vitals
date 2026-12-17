import type { TrendPoint } from "./api/types";

/** Buckets the backend makes for one range; keep equal to TREND_POINTS in lib.rs. */
export const TREND_POINTS = 240;

export interface TrendRow {
  tsMs: number;
  cpu: number | null;
  cpuMax: number | null;
  mem: number | null;
  disk: number | null;
  gpu: number | null;
}

const empty = (tsMs: number): TrendRow => ({ tsMs, cpu: null, cpuMax: null, mem: null, disk: null, gpu: null });

/** Chart rows; an empty row where buckets are missing, so lines break instead of bridging the gap. */
export function toTrendRows(points: TrendPoint[], hours: number): TrendRow[] {
  const bucketMs = (hours * 3_600_000) / TREND_POINTS;
  const rows: TrendRow[] = [];
  points.forEach((p, i) => {
    const previous = points[i - 1];
    if (previous && p.tsMs - previous.tsMs > bucketMs * 1.5) rows.push(empty(previous.tsMs + bucketMs));
    rows.push({ tsMs: p.tsMs, cpu: p.cpuAvg, cpuMax: p.cpuMax, mem: p.memUsedAvg, disk: p.diskActiveAvg, gpu: p.gpuAvg });
  });
  return rows;
}

/** The highest CPU peak and when it was, for the summary line. */
export function peak(points: TrendPoint[]): TrendPoint | null {
  return points.reduce<TrendPoint | null>((best, p) => (best === null || p.cpuMax > best.cpuMax ? p : best), null);
}

/** Share of the range that has saved samples, 0-1. */
export function coverage(points: TrendPoint[]): number {
  return Math.min(1, points.length / TREND_POINTS);
}
