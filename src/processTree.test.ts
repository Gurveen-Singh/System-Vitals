import { describe, expect, it } from "vitest";
import { buildTree } from "./processTree";
import { makeProcess as p } from "./testData";

const byPidAsc = (a: { pid: number }, b: { pid: number }) => a.pid - b.pid;
const shape = (rows: ReturnType<typeof buildTree>) => rows.map((r) => `${r.depth}:${r.proc.pid}`);

const procs = [
  p({ pid: 1, uptimeSecs: 100 }),
  p({ pid: 2, parentPid: 1, uptimeSecs: 50 }),
  p({ pid: 3, parentPid: 2, uptimeSecs: 10, name: "needle.exe" }),
  p({ pid: 4, parentPid: 1, uptimeSecs: 20 }),
];

describe("buildTree", () => {
  it("nests children under parents", () => {
    expect(shape(buildTree(procs, byPidAsc))).toEqual(["0:1", "1:2", "2:3", "1:4"]);
  });

  it("hides descendants of collapsed processes", () => {
    expect(shape(buildTree(procs, byPidAsc, new Set([2])))).toEqual(["0:1", "1:2", "1:4"]);
  });

  it("keeps ancestors of matches, even when collapsed", () => {
    const rows = buildTree(procs, byPidAsc, new Set([2]), (x) => x.name === "needle.exe");
    expect(shape(rows)).toEqual(["0:1", "1:2", "2:3"]);
  });

  it("treats a missing parent or a reused parent id as a root", () => {
    const rows = buildTree(
      [
        p({ pid: 5, parentPid: 999 }),
        p({ pid: 6, uptimeSecs: 5 }),
        p({ pid: 7, parentPid: 6, uptimeSecs: 500 }),
      ],
      byPidAsc,
    );
    expect(shape(rows)).toEqual(["0:5", "0:6", "0:7"]);
  });

  it("does not lose or loop on processes that name each other as parent", () => {
    const rows = buildTree([p({ pid: 8, parentPid: 9 }), p({ pid: 9, parentPid: 8 })], byPidAsc);
    expect(rows.map((r) => r.proc.pid).sort()).toEqual([8, 9]);
  });
});
