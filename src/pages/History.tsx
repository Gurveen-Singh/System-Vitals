import { lazy, Suspense, useMemo, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { api } from "../api/client";
import { timeFormatter } from "../historySeries";
import { coverage, peak, toTrendRows } from "../trendSeries";

const TrendChart = lazy(() => import("../components/TrendChart"));

const RANGES = [
  { hours: 1, label: "Last hour" },
  { hours: 24, label: "Last 24 hours" },
  { hours: 24 * 7, label: "Last 7 days" },
];

const when = new Intl.DateTimeFormat(undefined, { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });

export default function History() {
  const [hours, setHours] = useState(24);
  const retention = useQuery({ queryKey: ["settings"], queryFn: api.settings }).data?.settings.retentionDays;
  // Saved samples arrive every 30 s; once a minute is enough, and polling pauses while minimized.
  const { data, isLoading, isError, error, dataUpdatedAt } = useQuery({
    queryKey: ["trend", hours],
    queryFn: () => api.trend(hours),
    refetchInterval: 60_000,
  });
  // When the data was read; the chart is only drawn once there is data.
  const to = dataUpdatedAt;
  const from = to - hours * 3_600_000;
  const points = useMemo(() => data ?? [], [data]);
  const rows = useMemo(() => toTrendRows(points, hours), [points, hours]);
  const format = useMemo(() => timeFormatter([{ tsMs: from }, { tsMs: to }]), [from, to]);
  const top = peak(points);
  const share = coverage(points);

  return (
    <div className="space-y-6">
      <header className="flex flex-wrap items-center justify-between gap-3">
        <h2 className="text-xl font-semibold">History</h2>
        <div role="group" aria-label="Range" className="flex gap-2">
          {RANGES.map((r) => (
            <button
              key={r.hours}
              onClick={() => setHours(r.hours)}
              aria-pressed={hours === r.hours}
              className={`rounded px-3 py-1.5 text-sm ${hours === r.hours ? "bg-sky-700 text-white" : "bg-slate-800 text-slate-300 hover:bg-slate-700"}`}
            >
              {r.label}
            </button>
          ))}
        </div>
      </header>

      {isLoading && <p>Reading saved history…</p>}
      {isError && <p role="alert" className="text-red-400">Could not read history: {String(error)}</p>}

      {data && (
        <>
          {points.length === 0 ? (
            <p className="text-sm text-slate-400">Nothing saved in this range. History is saved while System Vitals runs.</p>
          ) : (
            <>
              <p className="text-sm text-slate-300">
                {top && `Highest CPU: ${top.cpuMax.toFixed(0)}% around ${when.format(top.tsMs)}. `}
                Data covers about {Math.max(1, Math.round(share * 100))}% of this range; the rest is when System Vitals
                was not running.
              </p>
              <section className="rounded-lg border border-slate-800 bg-slate-900 p-4">
                <Suspense fallback={<p className="h-72 text-sm text-slate-500">Loading chart…</p>}>
                  <TrendChart rows={rows} format={format} from={from} to={to} />
                </Suspense>
                <p className="mt-1 text-xs text-slate-500">
                  Averages per {hours === 1 ? "15 seconds" : hours === 24 ? "6 minutes" : "42 minutes"}, with the CPU peak
                  shown faintly. <span className="text-sky-400">CPU</span> · <span className="text-violet-400">Memory in use</span> ·{" "}
                  <span className="text-amber-400">Disk active</span> · <span className="text-emerald-400">GPU</span>. Gaps are times
                  without data.
                </p>
              </section>
            </>
          )}
          {retention !== undefined && (
            <p className="text-xs text-slate-500">History is kept for {retention} days (Settings).</p>
          )}
        </>
      )}
    </div>
  );
}
