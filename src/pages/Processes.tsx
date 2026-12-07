import { useMemo, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { api } from "../api/client";
import type { ProcessClass, ProcessInfo, SignatureStatus } from "../api/types";
import { fmtBytes } from "../components/Bits";
import { buildTree, parentOf, type TreeRow } from "../processTree";

type SortKey = "cpuPercent" | "memBytes" | "name" | "pid";

const CLASS_LABEL: Record<ProcessClass, string> = {
  essentialWindows: "Essential Windows",
  userApplication: "User application",
  backgroundApplication: "Background application",
  thirdPartyService: "Third-party service",
  developmentTool: "Development tool",
  unknown: "Unknown",
  potentiallySuspicious: "Potentially suspicious",
};

const SIGNATURE_LABEL: Record<SignatureStatus, string> = {
  trusted: "Trusted signature (revocation not checked)",
  untrusted: "Signed, but trust could not be confirmed offline",
  invalid: "Signature does not match the file",
  unsigned: "No signature in this file or the Windows catalogs",
  pending: "Checking…",
  unavailable: "File could not be inspected",
};

const comparators: Record<SortKey, (a: ProcessInfo, b: ProcessInfo) => number> = {
  name: (a, b) => a.name.localeCompare(b.name) || a.pid - b.pid,
  pid: (a, b) => a.pid - b.pid,
  cpuPercent: (a, b) => b.cpuPercent - a.cpuPercent || a.pid - b.pid,
  memBytes: (a, b) => b.memBytes - a.memBytes || a.pid - b.pid,
};

export default function Processes() {
  const [q, setQ] = useState("");
  const [cls, setCls] = useState<ProcessClass | "all">("all");
  const [tree, setTree] = useState(true);
  const [sort, setSort] = useState<SortKey>("name");
  const [selected, setSelected] = useState<number | null>(null);
  const [collapsed, setCollapsed] = useState<ReadonlySet<number>>(new Set());
  const { data, isError, error } = useQuery({ queryKey: ["procs"], queryFn: api.processes, refetchInterval: 3000 });

  const procs = useMemo(() => data ?? [], [data]);
  const byPid = useMemo(() => new Map(procs.map((p) => [p.pid, p])), [procs]);

  const rows: TreeRow[] = useMemo(() => {
    const t = q.trim().toLowerCase();
    const filtering = t !== "" || cls !== "all";
    const matches = (p: ProcessInfo) =>
      (cls === "all" || p.class === cls) &&
      (t === "" || p.name.toLowerCase().includes(t) || String(p.pid) === t);
    if (tree) return buildTree(procs, comparators[sort], collapsed, filtering ? matches : undefined);
    return procs.filter(matches).sort(comparators[sort]).map((proc) => ({ proc, depth: 0, childCount: 0 }));
  }, [procs, q, cls, tree, sort, collapsed]);

  const sel = selected === null ? undefined : byPid.get(selected);
  const parent = sel ? parentOf(sel, byPid) : undefined;
  const childProcs = sel ? procs.filter((p) => parentOf(p, byPid)?.pid === sel.pid) : [];

  const toggle = (pid: number) =>
    setCollapsed((c) => {
      const next = new Set(c);
      if (!next.delete(pid)) next.add(pid);
      return next;
    });

  const th = (k: SortKey, label: string) => (
    <th scope="col" className="px-2 py-1 text-left" aria-sort={sort === k ? (k === "name" || k === "pid" ? "ascending" : "descending") : "none"}>
      <button onClick={() => setSort(k)} className={sort === k ? "text-white" : "text-slate-400"}>{label}</button>
    </th>
  );
  const field = "rounded border border-slate-700 bg-slate-900 px-2 py-1 text-sm";

  return (
    <div className="space-y-4">
      <header className="flex flex-wrap items-center justify-between gap-2">
        <h2 className="text-xl font-semibold">Process Explorer</h2>
        <div className="flex items-center gap-2">
          <label className="flex items-center gap-1 text-sm">
            <input type="checkbox" checked={tree} onChange={(e) => setTree(e.target.checked)} />
            Tree view
          </label>
          <select aria-label="Filter by classification" value={cls} onChange={(e) => setCls(e.target.value as ProcessClass | "all")} className={field}>
            <option value="all">All classes</option>
            {Object.entries(CLASS_LABEL).map(([v, l]) => <option key={v} value={v}>{l}</option>)}
          </select>
          <input aria-label="Search processes" value={q} onChange={(e) => setQ(e.target.value)} placeholder="Search name or PID" className={field} />
        </div>
      </header>
      {isError && <p role="alert" className="text-red-400">Could not list processes: {String(error)}</p>}
      <div className="grid grid-cols-3 gap-4">
        <div className="col-span-2 max-h-[70vh] overflow-auto rounded border border-slate-800">
          <table className="w-full text-sm">
            <thead className="sticky top-0 bg-slate-900">
              <tr>
                {th("name", "Name")}{th("pid", "PID")}{th("cpuPercent", "CPU")}{th("memBytes", "Memory")}
                <th scope="col" className="px-2 py-1 text-left font-normal text-slate-400">Class</th>
              </tr>
            </thead>
            <tbody>
              {rows.map(({ proc: p, depth, childCount }) => (
                <tr
                  key={p.pid}
                  tabIndex={0}
                  aria-selected={p.pid === selected}
                  onClick={() => setSelected(p.pid)}
                  onKeyDown={(e) => { if (e.key === "Enter") setSelected(p.pid); }}
                  className={`cursor-pointer border-t border-slate-800 ${p.pid === selected ? "bg-slate-800" : "hover:bg-slate-900"}`}
                >
                  <td className="px-2 py-1">
                    <span className="inline-flex items-center" style={{ paddingLeft: depth * 14 }}>
                      {childCount > 0 ? (
                        <button
                          aria-label={`${collapsed.has(p.pid) ? "Expand" : "Collapse"} ${p.name} (${p.pid})`}
                          onClick={(e) => { e.stopPropagation(); toggle(p.pid); }}
                          className="w-4 text-slate-400"
                        >
                          {collapsed.has(p.pid) ? "▸" : "▾"}
                        </button>
                      ) : (
                        tree && <span className="w-4" />
                      )}
                      {p.name}
                    </span>
                  </td>
                  <td className="px-2 py-1 tabular-nums">{p.pid}</td>
                  <td className="px-2 py-1 tabular-nums">{p.cpuPercent.toFixed(1)}%</td>
                  <td className="px-2 py-1 tabular-nums">{fmtBytes(p.memBytes)}</td>
                  <td className={`px-2 py-1 text-xs ${p.class === "potentiallySuspicious" ? "text-orange-300" : "text-slate-400"}`}>
                    {CLASS_LABEL[p.class]}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
        <aside className="max-h-[70vh] overflow-auto rounded border border-slate-800 bg-slate-900 p-3 text-sm" aria-label="Process details">
          {!sel ? (
            <p className="text-slate-500">Select a process to see details.</p>
          ) : (
            <dl className="space-y-2">
              <Detail label="Name">{sel.name}</Detail>
              <Detail label="Classification">
                {CLASS_LABEL[sel.class]}
                {sel.classReasons.map((r) => <span key={r} className="block text-xs text-slate-400">{r}</span>)}
              </Detail>
              <Detail label="Publisher">{sel.signature.publisher ?? "Not available"}</Detail>
              <Detail label="Signature">{SIGNATURE_LABEL[sel.signature.status]}</Detail>
              <Detail label={sel.pathFromService ? "Path (from service configuration)" : "Path"}>
                <span className="break-all">{sel.exePath ?? "Not accessible without elevation"}</span>
              </Detail>
              <Detail label="PID">{sel.pid}</Detail>
              <Detail label="Parent">{parent ? `${parent.name} (${parent.pid})` : "Not running or unknown"}</Detail>
              <Detail label="Child processes">
                {childProcs.length === 0 ? "None" : childProcs.map((c) => `${c.name} (${c.pid})`).join(", ")}
              </Detail>
              <Detail label="Windows services">{sel.services.length ? sel.services.join(", ") : "None"}</Detail>
              <Detail label="Disk read / write">{fmtBytes(sel.diskReadBps)}/s · {fmtBytes(sel.diskWriteBps)}/s</Detail>
              <Detail label="Uptime">{Math.floor(sel.uptimeSecs / 60)} min</Detail>
              <p className="text-xs text-slate-500">Read-only in this version. Process control arrives with the remediation framework.</p>
            </dl>
          )}
        </aside>
      </div>
    </div>
  );
}

function Detail({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <div>
      <dt className="text-xs text-slate-400">{label}</dt>
      <dd>{children}</dd>
    </div>
  );
}
