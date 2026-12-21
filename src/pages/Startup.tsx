import { useMemo, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { api } from "../api/client";
import type { StartupItem, StartupSource, StartupTrigger } from "../api/types";
import { fmtBytes } from "../components/Bits";
import TurnOffStartup, { canTurnOff } from "../components/TurnOffStartup";

const SOURCE: Record<StartupSource, string> = {
  runKeyUser: "Registry (you)",
  runKeyMachine: "Registry (all users)",
  startupFolderUser: "Startup folder (you)",
  startupFolderAllUsers: "Startup folder (all users)",
  scheduledTask: "Scheduled task",
  service: "Service",
};

const TRIGGER: Record<StartupTrigger, string> = {
  signIn: "At sign-in",
  startUp: "At start-up",
  automatic: "Automatic",
  automaticDelayed: "Automatic (delayed)",
};

const when = (ms: number) =>
  new Date(ms).toLocaleString([], { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });

const seconds = (ms: number) => `${(ms / 1000).toFixed(0)} s`;

function median(values: number[]): number | null {
  if (values.length === 0) return null;
  const v = [...values].sort((a, b) => a - b);
  return (v[Math.floor((v.length - 1) / 2)] + v[Math.floor(v.length / 2)]) / 2;
}

const clock = new Intl.DateTimeFormat(undefined, { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });

/** Whether it runs now, and what it has cost since it started. */
function running(i: StartupItem): { text: string; detail?: string } {
  const r = i.running;
  if (!r) return { text: "No" };
  if (r.memBytes === null) {
    return { text: "Yes", detail: "Cost cannot be measured (a shared or system process)" };
  }
  const parts = [fmtBytes(r.memBytes)];
  if (r.avgCpuPercent !== null) parts.push(`${r.avgCpuPercent < 0.1 ? "<0.1" : r.avgCpuPercent.toFixed(1)}% CPU on average`);
  const since = r.startedMs !== null ? `since ${clock.format(r.startedMs)}` : undefined;
  const cpu = r.cpuSeconds !== null ? `${r.cpuSeconds.toFixed(0)} s CPU time` : undefined;
  return { text: `Yes, ${parts.join(", ")}`, detail: [cpu, since].filter(Boolean).join(" ") || undefined };
}

export default function Startup() {
  const client = useQueryClient();
  const [showMicrosoft, setShowMicrosoft] = useState(false);
  const [showServices, setShowServices] = useState(false);
  const [reviewing, setReviewing] = useState<StartupItem | null>(null);
  const { data: r, isLoading, isFetching, isError, error } = useQuery({
    queryKey: ["startup"],
    queryFn: () => api.startup(false),
  });

  const refresh = () => client.fetchQuery({ queryKey: ["startup"], queryFn: () => api.startup(true) });

  const items = useMemo(
    () =>
      (r?.items ?? [])
        .filter((i) => (showMicrosoft || !i.microsoft) && (showServices || i.source !== "service"))
        .sort((a, b) => Number(b.enabled) - Number(a.enabled) || a.name.localeCompare(b.name)),
    [r, showMicrosoft, showServices],
  );

  const measured = (r?.signIns ?? []).flatMap((s) => (s.startupAfterMs === null ? [] : [s.startupAfterMs]));
  const typical = median(measured.slice(0, 5));
  const thirdPartyOn = (r?.items ?? []).filter((i) => i.enabled && !i.microsoft && i.source !== "service").length;

  return (
    <div className="space-y-6">
      <header className="flex items-center justify-between">
        <h2 className="text-xl font-semibold">Startup</h2>
        <div className="flex items-center gap-3 text-xs text-slate-500">
          {r && <span>Read {when(r.collectedMs)}</span>}
          <button onClick={refresh} disabled={isFetching} className="rounded bg-slate-800 px-3 py-1.5 text-sm text-slate-200 hover:bg-slate-700 disabled:opacity-50">
            {isFetching ? "Reading…" : "Refresh"}
          </button>
        </div>
      </header>
      {isLoading && <p>Reading startup items and sign-in history…</p>}
      {isError && <p role="alert" className="text-red-400">Could not read startup information: {String(error)}</p>}

      {r && (
        <>
          {r.problems.length > 0 && (
            <ul role="alert" className="rounded border border-yellow-800 p-3 text-sm text-yellow-200">
              {r.problems.map((p) => <li key={p}>{p}</li>)}
            </ul>
          )}

          <section className="grid grid-cols-2 gap-3 lg:grid-cols-4">
            <Stat label="Last start-up" value={r.boots[0] ? when(r.boots[0]) : "Not recorded"} />
            <Stat
              label="Sign-in to startup programs"
              value={typical === null ? "Not measured" : seconds(typical)}
              note={typical === null ? undefined : `Median of last ${Math.min(5, measured.length)} sign-ins`}
            />
            <Stat label="Non-Microsoft programs that start" value={String(thirdPartyOn)} note="Enabled, excluding services" />
            <Stat
              label="Unexpected shutdowns"
              value={String(r.unexpectedShutdowns.length)}
              note={r.unexpectedShutdowns[0] ? `Last 30 days; latest ${when(r.unexpectedShutdowns[0])}` : "Last 30 days"}
            />
          </section>
          <p className="text-xs text-slate-500">
            Time from switching on to the sign-in screen is not shown: Windows only records it in a log that needs
            administrator rights.
          </p>

          <section>
            <h3 className="mb-2 text-sm font-medium">Recent sign-ins</h3>
            {r.signIns.length === 0 ? (
              <p className="text-sm text-slate-500">No sign-ins recorded in the last 30 days.</p>
            ) : (
              <ul className="flex flex-wrap gap-2 text-sm">
                {r.signIns.slice(0, 10).map((s) => (
                  <li key={s.atMs} className="rounded border border-slate-800 bg-slate-900 px-2 py-1">
                    {when(s.atMs)}: {s.startupAfterMs === null ? "not measured" : seconds(s.startupAfterMs)}
                  </li>
                ))}
              </ul>
            )}
          </section>

          <section>
            <div className="mb-2 flex flex-wrap items-center justify-between gap-2">
              <h3 className="text-sm font-medium">What starts automatically</h3>
              <div className="flex gap-4 text-sm">
                <label className="flex items-center gap-1">
                  <input type="checkbox" checked={showMicrosoft} onChange={(e) => setShowMicrosoft(e.target.checked)} />
                  Show Microsoft items
                </label>
                <label className="flex items-center gap-1">
                  <input type="checkbox" checked={showServices} onChange={(e) => setShowServices(e.target.checked)} />
                  Show services
                </label>
              </div>
            </div>
            {items.length === 0 ? (
              <p className="text-sm text-slate-500">Nothing to show with these filters.</p>
            ) : (
              <div className="max-h-[55vh] overflow-auto rounded border border-slate-800">
                <table className="w-full text-sm">
                  <thead className="sticky top-0 bg-slate-900 text-left text-slate-400">
                    <tr>
                      <th scope="col" className="px-2 py-1 font-normal">Name</th>
                      <th scope="col" className="px-2 py-1 font-normal">Starts</th>
                      <th scope="col" className="px-2 py-1 font-normal">Status</th>
                      <th scope="col" className="px-2 py-1 font-normal">Publisher</th>
                      <th scope="col" className="px-2 py-1 font-normal" title="Memory now; processor use averaged since it started">Running now</th>
                      <th scope="col" className="px-2 py-1 font-normal"><span className="sr-only">Action</span></th>
                    </tr>
                  </thead>
                  <tbody>
                    {items.map((i) => (
                      <tr key={`${i.source}:${i.name}`} className="border-t border-slate-800 align-top">
                        <td className="px-2 py-1">
                          {i.name}
                          <span className="block max-w-md truncate text-xs text-slate-500" title={i.command}>{i.command}</span>
                        </td>
                        <td className="px-2 py-1 text-xs">{TRIGGER[i.trigger]}<span className="block text-slate-500">{SOURCE[i.source]}</span></td>
                        <td className={`px-2 py-1 text-xs ${i.enabled ? "text-slate-200" : "text-slate-500"}`}>{i.enabled ? "On" : "Off"}</td>
                        <td className="px-2 py-1 text-xs">
                          {i.signature.publisher ?? "Unknown"}
                          {i.signature.status !== "trusted" && <span className="block text-slate-500">Not verified ({i.signature.status})</span>}
                        </td>
                        <td className="px-2 py-1 text-xs">
                          {running(i).text}
                          {running(i).detail && <span className="block text-slate-500">{running(i).detail}</span>}
                        </td>
                        <td className="px-2 py-1 text-right text-xs">
                          {canTurnOff(i) && (
                            <button
                              onClick={() => setReviewing(i)}
                              aria-label={`Turn off ${i.name}`}
                              className="rounded bg-slate-800 px-2 py-1 hover:bg-slate-700"
                            >
                              Turn off…
                            </button>
                          )}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
            {reviewing && (
              <TurnOffStartup key={`${reviewing.source}:${reviewing.name}`} item={reviewing} onClose={() => setReviewing(null)} />
            )}
            <p className="mt-2 text-xs text-slate-500">
              You can turn off your own startup programs here, after reviewing and approving each one. Items for all
              users, scheduled tasks and services are shown but cannot be changed from System Vitals yet.
            </p>
          </section>
        </>
      )}
    </div>
  );
}

function Stat({ label, value, note }: { label: string; value: string; note?: string }) {
  return (
    <div className="rounded-lg border border-slate-800 bg-slate-900 p-4">
      <div className="text-xs uppercase tracking-wide text-slate-400">{label}</div>
      <div className="mt-1 text-xl font-semibold tabular-nums">{value}</div>
      {note && <div className="text-xs text-slate-500">{note}</div>}
    </div>
  );
}
