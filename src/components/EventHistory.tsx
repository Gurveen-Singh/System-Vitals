import { useQuery } from "@tanstack/react-query";
import { api } from "../api/client";
import type { HealthEvent, HealthKind } from "../api/types";

const KIND: Record<HealthKind, string> = {
  appCrash: "Program crashed",
  appHang: "Program froze",
  blueScreen: "Blue screen",
  serviceFailedToStart: "Service failed to start",
  serviceCrashed: "Service stopped unexpectedly",
  driverFailed: "Driver failed to load",
  hardwareError: "Hardware error",
  diskError: "Disk error",
  fileSystemError: "File system error",
  updateFailed: "Windows update failed",
  storeAppUpdateFailed: "Store app update failed",
};

const when = (ms: number) =>
  new Date(ms).toLocaleString([], { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });

interface Group {
  kind: HealthKind;
  subject: string;
  events: HealthEvent[];
}

/** Same kind and subject together, most recent group first. Events arrive newest first. */
export function groupEvents(events: HealthEvent[]): Group[] {
  const groups = new Map<string, Group>();
  for (const e of events) {
    const key = `${e.kind}\u0000${e.subject}`;
    const g = groups.get(key) ?? { kind: e.kind, subject: e.subject, events: [] };
    g.events.push(e);
    groups.set(key, g);
  }
  return [...groups.values()];
}

function status(g: Group): string | null {
  if (g.kind === "storeAppUpdateFailed") return g.events[0].resolved ? "Installed later" : "Retried by the Store";
  if (g.kind === "updateFailed") return g.events[0].resolved ? "Installed later" : "Not installed since";
  return null;
}

export default function EventHistory() {
  const { data: h, isError, error } = useQuery({
    queryKey: ["windowsHealth"],
    queryFn: () => api.windowsHealth(false),
  });

  return (
    <section aria-labelledby="event-history" className="space-y-2">
      <h3 id="event-history" className="text-sm font-medium">Windows event history (last 30 days)</h3>
      {isError && <p role="alert" className="text-sm text-red-400">Could not read the event logs: {String(error)}</p>}
      {h && (
        <>
          {h.problems.length > 0 && (
            <ul role="alert" className="text-sm text-yellow-200">{h.problems.map((p) => <li key={p}>{p}</li>)}</ul>
          )}
          <p className="text-sm text-slate-400">
            {h.restartPending === null ? "Whether a restart is pending could not be read." : h.restartPending ? "A restart is waiting to finish updates." : "No restart is waiting for updates."}
          </p>
          {h.events.length === 0 ? (
            <p className="text-sm text-slate-400">No crashes, failures or errors recorded.</p>
          ) : (
            <table className="w-full text-sm">
              <thead className="text-left text-slate-400">
                <tr>
                  <th scope="col" className="py-1 font-normal">Event</th>
                  <th scope="col" className="py-1 font-normal">Concerning</th>
                  <th scope="col" className="py-1 font-normal">Times</th>
                  <th scope="col" className="py-1 font-normal">Latest</th>
                </tr>
              </thead>
              <tbody>
                {groupEvents(h.events).map((g) => (
                  <tr key={`${g.kind}:${g.subject}`} className="border-t border-slate-800 align-top">
                    <td className="py-1 pr-2">{KIND[g.kind]}</td>
                    <td className="py-1 pr-2 break-all">
                      {g.subject}
                      {g.events[0].detail && <span className="block text-xs text-slate-500">{g.events[0].detail}</span>}
                      {status(g) && <span className="block text-xs text-slate-500">{status(g)}</span>}
                    </td>
                    <td className="py-1 pr-2 tabular-nums">{g.events.length}</td>
                    <td className="py-1 whitespace-nowrap text-xs">{when(g.events[0].timeMs)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
          <p className="text-xs text-slate-500">
            Store app update failures are retried automatically and do not count as problems. Event text is
            recorded by other programs and shown as written.
          </p>
        </>
      )}
    </section>
  );
}
