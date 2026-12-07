import { useQuery } from "@tanstack/react-query";
import { CartesianGrid, Line, LineChart, ResponsiveContainer, Tooltip, XAxis, YAxis } from "recharts";
import { api } from "../api/client";
import { readingValue } from "../api/types";
import { Metric, SeverityBadge } from "../components/Bits";
import { useUi } from "../store";

export default function Dashboard() {
  const setPage = useUi((s) => s.setPage);
  const live = useQuery({ queryKey: ["sample"], queryFn: api.currentSample, refetchInterval: 2000 });
  const hist = useQuery({ queryKey: ["history"], queryFn: () => api.history(180), refetchInterval: 10000 });
  const report = useQuery({ queryKey: ["report"], queryFn: api.report, refetchInterval: 15000 });

  const s = live.data;
  const memUsedPct = s && s.memTotalBytes ? 100 - (s.memAvailableBytes * 100) / s.memTotalBytes : null;
  const chart = (hist.data ?? []).map((x) => ({
    t: new Date(x.tsMs).toLocaleTimeString(),
    cpu: x.cpuPercent,
    mem: x.memTotalBytes ? 100 - (x.memAvailableBytes * 100) / x.memTotalBytes : 0,
  }));
  const r = report.data;

  return (
    <div className="space-y-6">
      <header className="flex items-end justify-between">
        <h2 className="text-xl font-semibold">Dashboard</h2>
        <div className="text-right">
          <div className="text-xs uppercase text-slate-400">Health score</div>
          <div className="text-4xl font-bold tabular-nums">
            {r?.overall == null ? <span className="text-slate-500 text-lg">Collecting data…</span> : Math.round(r.overall)}
          </div>
          {r && <div className="text-xs text-slate-500">{r.samplesAnalyzed} samples over {Math.round(r.windowSecs / 60)} min</div>}
        </div>
      </header>

      {live.isError && <p role="alert" className="text-red-400">Could not read system metrics: {String(live.error)}</p>}

      <section className="grid grid-cols-2 gap-3 lg:grid-cols-4">
        <Metric label="CPU" value={s?.cpuPercent ?? null} />
        <Metric label="Memory in use" value={memUsedPct} note="Includes reclaimable cache" />
        <Metric label="Disk active" value={s ? readingValue(s.diskActivePercent) : null} />
        <Metric label="Disk latency" value={s ? readingValue(s.diskLatencyMs) : null} unit=" ms" />
        <Metric label="Pages read/s" value={s ? readingValue(s.hardFaultsPerSec) : null} unit="" note="Paging and mapped-file reads" />
        <Metric label="CPU clock" value={s ? readingValue(s.cpuFreqPercent) : null} note="% of nominal" />
        <Metric label="CPU temp" value={s ? readingValue(s.cpuTempC) : null} unit=" °C" />
        <Metric label="System drive free" value={s ? readingValue(s.systemFreePercent) : null} />
      </section>

      <section className="rounded-lg border border-slate-800 bg-slate-900 p-4">
        <h3 className="mb-2 text-sm font-medium">CPU and memory (recent history)</h3>
        <div className="h-56">
          {chart.length < 2 ? (
            <p className="text-sm text-slate-500">History is still being collected.</p>
          ) : (
            <ResponsiveContainer>
              <LineChart data={chart}>
                <CartesianGrid stroke="#1e293b" />
                <XAxis dataKey="t" tick={{ fill: "#94a3b8", fontSize: 11 }} minTickGap={40} />
                <YAxis domain={[0, 100]} tick={{ fill: "#94a3b8", fontSize: 11 }} />
                <Tooltip contentStyle={{ background: "#0f172a", border: "1px solid #334155" }} />
                <Line type="monotone" dataKey="cpu" name="CPU %" stroke="#38bdf8" dot={false} isAnimationActive={false} />
                <Line type="monotone" dataKey="mem" name="Memory %" stroke="#a78bfa" dot={false} isAnimationActive={false} />
              </LineChart>
            </ResponsiveContainer>
          )}
        </div>
      </section>

      <section>
        <div className="mb-2 flex items-center justify-between">
          <h3 className="text-sm font-medium">Top findings</h3>
          <button className="text-sm text-sky-400 hover:underline" onClick={() => setPage("diagnostics")}>View all</button>
        </div>
        {r && r.findings.length === 0 && (
          <p className="text-sm text-slate-400">
            {r.overall == null ? "Not enough data yet to make a diagnosis." : "No sustained problems detected in the observed window."}
          </p>
        )}
        <ul className="space-y-2">
          {r?.findings.slice(0, 3).map((f) => (
            <li key={f.id} className="flex items-center justify-between rounded border border-slate-800 bg-slate-900 p-3">
              <span>{f.title}</span>
              <SeverityBadge s={f.severity} />
            </li>
          ))}
        </ul>
      </section>
    </div>
  );
}
