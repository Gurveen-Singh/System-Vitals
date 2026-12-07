// Test fixtures only. The application never uses these values.
import type { ProcessInfo } from "./api/types";

export function makeProcess(over: Partial<ProcessInfo> & { pid: number }): ProcessInfo {
  return {
    parentPid: null,
    name: `p${over.pid}.exe`,
    exePath: null,
    pathFromService: false,
    cpuPercent: 0,
    memBytes: 0,
    diskReadBps: 0,
    diskWriteBps: 0,
    uptimeSecs: 0,
    signature: { status: "unavailable", publisher: null },
    services: [],
    class: "unknown",
    classReasons: [],
    ...over,
  };
}
