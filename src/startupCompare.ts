import type { StartupChange, StartupReport } from "./api/types";

const mb = (b: number) => `${Math.round(b / 1048576)} MB`;
const secs = (ms: number) => `${Math.round(ms / 1000)} s`;

/** Before and after a startup program was turned off, once a sign-in has happened since. */
export function startupComparison(c: StartupChange, report: StartupReport | undefined): string[] {
  const b = c.before;
  if (!b || c.status !== "turnedOff") return [];
  const was = [b.running ? `running${b.memBytes !== null ? `, ${mb(b.memBytes)}` : ""}` : "not running"];
  if (b.avgCpuPercent !== null && b.running) was.push(`${b.avgCpuPercent.toFixed(1)}% CPU on average`);
  const lines = [`Before: ${was.join(", ")}${b.signInMs !== null ? `; sign-in to startup programs ${secs(b.signInMs)}` : ""}.`];
  const after = (report?.signIns ?? []).filter((s) => s.atMs > c.createdMs);
  if (!report || after.length === 0) {
    lines.push("The comparison appears after your next sign-in.");
    return lines;
  }
  const item = report.items.find((i) => i.source === c.source && i.name.toLowerCase() === c.name.toLowerCase());
  const run = item?.running;
  const now = run
    ? `running again${run.memBytes !== null ? `, ${mb(run.memBytes)}` : ""} (it may be started another way, or by you)`
    : "not running";
  const measured = after.flatMap((s) => (s.startupAfterMs === null ? [] : [s.startupAfterMs])).sort((x, y) => x - y);
  const signIn = measured.length > 0 ? `; sign-in to startup programs ${secs(measured[Math.floor(measured.length / 2)])}` : "";
  lines.push(`After ${after.length} sign-in${after.length === 1 ? "" : "s"}: ${now}${signIn}.`);
  if (measured.length > 0 && b.signInMs !== null) {
    lines.push("Sign-in time also depends on updates and other programs; one sign-in is not proof either way.");
  }
  return lines;
}
