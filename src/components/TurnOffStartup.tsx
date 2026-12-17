import { useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { api } from "../api/client";
import type { StartupItem } from "../api/types";
import { useUi } from "../store";

/** Items of the signed-in user, which Windows lets a program switch without administrator rights. */
export const canTurnOff = (i: StartupItem) =>
  i.enabled && (i.source === "runKeyUser" || i.source === "startupFolderUser");

/** Review one startup program and, after approval, tell Windows not to start it at sign-in. */
export default function TurnOffStartup({ item, onClose }: { item: StartupItem; onClose: () => void }) {
  const client = useQueryClient();
  const setPage = useUi((s) => s.setPage);
  const mode = useQuery({ queryKey: ["settings"], queryFn: api.settings }).data?.settings.mode;
  const [approved, setApproved] = useState(false);

  const preview = useQuery({
    queryKey: ["startupPreview", item.source, item.name],
    queryFn: () => api.previewStartupChange(item.source, item.name),
    retry: false,
    gcTime: 0,
    staleTime: 0,
  });
  const turnOff = useMutation({
    mutationFn: (fingerprint: string) => api.turnOffStartupItem(item.source, item.name, fingerprint),
    onSettled: () => {
      setApproved(false);
      void client.invalidateQueries({ queryKey: ["startupChanges"] });
      // Read the list again, so the page shows what Windows now says.
      void client.fetchQuery({ queryKey: ["startup"], queryFn: () => api.startup(true), staleTime: 0 });
    },
  });
  const p = preview.data;

  return (
    <section aria-label={`Turn off ${item.name}`} className="mt-3 space-y-3 rounded-lg border border-slate-700 bg-slate-900 p-4 text-sm">
      <div className="flex items-start justify-between gap-3">
        <h4 className="font-medium">Turn off “{item.name}” at sign-in</h4>
        <button onClick={onClose} className="text-xs text-sky-400 underline">Close</button>
      </div>
      {preview.isLoading && <p>Checking it again…</p>}
      {preview.isError && <p role="alert" className="text-red-400">{String(preview.error)}</p>}

      {p && !turnOff.isSuccess && (
        <>
          <p className="break-all text-xs text-slate-400">{p.details}</p>
          <ul className="list-disc space-y-1 pl-5 text-slate-300">
            <li>Windows will stop starting it when you sign in. This is the same switch as Task Manager’s Startup tab.</li>
            <li>Nothing is deleted or uninstalled. If it is running now, it keeps running until you close it.</li>
            <li>You can turn it back on from Activity, or from Task Manager.</li>
          </ul>
          {mode === "guided" ? (
            <div className="space-y-2">
              <label className="flex items-start gap-2">
                <input type="checkbox" checked={approved} onChange={(e) => setApproved(e.target.checked)} />
                I approve turning off “{item.name}” at sign-in.
              </label>
              <button
                onClick={() => turnOff.mutate(p.fingerprint)}
                disabled={!approved || turnOff.isPending}
                className="rounded bg-sky-700 px-4 py-1.5 hover:bg-sky-600 disabled:opacity-50"
              >
                {turnOff.isPending ? "Turning off…" : "Turn off"}
              </button>
            </div>
          ) : (
            <p className="text-slate-400">
              System Vitals is in Analyze Only mode, so it cannot change this.{" "}
              <button onClick={() => setPage("settings")} className="text-sky-400 underline">
                Change the mode in Settings
              </button>{" "}
              if you want to.
            </p>
          )}
        </>
      )}
      {turnOff.isError && <p role="alert" className="text-red-400">{String(turnOff.error)}</p>}
      {turnOff.isSuccess && (
        <p role="status" className="text-emerald-400">
          “{item.name}” is turned off and will not start at your next sign-in.{" "}
          <button onClick={() => setPage("activity")} className="text-sky-400 underline">
            Turn it back on from Activity
          </button>
        </p>
      )}
    </section>
  );
}
