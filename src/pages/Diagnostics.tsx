import { useQuery } from "@tanstack/react-query";
import { api } from "../api/client";
import { SeverityBadge } from "../components/Bits";
import EventHistory from "../components/EventHistory";

export default function Diagnostics() {
  const { data: r, isLoading, isError, error, refetch, isFetching } = useQuery({
    queryKey: ["report"],
    queryFn: api.report,
    refetchInterval: 15000,
  });

  return (
    <div className="space-y-6">
      <header className="flex items-center justify-between">
        <h2 className="text-xl font-semibold">Diagnostic Center</h2>
        <button
          onClick={() => refetch()}
          disabled={isFetching}
          className="rounded bg-slate-800 px-3 py-1.5 text-sm hover:bg-slate-700 disabled:opacity-50"
        >
          {isFetching ? "Analyzing…" : "Re-analyze"}
        </button>
      </header>
      {isLoading && <p>Analyzing…</p>}
      {isError && <p role="alert" className="text-red-400">Analysis failed: {String(error)}</p>}

      {r && (
        <>
          {r.checksPending && (
            <p role="status" className="text-sm text-slate-300">
              Startup and Windows event-log checks are still running; their findings will appear shortly.
            </p>
          )}
          <p className="text-xs text-slate-500">
            {r.baselineSamples > 0
              ? `Also compared with ${r.baselineSamples} saved samples of this computer's usual behaviour.`
              : "No usual-behaviour comparison yet: it needs about two hours of saved history older than the last hour."}
          </p>
          <section aria-label="Category scores" className="grid grid-cols-2 gap-3 lg:grid-cols-4">
            {r.categories.filter((c) => c.weight > 0).map((c) => (
              <div key={c.category} className="rounded border border-slate-800 bg-slate-900 p-3">
                <div className="text-xs capitalize text-slate-400">{c.category}</div>
                <div className="text-xl font-semibold tabular-nums">
                  {c.score === null ? <span className="text-sm text-slate-500">No data (excluded)</span> : Math.round(c.score)}
                </div>
                <div className="text-xs text-slate-500">weight {Math.round(c.weight * 100)}%</div>
              </div>
            ))}
          </section>

          {r.findings.length === 0 && (
            <p className="text-slate-400">
              {r.overall === null
                ? "Not enough samples collected yet. Findings require a sustained observation window."
                : "No sustained problems detected."}
            </p>
          )}

          <ul className="space-y-4">
            {r.findings.map((f) => (
              <li key={f.id} className="rounded-lg border border-slate-800 bg-slate-900 p-4">
                <div className="flex items-start justify-between gap-3">
                  <div>
                    <h3 className="font-medium">{f.title}</h3>
                    <p className="text-xs text-slate-500">{f.id} · {f.category} · confidence {Math.round(f.confidence * 100)}%</p>
                  </div>
                  <SeverityBadge s={f.severity} />
                </div>
                <p className="mt-2 text-sm text-slate-300">{f.description}</p>
                <h4 className="mt-3 text-xs font-semibold uppercase text-slate-400">Evidence</h4>
                <ul className="list-disc pl-5 text-sm">{f.evidence.map((e, i) => <li key={i}>{e}</li>)}</ul>
                <h4 className="mt-3 text-xs font-semibold uppercase text-slate-400">Likely cause</h4>
                <p className="text-sm">{f.hypothesis}</p>
                {f.alternatives.length > 0 && (
                  <>
                    <h4 className="mt-3 text-xs font-semibold uppercase text-slate-400">Alternative explanations</h4>
                    <ul className="list-disc pl-5 text-sm">{f.alternatives.map((a, i) => <li key={i}>{a}</li>)}</ul>
                  </>
                )}
                {f.affectedProcesses.length > 0 && (
                  <p className="mt-3 text-sm"><span className="text-slate-400">Affected: </span>{f.affectedProcesses.join(", ")}</p>
                )}
                <h4 className="mt-3 text-xs font-semibold uppercase text-slate-400">Recommended actions</h4>
                <ul className="space-y-1 text-sm">
                  {f.fixes.map((x, i) => (
                    <li key={i}>
                      <span className="mr-2 rounded bg-slate-800 px-1.5 py-0.5 text-xs capitalize">{x.class}</span>
                      {x.summary}
                      <span className="block text-xs text-slate-500">
                        Risk: {x.risk} · {x.requiresAdmin ? "needs admin" : "no admin"} · {x.requiresRestart ? "restart needed" : "no restart"} · {x.reversible ? "reversible" : "not reversible"}
                      </span>
                    </li>
                  ))}
                </ul>
                <p className="mt-3 text-xs text-slate-500">Expected impact: {f.estimatedImpact}. Verify: {f.verification}.</p>
              </li>
            ))}
          </ul>
        </>
      )}
      <EventHistory />
    </div>
  );
}
