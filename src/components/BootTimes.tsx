import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { api } from "../api/client";

const when = new Intl.DateTimeFormat(undefined, { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });
const secs = (ms: number | null) => (ms === null ? "–" : `${(ms / 1000).toFixed(0)} s`);

/** Start-up times from a Windows log that only administrators can read; read on request. */
export default function BootTimes() {
  const client = useQueryClient();
  const saved = useQuery({ queryKey: ["bootTiming"], queryFn: api.bootTiming });
  const read = useMutation({
    mutationFn: api.readBootTiming,
    onSuccess: (t) => client.setQueryData(["bootTiming"], t),
  });
  const t = saved.data;

  return (
    <section aria-labelledby="boot-times" className="space-y-2 rounded-lg border border-slate-800 bg-slate-900 p-4 text-sm">
      <div className="flex items-center justify-between gap-3">
        <h3 id="boot-times" className="font-medium">Time to start Windows</h3>
        <button
          onClick={() => read.mutate()}
          disabled={read.isPending}
          className="rounded bg-slate-800 px-3 py-1.5 hover:bg-slate-700 disabled:opacity-50"
        >
          {read.isPending ? "Waiting for permission…" : t ? "Read again" : "Read start-up times"}
        </button>
      </div>
      {!t && (
        <p className="text-xs text-slate-500">
          Windows keeps these in a log only administrators can read, so Windows will ask for permission. Nothing is
          changed.
        </p>
      )}
      {read.isError && <p role="alert" className="text-red-400">{String(read.error)}</p>}
      {t && t.boots.length === 0 && <p className="text-slate-400">Windows has no start-up records.</p>}
      {t && t.boots.length > 0 && (
        <>
          <table className="w-full text-xs">
            <thead className="text-left text-slate-400">
              <tr>
                <th scope="col" className="py-1 font-normal">Started</th>
                <th scope="col" className="py-1 text-right font-normal">Until desktop</th>
                <th scope="col" className="py-1 text-right font-normal">Until settled</th>
                <th scope="col" className="py-1 text-right font-normal">Total</th>
              </tr>
            </thead>
            <tbody>
              {t.boots.slice(0, 8).map((b) => (
                <tr key={b.atMs} className="border-t border-slate-800">
                  <td className="py-1">{when.format(b.atMs)}</td>
                  <td className="py-1 text-right tabular-nums">{secs(b.mainPathMs)}</td>
                  <td className="py-1 text-right tabular-nums">{secs(b.postBootMs)}</td>
                  <td className="py-1 text-right tabular-nums">{secs(b.bootMs)}</td>
                </tr>
              ))}
            </tbody>
          </table>
          {t.delays.length > 0 && (
            <>
              <h4 className="pt-2 text-xs font-medium text-slate-300">What Windows reported as slowing start-up</h4>
              <ul className="text-xs text-slate-400">
                {t.delays.slice(0, 10).map((d, i) => (
                  <li key={`${d.atMs}-${i}`}>
                    {when.format(d.atMs)}: {d.name} ({d.kind}){d.degradationMs !== null && `, ${secs(d.degradationMs)} longer than usual`}
                  </li>
                ))}
              </ul>
            </>
          )}
          <p className="text-xs text-slate-500">As measured by Windows (Diagnostics-Performance log).</p>
        </>
      )}
    </section>
  );
}
