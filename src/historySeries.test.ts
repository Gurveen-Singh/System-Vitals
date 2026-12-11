import { describe, expect, it } from "vitest";
import { GAP_MS, timeFormatter, toChartRows } from "./historySeries";

const at = (tsMs: number) => ({ tsMs, cpuPercent: 10, memUsedPercent: 50 });
const noon = new Date(2026, 11, 7, 12, 0, 0).getTime();

describe("toChartRows", () => {
  it("leaves regular samples untouched", () => {
    const { rows, gaps } = toChartRows([at(noon), at(noon + 30_000), at(noon + 30_000 + GAP_MS)]);
    expect(rows).toHaveLength(3);
    expect(gaps).toEqual([]);
  });

  it("breaks the line where the app was not collecting", () => {
    const { rows, gaps } = toChartRows([at(noon), at(noon + 3_600_000)]);
    expect(rows.map((r) => r.cpu)).toEqual([10, null, 10]);
    expect(gaps).toEqual([noon + 1]);
  });

  it("also breaks on a backwards clock step", () => {
    expect(toChartRows([at(noon), at(noon - 3_600_000)]).gaps).toHaveLength(1);
  });
});

describe("timeFormatter", () => {
  it("adds the date only when more than one day is shown", () => {
    const oneDay = timeFormatter([at(noon), at(noon + 60_000)])(noon);
    const twoDays = timeFormatter([at(noon - 86_400_000), at(noon)])(noon);
    expect(twoDays.length).toBeGreaterThan(oneDay.length);
    expect(twoDays.endsWith(oneDay)).toBe(true);
  });

  it("matches the browser's own time and date formatting", () => {
    const t = noon + 123_456;
    const format = timeFormatter([at(noon - 86_400_000), at(noon)]);
    const expected = `${new Date(t).toLocaleDateString([], { day: "numeric", month: "short" })} ${new Date(t).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}`;
    expect(format(t)).toBe(expected);
    expect(format(t)).toBe(expected); // remembered value
  });
});
