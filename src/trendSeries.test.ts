import { expect, it } from "vitest";
import type { TrendPoint } from "./api/types";
import { coverage, peak, toTrendRows } from "./trendSeries";

const p = (tsMs: number, cpuMax: number): TrendPoint => ({
  tsMs, samples: 1, cpuAvg: cpuMax / 2, cpuMax, memUsedAvg: 50, memUsedMax: 60, diskActiveAvg: null, gpuAvg: 3,
});

it("breaks the line where buckets are missing", () => {
  const bucket = 15_000; // 1 h over 240 buckets
  const rows = toTrendRows([p(0, 10), p(bucket, 20), p(bucket * 10, 30)], 1);
  expect(rows.map((r) => r.cpuMax)).toEqual([10, 20, null, 30]);
  expect(rows[2].tsMs).toBe(bucket * 2);
});

it("finds the peak and the share of the range with data", () => {
  expect(peak([p(0, 10), p(1, 90), p(2, 40)])?.tsMs).toBe(1);
  expect(peak([])).toBeNull();
  expect(coverage([p(0, 1)])).toBeCloseTo(1 / 240);
});
