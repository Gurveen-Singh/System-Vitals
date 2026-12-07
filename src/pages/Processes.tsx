import { useMemo, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { api } from "../api/client";
import type { ProcessInfo } from "../api/types";
import { fmtBytes } from "../components/Bits";

type SortKey = "cpuPercent" | "memBytes" | "name" | "pid";

export default function Processes() {
  const [q, setQ] = useState("");
  const [sort, setSort] = useState<SortKey>("cpuPercent");
  const [selected, setSelected] = useState<number | null>(null);
  const { data, isError, error } = useQuery({ queryKey: ["procs"], queryFn: api.processes, refetchInterval: 3000 });

  const rows = useMemo(() => {
    const t = q.trim().toLowerCase();
    const f = (data ?? []).filter((p) => !t || p.name.toLowerCase().includes(t) || String(p.pid) === t);
    return [...f].sort((a, b) =>
      sort === "name" ? a.name.localeCompare(b.name) : sort === "pid" ? a.pid - b.pid : (b[sort] as number) - (a[sort] as number),
    );
  }, [data, q, sort]);

  const sel: ProcessInfo | undefined = rows.find((p) => p.pid === selected);
  const th = (k: SortKey, label: string) => (
    <th scope="col" className="px-2 py-1 text-left">
      <button onClick={() => setSort(k)} className={sort === k ? "text-white" : "text-slate-400"}>{label}</button>
    </th>
  );

  return (
    <div className="space-y-4">
      <header className="flex items-center justify-between">
        <h2 className="text-xl font-semibold">Process Explorer</h2>
        <input
          aria-label="Search processes"
          value={q}
          onChange={(e) => setQ(e.target.value)}
          placeholder="Search name or PID"
          className="rounded border border-slate-700 bg-slate-900 px-2 py-1 text-sm"
        />
      </header>
      {isError && <p role="alert" className="text-red-400">Could not list processes: {String(error)}</p>}
      <div className="grid grid-cols-3 gap-4">
        <div className="col-span-2 max-h-[70vh] overflow-auto rounded border border-slate-800">
          <table className="w-full text-sm">
            <thead className="sticky top-0 bg-slate-900">
              <tr>{th("name", "Name")}{th("pid", "PID")}{th("cpuPercent", "CPU")}{th("memBytes", "Memory")}</tr>
            </thead>
            <tbody>
              {rows.map((p) => (
                <tr
                  key={p.pid}
                  onClick={() => setSelected(p.pid)}
                  className={`cursor-pointer border-t border-slate-800 ${p.pid === selected ? "bg-slate-800" : "hover:bg-slate-900"}`}
                >
                  <td className="px-2 py-1">{p.name}</td>
                  <td className="px-2 py-1 tabular-nums">{p.pid}</td>
                  <td className="px-2 py-1 tabular-nums">{p.cpuPercent.toFixed(1)}%</td>
                  <td className="px-2 py-1 tabular-nums">{fmtBytes(p.memBytes)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
        <aside className="rounded border border-slate-800 bg-slate-900 p-3 text-sm" aria-label="Process details">
          {!sel ? (
            <p className="text-slate-500">Select a process to see details.</p>
          ) : (
            <dl className="space-y-2">
              <div><dt className="text-xs text-slate-400">Name</dt><dd>{sel.name}</dd></div>
              <div><dt className="text-xs text-slate-400">PID / Parent</dt><dd>{sel.pid} / {sel.parentPid ?? "unknown"}</dd></div>
              <div><dt className="text-xs text-slate-400">Path</dt><dd className="break-all">{sel.exePath ?? "Not accessible without elevation"}</dd></div>
              <div><dt className="text-xs text-slate-400">Disk read / write</dt><dd>{fmtBytes(sel.diskReadBps)}/s · {fmtBytes(sel.diskWriteBps)}/s</dd></div>
              <div><dt className="text-xs text-slate-400">Uptime</dt><dd>{Math.floor(sel.uptimeSecs / 60)} min</dd></div>
              <p className="text-xs text-slate-500">Read-only in this version. Process control arrives with the remediation framework.</p>
            </dl>
          )}
        </aside>
      </div>
    </div>
  );
}
