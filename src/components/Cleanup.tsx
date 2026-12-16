import { useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { api } from "../api/client";
import type { CleanupPreview } from "../api/types";
import { useUi } from "../store";
import { fmtBytes } from "./Bits";

const day = (ms: number) => new Date(ms).toLocaleDateString();

/** Review old temporary files and, after approval, move them to the holding folder. */
export default function Cleanup() {
  const client = useQueryClient();
  const setPage = useUi((s) => s.setPage);
  const mode = useQuery({ queryKey: ["settings"], queryFn: api.settings }).data?.settings.mode;
  const [approved, setApproved] = useState(false);

  const review = useMutation({
    mutationFn: api.previewCleanup,
    onMutate: () => setApproved(false),
  });
  const move = useMutation({
    mutationFn: (p: CleanupPreview) => api.executeCleanup(p.id),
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

  return (
    <section aria-labelledby="cleanup" className="space-y-3 rounded-lg border border-slate-800 bg-slate-900 p-4">
      <div className="flex items-center justify-between gap-3">
        <h3 id="cleanup" className="text-sm font-medium">Old temporary files</h3>
        <button
          onClick={() => { move.reset(); review.mutate(); }}
          disabled={review.isPending || move.isPending}
          className="rounded bg-slate-800 px-3 py-1.5 text-sm hover:bg-slate-700 disabled:opacity-50"
        >
          {review.isPending ? "Looking…" : "Review old temporary files"}
        </button>
      </div>
      {(review.isError || move.isError) && (
        <p role="alert" className="text-sm text-red-400">{String(review.error ?? move.error)}</p>
      )}

      {done && (
        <p role="status" className="text-sm text-emerald-400">
          Moved {done.held.toLocaleString()} files ({fmtBytes(done.heldBytes)}) to the holding folder;{" "}
          {done.skipped.toLocaleString()} skipped. No space is freed until you delete them for good.{" "}
          <button onClick={() => setPage("activity")} className="text-sky-400 underline">
            See Activity to restore or delete them
          </button>
        </p>
      )}

      {preview && !done && (
        <>
          <p className="text-sm">
            {preview.items.length.toLocaleString()} files ({fmtBytes(preview.totalBytes)}) in {preview.folder} were
            created and changed more than {preview.minAgeDays} days ago. Nothing has been moved.
          </p>
          <p className="text-xs text-slate-500">
            Left out: {preview.excluded.tooNew.toLocaleString()} newer files,{" "}
            {preview.excluded.usedByPrograms.toLocaleString()} beside running programs,{" "}
            {preview.excluded.links.toLocaleString()} links, {preview.excluded.unreadable.toLocaleString()} unreadable
            {preview.excluded.overLimit > 0 && `, ${preview.excluded.overLimit.toLocaleString()} beyond the limit for one run`}.
          </p>
          {preview.items.length > 0 && (
            <>
              <div className="max-h-72 overflow-auto rounded border border-slate-800">
                <table className="w-full text-xs">
                  <thead className="sticky top-0 bg-slate-900 text-left text-slate-400">
                    <tr>
                      <th scope="col" className="px-2 py-1 font-normal">File</th>
                      <th scope="col" className="px-2 py-1 font-normal">Created</th>
                      <th scope="col" className="px-2 py-1 font-normal">Changed</th>
                      <th scope="col" className="px-2 py-1 text-right font-normal">Size</th>
                    </tr>
                  </thead>
                  <tbody>
                    {preview.items.map((f) => (
                      <tr key={f.path} className="border-t border-slate-800">
                        <td className="break-all px-2 py-1">{f.path}</td>
                        <td className="whitespace-nowrap px-2 py-1">{day(f.createdMs)}</td>
                        <td className="whitespace-nowrap px-2 py-1">{day(f.modifiedMs)}</td>
                        <td className="whitespace-nowrap px-2 py-1 text-right tabular-nums">{fmtBytes(f.bytes)}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
              {mode === "guided" ? (
                <div className="space-y-2">
                  <label className="flex items-start gap-2 text-sm">
                    <input type="checkbox" checked={approved} onChange={(e) => setApproved(e.target.checked)} />
                    I approve moving these {preview.items.length.toLocaleString()} files to the holding folder.
                  </label>
                  <div className="flex gap-3">
                    <button
                      onClick={() => move.mutate(preview)}
                      disabled={!approved || move.isPending}
                      className="rounded bg-sky-700 px-4 py-1.5 text-sm hover:bg-sky-600 disabled:opacity-50"
                    >
                      Move files
                    </button>
                    {move.isPending && (
                      <>
                        <span role="status" className="text-sm text-slate-400">
                          {progress.data ? `${progress.data.done} of ${progress.data.total}` : "Working…"}
                        </span>
                        <button onClick={() => void api.cancelCleanup()} className="text-sm text-sky-400 underline">
                          Cancel
                        </button>
                      </>
                    )}
                  </div>
                </div>
              ) : (
                <p className="text-sm text-slate-400">
                  System Vitals is in Analyze Only mode, so it cannot move these.{" "}
                  <button onClick={() => setPage("settings")} className="text-sky-400 underline">
                    Change the mode in Settings
                  </button>{" "}
                  if you want to.
                </p>
              )}
            </>
          )}
        </>
      )}
    </section>
  );
}
