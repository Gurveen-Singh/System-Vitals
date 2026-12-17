import { useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { api } from "../api/client";

/** Deletes the app's own saved samples, after a confirmation that names how many. */
export default function ClearHistory() {
  const client = useQueryClient();
  const [confirming, setConfirming] = useState(false);
  const count = useQuery({ queryKey: ["savedSampleCount"], queryFn: api.savedSampleCount });
  const clear = useMutation({
    mutationFn: (n: number) => api.clearHistory(n),
    onSettled: () => {
      setConfirming(false);
      for (const key of ["savedSampleCount", "history", "trend", "report"]) void client.invalidateQueries({ queryKey: [key] });
    },
  });
  const n = count.data;

  return (
    <section aria-labelledby="saved-history" className="space-y-2 rounded-lg border border-slate-800 bg-slate-900 p-4 text-sm">
      <h3 id="saved-history" className="font-medium">Saved history</h3>
      <p className="text-slate-400">
        {n === undefined ? "Counting…" : `${n.toLocaleString()} samples saved on this computer`}, used for the charts, the
        History page and comparisons with this computer's usual behaviour. Nothing is sent anywhere.
      </p>
      {clear.isSuccess && <p role="status" className="text-emerald-400">Deleted {clear.data.toLocaleString()} samples.</p>}
      {clear.isError && <p role="alert" className="text-red-400">{String(clear.error)}</p>}
      {!confirming ? (
        <button
          onClick={() => { clear.reset(); setConfirming(true); }}
          disabled={!n}
          className="rounded border border-red-900 px-3 py-1 text-red-300 disabled:opacity-50"
        >
          Clear saved history…
        </button>
      ) : (
        <div role="alertdialog" aria-label="Confirm clearing history" className="space-y-2 rounded border border-red-900 p-3">
          <p>
            Permanently delete {n?.toLocaleString()} saved samples? Charts and the History page start again from now, and
            comparisons with usual behaviour need a few hours of new history. This cannot be undone.
          </p>
          <div className="flex gap-3">
            <button onClick={() => n !== undefined && clear.mutate(n)} disabled={clear.isPending} className="rounded bg-red-800 px-3 py-1 hover:bg-red-700 disabled:opacity-50">
              Yes, delete {n?.toLocaleString()} samples
            </button>
            <button onClick={() => setConfirming(false)} className="rounded bg-slate-800 px-3 py-1">Keep them</button>
          </div>
        </div>
      )}
    </section>
  );
}
