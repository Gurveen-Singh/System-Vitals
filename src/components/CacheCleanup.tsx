import { useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { api } from "../api/client";
import type { CachePreview } from "../api/types";
import { useUi } from "../store";
import { fmtBytes } from "./Bits";

/** Review browser and package caches and, after approval, move the selected ones to the holding folder. */
export default function CacheCleanup() {
  const client = useQueryClient();
  const setPage = useUi((s) => s.setPage);
  const mode = useQuery({ queryKey: ["settings"], queryFn: api.settings }).data?.settings.mode;
  const [selected, setSelected] = useState<string[]>([]);
  const [approved, setApproved] = useState(false);

  const review = useMutation({
    mutationFn: api.previewCaches,
    onMutate: () => { setSelected([]); setApproved(false); },
  });
  const move = useMutation({
    mutationFn: (p: CachePreview) => api.executeCaches(p.id, selected),
    onSettled: () => {
      setApproved(false);
      void client.invalidateQueries({ queryKey: ["cleanups"] });
    },
  });
  const progress = useQuery({
    queryKey: ["cleanupProgress"],
    queryFn: api.cleanupProgress,
    enabled: move.isPending,
    refetchInterval: 500,
  });
  const preview = review.data;
  const done = move.data;
  const chosen = preview?.caches.filter((c) => selected.includes(c.id)) ?? [];
  const chosenBytes = chosen.reduce((n, c) => n + c.bytes, 0);
  const chosenFiles = chosen.reduce((n, c) => n + c.files, 0);
  const toggle = (id: string, on: boolean) => {
    setApproved(false);
    setSelected((s) => (on ? [...s, id] : s.filter((x) => x !== id)));
  };

  return (
    <section aria-labelledby="caches" className="space-y-3 rounded-lg border border-slate-800 bg-slate-900 p-4">
      <div className="flex items-center justify-between gap-3">
        <h3 id="caches" className="text-sm font-medium">Browser and package caches</h3>
        <button
          onClick={() => { move.reset(); review.mutate(); }}
          disabled={review.isPending || move.isPending}
          className="rounded bg-slate-800 px-3 py-1.5 text-sm hover:bg-slate-700 disabled:opacity-50"
        >
          {review.isPending ? "Looking…" : "Review caches"}
        </button>
      </div>
      {(review.isError || move.isError) && <p role="alert" className="text-sm text-red-400">{String(review.error ?? move.error)}</p>}

      {done && (
        <p role="status" className="text-sm text-emerald-400">
          Moved {done.held.toLocaleString()} files ({fmtBytes(done.heldBytes)}) to the holding folder; {done.skipped.toLocaleString()} skipped.
          No space is freed until you delete them for good.{" "}
          <button onClick={() => setPage("activity")} className="text-sky-400 underline">See Activity to restore or delete them</button>
        </p>
      )}

      {preview && !done && (
        <>
          <p className="text-xs text-slate-500">
            Only cache folders are listed. Cookies, history, passwords, bookmarks and site data are never touched. The
            programs download or rebuild these files when needed. A program must be closed for its cache to be moved.
          </p>
          {preview.caches.length === 0 ? (
            <p className="text-sm text-slate-400">No browser or package caches were found.</p>
          ) : (
            <div className="max-h-72 overflow-auto rounded border border-slate-800">
              <table className="w-full text-xs">
                <thead className="sticky top-0 bg-slate-900 text-left text-slate-400">
                  <tr>
                    <th scope="col" className="px-2 py-1 font-normal"><span className="sr-only">Select</span></th>
                    <th scope="col" className="px-2 py-1 font-normal">Cache</th>
                    <th scope="col" className="px-2 py-1 text-right font-normal">Files</th>
                    <th scope="col" className="px-2 py-1 text-right font-normal">Size</th>
                  </tr>
                </thead>
                <tbody>
                  {preview.caches.map((c) => (
                    <tr key={c.id} className="border-t border-slate-800 align-top">
                      <td className="px-2 py-1">
                        <input
                          type="checkbox"
                          aria-label={`${c.program}: ${c.label}`}
                          checked={selected.includes(c.id)}
                          disabled={c.programRunning || c.files === 0 || mode !== "guided"}
                          onChange={(e) => toggle(c.id, e.target.checked)}
                        />
                      </td>
                      <td className="px-2 py-1">
                        {c.program}: {c.label}
                        <span className="block break-all text-slate-500">{c.path}</span>
                        {c.programRunning && <span className="block text-yellow-300">{c.program} is running; close it and review again.</span>}
                      </td>
                      <td className="px-2 py-1 text-right tabular-nums">{c.files.toLocaleString()}</td>
                      <td className="whitespace-nowrap px-2 py-1 text-right tabular-nums">{fmtBytes(c.bytes)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
          {mode === "guided" ? (
            chosen.length > 0 && (
              <div className="space-y-2">
                <label className="flex items-start gap-2 text-sm">
                  <input type="checkbox" checked={approved} onChange={(e) => setApproved(e.target.checked)} />
                  I approve moving {chosenFiles.toLocaleString()} files ({fmtBytes(chosenBytes)}) from {chosen.length} cache
                  {chosen.length === 1 ? "" : "s"} to the holding folder.
                </label>
                <div className="flex gap-3">
                  <button
                    onClick={() => move.mutate(preview)}
                    disabled={!approved || move.isPending}
                    className="rounded bg-sky-700 px-4 py-1.5 text-sm hover:bg-sky-600 disabled:opacity-50"
                  >
                    Move cache files
                  </button>
                  {move.isPending && (
                    <>
                      <span role="status" className="text-sm text-slate-400">
                        {progress.data ? `${progress.data.done.toLocaleString()} of ${progress.data.total.toLocaleString()}` : "Working…"}
                      </span>
                      <button onClick={() => void api.cancelCleanup()} className="text-sm text-sky-400 underline">Cancel</button>
                    </>
                  )}
                </div>
              </div>
            )
          ) : (
            <p className="text-sm text-slate-400">
              System Vitals is in Analyze Only mode, so it cannot move these.{" "}
              <button onClick={() => setPage("settings")} className="text-sky-400 underline">Change the mode in Settings</button> if you want to.
            </p>
          )}
        </>
      )}
    </section>
  );
}
