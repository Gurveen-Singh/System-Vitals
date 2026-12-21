import { expect, it } from "vitest";
import type { StartupChange, StartupItem, StartupReport } from "./api/types";
import { startupComparison } from "./startupCompare";

const change: StartupChange = {
  id: 1, createdMs: 1000, source: "runKeyUser", name: "Chat", status: "turnedOff", reason: null,
  before: { running: true, memBytes: 300 * 1048576, avgCpuPercent: 2.5, signInMs: 41_000 },
};
const report = (signIns: StartupReport["signIns"], items: StartupItem[] = []): StartupReport => ({
  collectedMs: 0, items, signIns, boots: [], unexpectedShutdowns: [], problems: [],
});

it("waits for a sign-in after the change", () => {
  expect(startupComparison(change, report([{ atMs: 500, startupAfterMs: 30_000 }]))).toEqual([
    "Before: running, 300 MB, 2.5% CPU on average; sign-in to startup programs 41 s.",
    "The comparison appears after your next sign-in.",
  ]);
});

it("compares after the next sign-in", () => {
  const lines = startupComparison(change, report([{ atMs: 5000, startupAfterMs: 33_000 }]));
  expect(lines[1]).toBe("After 1 sign-in: not running; sign-in to startup programs 33 s.");
  expect(lines[2]).toMatch(/not proof/);
});

it("says when the program is running again", () => {
  const item = {
    source: "runKeyUser", name: "chat", running: { processes: 1, memBytes: 290 * 1048576 },
  } as unknown as StartupItem;
  expect(startupComparison(change, report([{ atMs: 5000, startupAfterMs: null }], [item]))[1]).toMatch(/running again, 290 MB/);
});

it("shows nothing without measurements or once turned back on", () => {
  expect(startupComparison({ ...change, before: null }, undefined)).toEqual([]);
  expect(startupComparison({ ...change, status: "turnedOn" }, undefined)).toEqual([]);
});
