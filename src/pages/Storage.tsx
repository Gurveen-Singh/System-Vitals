import { useMemo, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { api } from "../api/client";
import type { Drive, LocationStatus, Safety, StorageCategory, StorageKind, StorageReport } from "../api/types";
import { fmtBytes } from "../components/Bits";
import CacheCleanup from "../components/CacheCleanup";
import Cleanup from "../components/Cleanup";

const KIND: Record<StorageKind, string> = {
  tempFiles: "Temporary files",
  recycleBin: "Recycle Bin",
  crashReports: "Crash dumps and error reports",
  browserCaches: "Browser caches",
  developerCaches: "Developer package caches",
  windowsUpdateCache: "Windows Update downloads",
  previousWindows: "Previous Windows installation",
  virtualDisks: "Virtual disks (WSL, Docker, VMs)",
  systemFiles: "Page file and hibernation file",
  personalFiles: "Your personal folders",
};

const SAFETY: Record<Safety, { label: string; style: string }> = {
  safe: { label: "Safe to remove", style: "bg-emerald-900 text-emerald-100" },
  moderate: { label: "Your decision", style: "bg-yellow-900 text-yellow-100" },
  advanced: { label: "Needs admin", style: "bg-orange-900 text-orange-100" },
  never: { label: "Not removable", style: "bg-slate-800 text-slate-300" },
};

const STATUS: Record<LocationStatus, string> = {
  measured: "",
  partial: "some folders unreadable",
  absent: "not present",
  needsAdministrator: "needs administrator rights to measure",
  incomplete: "scan stopped before finishing",
};

function driveType(d: Drive): string {
  const media = d.media === "ssd" ? "SSD" : d.media === "hdd" ? "Hard disk" : "Unknown type";
  return d.bus ? `${d.bus} ${media}` : media;
}

export default function Storage() {
  const client = useQueryClient();
  const { data: s, isError, error } = useQuery({
    queryKey: ["storage"],
    queryFn: api.storageStatus,
    // Poll only while a scan runs.
    refetchInterval: (q) => (q.state.data?.running ? 1000 : false),
  });
  const refresh = () => client.invalidateQueries({ queryKey: ["storage"] });
  const start = useMutation({ mutationFn: api.startStorageScan, onSettled: refresh });
  const cancel = useMutation({ mutationFn: api.cancelStorageScan, onSettled: refresh });

  return (
    <div className="space-y-6">
      <header className="flex items-center justify-between">
        <h2 className="text-xl font-semibold">Storage</h2>
        {s?.running ? (
          <button onClick={() => cancel.mutate()} className="rounded bg-slate-800 px-3 py-1.5 text-sm hover:bg-slate-700">Cancel scan</button>
        ) : (
          <button onClick={() => start.mutate()} disabled={start.isPending} className="rounded bg-sky-700 px-3 py-1.5 text-sm hover:bg-sky-600 disabled:opacity-50">
            {s?.last ? "Scan again" : "Scan storage"}
          </button>
        )}
      </header>
      {isError && <p role="alert" className="text-red-400">Could not read storage: {String(error)}</p>}
      {start.isError && <p role="alert" className="text-red-400">{String(start.error)}</p>}

      {s && (
        <section aria-label="Drives" className="grid grid-cols-1 gap-3 lg:grid-cols-3">
          {s.drives.map((d) => {
            const used = d.totalBytes ? (1 - d.freeBytes / d.totalBytes) * 100 : 0;
            return (
              <div key={d.mount} className="rounded-lg border border-slate-800 bg-slate-900 p-4">
                <div className="flex justify-between text-sm">
                  <span className="font-medium">{d.mount}{d.system && " (Windows)"}</span>
                  <span className="text-slate-400">{driveType(d)}</span>
                </div>
                <div className="truncate text-xs text-slate-500" title={d.model ?? undefined}>{d.model ?? "Model not available"}</div>
                <div className="mt-2 h-2 rounded bg-slate-800" role="img" aria-label={`${used.toFixed(0)}% used`}>
                  <div className="h-2 rounded bg-sky-600" style={{ width: `${used}%` }} />
                </div>
                <div className="mt-1 text-xs text-slate-400">{fmtBytes(d.freeBytes)} free of {fmtBytes(d.totalBytes)}</div>
              </div>
            );
          })}
        </section>
      )}

      {s?.running && (
        <p role="status" className="text-sm text-slate-300">
          Scanning… {s.files.toLocaleString()} files, {fmtBytes(s.bytes)} so far ({Math.round(s.elapsedMs / 1000)} s). The scan runs at low priority.
        </p>
      )}
      {s && !s.running && !s.last && (
        <p className="text-sm text-slate-400">
          Scan to see what uses space in your user folder and in known Windows locations. Nothing is deleted. A scan
          takes up to two minutes.
        </p>
      )}
      <Cleanup />
      <CacheCleanup />
      {s?.last && <Report r={s.last} />}
    </div>
  );
}

function Report({ r }: { r: StorageReport }) {
  const reclaimable = r.categories
    .filter((c) => c.safety === "safe" || c.safety === "moderate")
    .reduce((n, c) => n + c.reclaimableBytes, 0);
  return (
    <>
      <p className="text-sm text-slate-400">
        Scanned {new Date(r.finishedMs).toLocaleString()} · {r.filesScanned.toLocaleString()} files in{" "}
        {Math.round((r.finishedMs - r.startedMs) / 1000)} s
        {!r.complete && " · stopped before finishing, so sizes may be larger"}
        {r.unreadableFolders > 0 && ` · ${r.unreadableFolders} folders could not be read`}
      </p>
      <p className="text-lg">
        About <span className="font-semibold">{fmtBytes(reclaimable)}</span> could be freed safely or with your
        decision.
      </p>
      <section aria-label="Storage categories" className="space-y-2">
        {r.categories.filter((c) => c.bytes > 0 || c.locations.some((l) => l.status === "needsAdministrator")).map((c) => (
          <Category key={c.kind} c={c} />
        ))}
      </section>
      <Folders r={r} />
      <section>
        <h3 className="mb-2 text-sm font-medium">Largest files in your user folder</h3>
        <FileList items={r.largestFiles} />
      </section>
      <p className="text-xs text-slate-500">
        System Vitals changes nothing without your approval. Apart from old temporary files above, use the actions
        described for each category.
      </p>
    </>
  );
}

function Category({ c }: { c: StorageCategory }) {
  const [open, setOpen] = useState(false);
  const shown = c.locations.filter((l) => l.bytes > 0 || l.status === "needsAdministrator" || l.status === "partial");
  const removable = c.safety !== "never";
  return (
    <div className="rounded-lg border border-slate-800 bg-slate-900 p-3">
      <button onClick={() => setOpen(!open)} aria-expanded={open} className="flex w-full items-center justify-between gap-3 text-left">
        <span>
          <span className="font-medium">{KIND[c.kind]}</span>
          <span className={`ml-2 rounded px-2 py-0.5 text-xs ${SAFETY[c.safety].style}`}>{SAFETY[c.safety].label}</span>
        </span>
        <span className="text-right text-sm tabular-nums">
          {fmtBytes(c.bytes)}
          {removable && c.reclaimableBytes !== c.bytes && (
            <span className="block text-xs text-slate-400">{fmtBytes(c.reclaimableBytes)} removable</span>
          )}
        </span>
      </button>
      {open && (
        <div className="mt-3 space-y-2 text-sm">
          <p className="text-slate-300">{c.advice}</p>
          <ul className="text-xs text-slate-400">
            {shown.map((l) => (
              <li key={l.path} className="break-all">
                {l.path}: {fmtBytes(l.bytes)}{STATUS[l.status] && ` (${STATUS[l.status]})`}
              </li>
            ))}
          </ul>
          {c.preview.length > 0 && (
            <>
              <h4 className="text-xs font-semibold uppercase text-slate-400">
                {removable ? `Would be removed: ${c.reclaimableFiles.toLocaleString()} files; largest shown` : "Largest items"}
              </h4>
              <FileList items={c.preview} />
            </>
          )}
        </div>
      )}
    </div>
  );
}

function FileList({ items }: { items: { path: string; bytes: number; modifiedMs: number | null }[] }) {
  return (
    <table className="w-full text-xs">
      <tbody>
        {items.map((f) => (
          <tr key={f.path} className="border-t border-slate-800">
            <td className="break-all py-1 pr-2">{f.path}</td>
            <td className="whitespace-nowrap py-1 pr-2 text-slate-400">{f.modifiedMs ? new Date(f.modifiedMs).toLocaleDateString() : ""}</td>
            <td className="whitespace-nowrap py-1 text-right tabular-nums">{fmtBytes(f.bytes)}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

/** Folder sizes in the profile as an expandable list, children under their parent. */
function Folders({ r }: { r: StorageReport }) {
  const [open, setOpen] = useState<ReadonlySet<string>>(new Set());
  const children = useMemo(() => {
    const m = new Map<string, StorageReport["folders"]>();
    for (const f of r.folders) {
      const parent = f.path.slice(0, f.path.lastIndexOf("\\"));
      m.set(parent, [...(m.get(parent) ?? []), f]);
    }
    for (const list of m.values()) list.sort((a, b) => b.bytes - a.bytes);
    return m;
  }, [r]);
  const max = Math.max(1, r.profileBytes);
  const rows: { f: StorageReport["folders"][number]; depth: number }[] = [];
  const add = (path: string, depth: number) => {
    for (const f of children.get(path) ?? []) {
      rows.push({ f, depth });
      if (open.has(f.path)) add(f.path, depth + 1);
    }
  };
  add(r.profilePath, 0);
  const toggle = (p: string) =>
    setOpen((s) => {
      const n = new Set(s);
      if (!n.delete(p)) n.add(p);
      return n;
    });
  return (
    <section>
      <h3 className="mb-2 text-sm font-medium">Largest folders in {r.profilePath} ({fmtBytes(r.profileBytes)})</h3>
      <ul className="space-y-1 text-sm">
        {rows.slice(0, 60).map(({ f, depth }) => {
          const name = f.path.slice(f.path.lastIndexOf("\\") + 1);
          const expandable = children.has(f.path);
          return (
            <li key={f.path} style={{ paddingLeft: depth * 16 }}>
              <div className="flex items-center gap-2">
                <button
                  onClick={() => toggle(f.path)}
                  disabled={!expandable}
                  aria-label={expandable ? `${open.has(f.path) ? "Collapse" : "Expand"} ${name}` : undefined}
                  className="w-4 text-slate-400 disabled:invisible"
                >
                  {open.has(f.path) ? "▾" : "▸"}
                </button>
                <span className="w-56 truncate" title={f.path}>{name}</span>
                <span className="h-2 flex-1 rounded bg-slate-800">
                  <span className="block h-2 rounded bg-violet-600" style={{ width: `${(f.bytes / max) * 100}%` }} />
                </span>
                <span className="w-20 text-right tabular-nums">{fmtBytes(f.bytes)}</span>
              </div>
            </li>
          );
        })}
      </ul>
    </section>
  );
}
