import { useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { api } from "../api/client";
import type { Settings as SettingsData, SettingsView } from "../api/types";
import ClearHistory from "../components/ClearHistory";
import { fromDraft, SECTIONS, toDraft, type Draft } from "../settingsForm";

export default function Settings() {
  const { data, isError, error } = useQuery({ queryKey: ["settings"], queryFn: api.settings });
  return (
    <div className="max-w-2xl space-y-6">
      <h2 className="text-xl font-semibold">Settings</h2>
      {isError && <p role="alert" className="text-red-400">Could not load settings: {String(error)}</p>}
      {data && <Form view={data} />}
      <ClearHistory />
    </div>
  );
}

function Form({ view }: { view: SettingsView }) {
  const client = useQueryClient();
  const [draft, setDraft] = useState<Draft>(() => toDraft(view.settings));
  const [confirmed, setConfirmed] = useState(false);
  const [mode, setMode] = useState(view.settings.mode);
  const [problem, setProblem] = useState<string | null>(null);

  const save = useMutation({
    mutationFn: (s: SettingsData) => api.saveSettings(s),
    onSuccess: () => {
      setConfirmed(false);
      void client.invalidateQueries({ queryKey: ["settings"] });
      void client.invalidateQueries({ queryKey: ["report"] });
    },
  });

  const shortensHistory = Number(draft.retentionDays) < view.settings.retentionDays;

  const edit = (next: Draft) => {
    setDraft(next);
    setProblem(null);
    save.reset();
  };

  const submit = (e: React.FormEvent) => {
    e.preventDefault();
    const result = fromDraft(draft, view.settings);
    if ("error" in result) setProblem(result.error);
    else save.mutate({ ...result.settings, mode });
  };

  return (
    <form onSubmit={submit} noValidate className="space-y-6">
      <fieldset className="space-y-2 rounded-lg border border-slate-800 bg-slate-900 p-4">
        <legend className="px-1 text-sm font-medium">Changes to this computer</legend>
        {([
          ["analyzeOnly", "Analyze Only", "Nothing on your system is changed."],
          ["guided", "Guided", "Fixes can be made. Each one is shown first and needs your approval."],
        ] as const).map(([value, label, help]) => (
          <label key={value} className="flex items-start gap-2 text-sm">
            <input type="radio" name="mode" checked={mode === value} onChange={() => { setMode(value); save.reset(); }} />
            <span>
              {label}
              <span className="block text-xs text-slate-500">{help}</span>
            </span>
          </label>
        ))}
      </fieldset>
      {view.warning && <p role="alert" className="rounded border border-yellow-800 p-3 text-sm text-yellow-200">{view.warning}</p>}
      {SECTIONS.map((section) => (
        <fieldset key={section.title} className="space-y-3 rounded-lg border border-slate-800 bg-slate-900 p-4">
          <legend className="px-1 text-sm font-medium">{section.title}</legend>
          {section.fields.map((f) => (
            <div key={f.key} className="flex items-start justify-between gap-4">
              <div>
                <label htmlFor={f.key} className="text-sm">{f.label}</label>
                <p id={`${f.key}-help`} className="text-xs text-slate-500">{f.help}</p>
              </div>
              <input
                id={f.key}
                aria-describedby={`${f.key}-help`}
                type="number"
                step="any"
                value={draft[f.key] ?? ""}
                onChange={(e) => edit({ ...draft, [f.key]: e.target.value })}
                className="w-28 rounded border border-slate-700 bg-slate-950 px-2 py-1 text-right text-sm tabular-nums"
              />
            </div>
          ))}
        </fieldset>
      ))}

      {shortensHistory && (
        <label className="flex items-start gap-2 text-sm text-yellow-200">
          <input type="checkbox" checked={confirmed} onChange={(e) => setConfirmed(e.target.checked)} />
          Shorter retention permanently deletes older history. This cannot be undone.
        </label>
      )}
      {(problem || save.isError) && <p role="alert" className="text-sm text-red-400">{problem ?? String(save.error)}</p>}
      {save.isSuccess && <p role="status" className="text-sm text-emerald-400">Saved. Changes apply without a restart.</p>}

      <p className="text-xs text-slate-500">
        Log file: {view.logFile ?? "not available"}. It stays on this computer, holds at most about 4 MB, and records
        only events, durations and counts: no file names, user names or event text.
      </p>

      <div className="flex gap-3">
        <button
          type="submit"
          disabled={save.isPending || (shortensHistory && !confirmed)}
          className="rounded bg-sky-700 px-4 py-1.5 text-sm hover:bg-sky-600 disabled:opacity-50"
        >
          Save
        </button>
        <button type="button" onClick={() => { edit(toDraft(view.defaults)); setMode(view.defaults.mode); }} className="rounded bg-slate-800 px-4 py-1.5 text-sm hover:bg-slate-700">
          Fill in defaults
        </button>
      </div>
    </form>
  );
}
