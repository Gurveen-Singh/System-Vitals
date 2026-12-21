import { useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { api } from "../api/client";
import type { CleanupOperation, CleanupReason, StartupChange } from "../api/types";
import { fmtBytes } from "../components/Bits";
import { startupComparison } from "../startupCompare";

const REASON: Record<CleanupReason, string> = {
  inUse: "in use by a program",
  accessDenied: "access denied",
  changed: "changed after it was listed",
  missing: "no longer there",
  outsideFolder: "no longer inside the temporary folder",
  conflict: "a file is already at the original place",
  cancelled: "cancelled",
  interrupted: "interrupted before it moved",
  failed: "Windows reported an error",
};

export default function Activity() {
  const { data, isError, error } = useQuery({ queryKey: ["cleanups"], queryFn: api.cleanups });
  const startup = useQuery({ queryKey: ["startupChanges"], queryFn: api.startupChanges });
  return (
    <div className="space-y-6">
      <h2 className="text-xl font-semibold">Activity</h2>
      <p className="text-sm text-slate-400">
        Changes System Vitals has made. Held files stay until you restore them or approve deleting them; nothing is
        deleted automatically.
      </p>
      {isError && <p role="alert" className="text-red-400">Could not read the record: {String(error)}</p>}
      {startup.isError && <p role="alert" className="text-red-400">Could not read the startup record: {String(startup.error)}</p>}
      {data?.length === 0 && startup.data?.length === 0 && (
        <p className="text-sm text-slate-400">No changes have been made.</p>
      )}
      <ul className="space-y-3">
        {startup.data?.map((c) => <StartupEntry key={`s${c.id}`} c={c} />)}
        {data?.map((o) => <Entry key={o.id} o={o} />)}
      </ul>
    </div>
  );
}

const STARTUP_REASON: Record<NonNullable<StartupChange["reason"]>, string> = {
  accessDenied: "Windows denied access",
  interrupted: "interrupted before it finished",
  notVerified: "the change did not read back as written",
  declined: "the Windows administrator prompt was declined",
  failed: "Windows reported an error",
};

function StartupEntry({ c }: { c: StartupChange }) {
  const client = useQueryClient();
  // The latest startup report, for the comparison after the next sign-in.
  const report = useQuery({ queryKey: ["startup"], queryFn: () => api.startup(false), enabled: c.before !== null });
  const compare = startupComparison(c, report.data);
  const on = useMutation({
    mutationFn: () => api.turnOnStartupItem(c.id),
    onSettled: () => {
      void client.invalidateQueries({ queryKey: ["startupChanges"] });
      void client.invalidateQueries({ queryKey: ["startup"] });
    },
  });
  const state = {
    pending: "in progress",
    turnedOff: "turned off at sign-in",
    turnedOn: "turned back on",
    failed: `not changed${c.reason ? ` (${STARTUP_REASON[c.reason]})` : ""}`,
  }[c.status];
  return (
    <li className="space-y-2 rounded-lg border border-slate-800 bg-slate-900 p-4 text-sm">
      <div className="font-medium">Startup program · {new Date(c.createdMs).toLocaleString()}</div>
      <p className="text-slate-400">
        “{c.name}”: {state}
      </p>
      {compare.length > 0 && (
        <ul className="text-xs text-slate-400">
          {compare.map((line) => <li key={line}>{line}</li>)}
        </ul>
      )}
      {on.isError && <p role="alert" className="text-red-400">{String(on.error)}</p>}
      {c.status === "turnedOff" && (
        <button onClick={() => on.mutate()} disabled={on.isPending} className="rounded bg-slate-800 px-3 py-1 hover:bg-slate-700 disabled:opacity-50">
          {on.isPending ? "Turning on…" : `Turn “${c.name}” back on`}
        </button>
      )}
    </li>
  );
}

function Entry({ o }: { o: CleanupOperation }) {
  const client = useQueryClient();
  const mode = useQuery({ queryKey: ["settings"], queryFn: api.settings }).data?.settings.mode;
  const [open, setOpen] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const items = useQuery({ queryKey: ["cleanupItems", o.id], queryFn: () => api.cleanupItems(o.id), enabled: open });
  const refresh = () => {
    setConfirming(false);
    void client.invalidateQueries({ queryKey: ["cleanups"] });
    void client.invalidateQueries({ queryKey: ["cleanupItems", o.id] });
  };
  const restore = useMutation({ mutationFn: () => api.restoreCleanup(o.id), onSettled: refresh });
  const remove = useMutation({ mutationFn: () => api.deleteHeldFiles(o.id, o.held), onSettled: refresh });
  const busy = restore.isPending || remove.isPending;

  return (
    <li className="space-y-2 rounded-lg border border-slate-800 bg-slate-900 p-4 text-sm">
      <div className="font-medium">
        {o.handler === "caches" ? "Browser and package caches" : "Old temporary files"} · {new Date(o.createdMs).toLocaleString()}
      </div>
      <p className="text-slate-400">
        {o.held.toLocaleString()} held ({fmtBytes(o.heldBytes)}) · {o.restored.toLocaleString()} restored ·{" "}
        {o.deleted.toLocaleString()} deleted ({fmtBytes(o.deletedBytes)}) · {o.skipped.toLocaleString()} skipped
      </p>
      {(restore.isError || remove.isError) && (
        <p role="alert" className="text-red-400">{String(restore.error ?? remove.error)}</p>
      )}
      <div className="flex flex-wrap gap-3">
        <button onClick={() => setOpen(!open)} aria-expanded={open} className="text-sky-400 underline">
          {open ? "Hide files" : "Show files"}
        </button>
        {o.held > 0 && (
          <>
            <button onClick={() => restore.mutate()} disabled={busy} className="rounded bg-slate-800 px-3 py-1 hover:bg-slate-700 disabled:opacity-50">
              Restore {o.held.toLocaleString()} files
            </button>
            {!confirming && (
              <button
                onClick={() => setConfirming(true)}
                disabled={busy || mode !== "guided"}
                title={mode === "guided" ? undefined : "Switch to Guided in Settings to delete"}
                className="rounded border border-red-900 px-3 py-1 text-red-300 disabled:opacity-50"
              >
                Delete for good…
              </button>
            )}
          </>
        )}
      </div>
      {confirming && o.held > 0 && (
        <div role="alertdialog" aria-label="Confirm deletion" className="space-y-2 rounded border border-red-900 p-3">
          <p>
            Permanently delete {o.held.toLocaleString()} files ({fmtBytes(o.heldBytes)})? This cannot be undone.
          </p>
          <div className="flex gap-3">
            <button onClick={() => remove.mutate()} disabled={busy} className="rounded bg-red-800 px-3 py-1 hover:bg-red-700 disabled:opacity-50">
              Yes, delete {o.held.toLocaleString()} files
            </button>
            <button onClick={() => setConfirming(false)} className="rounded bg-slate-800 px-3 py-1">Keep them</button>
          </div>
        </div>
      )}
      {open && (
        <ul className="max-h-60 overflow-auto text-xs text-slate-400">
          {items.data?.map((i) => (
            <li key={i.id} className="break-all border-t border-slate-800 py-1">
              {i.path} — {i.status === "moved" ? "held" : i.status}
              {i.reason && ` (${REASON[i.reason]})`}
            </li>
          ))}
        </ul>
      )}
    </li>
  );
}
