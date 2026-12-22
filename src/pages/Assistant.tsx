import { useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { api } from "../api/client";
import type { Brief, Provider, Turn } from "../api/types";

type Way = "copy" | "api" | "local";

/** Text put before the summary when it is copied into a chat app. */
export const COPY_INTRO =
  "Below is a summary from System Vitals, a Windows performance app that measured my computer. " +
  "Please explain in plain language what is slowing it down and why, using only this evidence, " +
  "and say when the evidence is not enough to be sure.\n\n";

const PROVIDERS: { id: Provider; label: string; keyHelp: string }[] = [
  { id: "anthropic", label: "Anthropic (Claude)", keyHelp: "Create a key in the Claude Console (console.anthropic.com). A Claude Pro subscription does not include API access." },
  { id: "openAi", label: "OpenAI (GPT)", keyHelp: "Create a key on the OpenAI Platform (platform.openai.com). A ChatGPT subscription does not include API access." },
];
const DEFAULT_MODEL: Partial<Record<Provider, string>> = { anthropic: "claude-opus-5-5" };

/** Small persisted preferences (not secret: keys live in Windows Credential Manager). */
function usePref<T extends string | boolean>(name: string, initial: T): [T, (v: T) => void] {
  const [value, setValue] = useState<T>(() => {
    const saved = localStorage.getItem(`assistant.${name}`);
    if (saved === null) return initial;
    return (typeof initial === "boolean" ? saved === "true" : saved) as T;
  });
  return [value, (v: T) => { localStorage.setItem(`assistant.${name}`, String(v)); setValue(v); }];
}

export default function Assistant() {
  const [way, setWay] = usePref<Way>("way", "copy");
  const [includePrograms, setIncludePrograms] = usePref<boolean>("includePrograms", true);
  const brief = useMutation({ mutationFn: () => api.assistantBrief(includePrograms) });
  const [copied, setCopied] = useState(false);

  const copy = async (b: Brief) => {
    await navigator.clipboard.writeText(COPY_INTRO + b.text);
    setCopied(true);
  };

  return (
    <div className="max-w-3xl space-y-6">
      <h2 className="text-xl font-semibold">Assistant</h2>
      <p className="text-sm text-slate-400">
        An AI model can explain the findings in plain language and answer questions. It cannot change anything on
        this computer. You see exactly what it is given before anything is copied or sent.
      </p>

      <fieldset className="space-y-2 rounded-lg border border-slate-800 bg-slate-900 p-4 text-sm">
        <legend className="px-1 font-medium">How to ask</legend>
        {([
          ["copy", "Copy to your chat", "Uses your Claude or ChatGPT subscription. System Vitals sends nothing: you paste the summary into claude.ai or chatgpt.com."],
          ["api", "Your API key", "System Vitals sends the summary and your questions to Anthropic or OpenAI. Needs an API key, billed by the provider per use."],
          ["local", "Local model", "Uses Ollama on this computer. Nothing leaves this computer."],
        ] as const).map(([id, label, help]) => (
          <label key={id} className="flex items-start gap-2">
            <input type="radio" name="way" checked={way === id} onChange={() => setWay(id)} />
            <span>{label}<span className="block text-xs text-slate-500">{help}</span></span>
          </label>
        ))}
      </fieldset>

      <section aria-labelledby="shared" className="space-y-2 rounded-lg border border-slate-800 bg-slate-900 p-4 text-sm">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <h3 id="shared" className="font-medium">What the assistant sees</h3>
          <div className="flex items-center gap-3">
            <label className="flex items-center gap-1 text-xs">
              <input
                type="checkbox"
                checked={includePrograms}
                onChange={(e) => { setIncludePrograms(e.target.checked); brief.reset(); setCopied(false); }}
              />
              Include program names
            </label>
            <button onClick={() => { setCopied(false); brief.mutate(); }} disabled={brief.isPending} className="rounded bg-slate-800 px-3 py-1.5 hover:bg-slate-700 disabled:opacity-50">
              {brief.isPending ? "Preparing…" : brief.data ? "Prepare again" : "Prepare summary"}
            </button>
          </div>
        </div>
        <p className="text-xs text-slate-500">
          The current findings, health score and a hardware summary. File paths, your user name and the computer's
          name are always removed.
        </p>
        {brief.isError && <p role="alert" className="text-red-400">{String(brief.error)}</p>}
        {brief.data && (
          <textarea aria-label="Summary" readOnly value={brief.data.text} className="h-64 w-full rounded border border-slate-800 bg-slate-950 p-2 font-mono text-xs" />
        )}
        {brief.data && way === "copy" && (
          <div className="space-y-1">
            <button onClick={() => void copy(brief.data)} className="rounded bg-sky-700 px-4 py-1.5 hover:bg-sky-600">Copy summary</button>
            {copied && <p role="status" className="text-emerald-400">Copied. Paste it into claude.ai or chatgpt.com.</p>}
          </div>
        )}
      </section>

      {way !== "copy" && <Chat way={way} brief={brief.data} />}
    </div>
  );
}

function Chat({ way, brief }: { way: "api" | "local"; brief: Brief | undefined }) {
  const client = useQueryClient();
  const [apiProvider, setApiProvider] = usePref<Provider>("provider", "anthropic");
  const provider: Provider = way === "local" ? "local" : apiProvider;
  const [model, setModel] = usePref<string>(`model.${provider}`, DEFAULT_MODEL[provider] ?? "");
  const [keyText, setKeyText] = useState("");
  const [question, setQuestion] = useState("");
  const [history, setHistory] = useState<(Turn & { note?: string })[]>([]);

  const keys = useQuery({ queryKey: ["assistantKeys"], queryFn: api.assistantKeys, enabled: way === "api" });
  const hasKey = provider === "local" || (provider === "anthropic" ? keys.data?.anthropic : keys.data?.openAi) === true;
  const models = useMutation({ mutationFn: () => api.assistantModels(provider) });
  const saveKey = useMutation({
    mutationFn: () => api.assistantSaveKey(provider, keyText),
    onSuccess: () => { setKeyText(""); void client.invalidateQueries({ queryKey: ["assistantKeys"] }); },
  });
  const forgetKey = useMutation({
    mutationFn: () => api.assistantForgetKey(provider),
    onSuccess: () => void client.invalidateQueries({ queryKey: ["assistantKeys"] }),
  });
  const ask = useMutation({
    mutationFn: (q: string) => api.assistantAsk(provider, model, brief!.id, history.map(({ role, text }) => ({ role, text })), q),
    onSuccess: (reply, q) => {
      const note = [
        reply.declined && "The model declined to answer this.",
        reply.truncated && "The answer was cut off at the length limit.",
        reply.inputTokens !== null && reply.outputTokens !== null && `${reply.inputTokens.toLocaleString()} tokens in, ${reply.outputTokens.toLocaleString()} out`,
      ].filter(Boolean).join(" · ");
      setHistory((h) => [...h, { role: "user", text: q }, { role: "assistant", text: reply.text || "(no answer)", note }]);
      setQuestion("");
    },
  });
  const p = PROVIDERS.find((x) => x.id === provider);

  return (
    <section aria-labelledby="ask" className="space-y-3 rounded-lg border border-slate-800 bg-slate-900 p-4 text-sm">
      <h3 id="ask" className="font-medium">Ask</h3>
      {way === "api" && (
        <div className="space-y-2">
          <label className="flex items-center gap-2">
            Provider
            <select value={apiProvider} onChange={(e) => { setApiProvider(e.target.value as Provider); models.reset(); }} className="rounded border border-slate-700 bg-slate-950 px-2 py-1">
              {PROVIDERS.map((x) => <option key={x.id} value={x.id}>{x.label}</option>)}
            </select>
          </label>
          {hasKey ? (
            <p className="text-xs text-slate-400">
              An API key is saved for {p?.label} (in Windows Credential Manager).{" "}
              <button onClick={() => forgetKey.mutate()} className="text-sky-400 underline">Forget key</button>
            </p>
          ) : (
            <div className="space-y-1">
              <p className="text-xs text-slate-500">{p?.keyHelp}</p>
              <div className="flex gap-2">
                <input
                  type="password"
                  aria-label="API key"
                  autoComplete="off"
                  value={keyText}
                  onChange={(e) => setKeyText(e.target.value)}
                  className="w-80 rounded border border-slate-700 bg-slate-950 px-2 py-1"
                />
                <button onClick={() => saveKey.mutate()} disabled={!keyText || saveKey.isPending} className="rounded bg-slate-800 px-3 py-1 hover:bg-slate-700 disabled:opacity-50">Save key</button>
              </div>
              {saveKey.isError && <p role="alert" className="text-red-400">{String(saveKey.error)}</p>}
            </div>
          )}
        </div>
      )}

      <div className="flex flex-wrap items-center gap-2">
        <label className="flex items-center gap-2">
          Model
          {models.data ? (
            <select value={model} onChange={(e) => setModel(e.target.value)} className="rounded border border-slate-700 bg-slate-950 px-2 py-1">
              {!models.data.some((m) => m.id === model) && <option value={model}>{model || "Choose a model"}</option>}
              {models.data.map((m) => <option key={m.id} value={m.id}>{m.name}</option>)}
            </select>
          ) : (
            <span className="text-slate-300">{model || "none chosen"}</span>
          )}
        </label>
        <button onClick={() => models.mutate()} disabled={!hasKey || models.isPending} className="text-xs text-sky-400 underline disabled:opacity-50">
          {models.isPending ? "Loading…" : "Choose from the provider's list"}
        </button>
      </div>
      {models.isError && <p role="alert" className="text-red-400">{String(models.error)}</p>}

      {history.length > 0 && (
        <ol className="space-y-2">
          {history.map((t, i) => (
            <li key={i} className={`whitespace-pre-wrap rounded p-2 ${t.role === "user" ? "bg-slate-800" : "border border-slate-800"}`}>
              <span className="block text-xs text-slate-500">{t.role === "user" ? "You" : `${model} (AI)`}</span>
              {t.text}
              {t.note && <span className="block text-xs text-slate-500">{t.note}</span>}
            </li>
          ))}
        </ol>
      )}
      {!brief && <p className="text-slate-400">Prepare the summary above first; questions are about that summary.</p>}
      <div className="flex gap-2">
        <textarea
          aria-label="Question"
          value={question}
          onChange={(e) => setQuestion(e.target.value)}
          placeholder="Why is my computer slow?"
          className="h-16 flex-1 rounded border border-slate-700 bg-slate-950 p-2"
        />
        <button
          onClick={() => ask.mutate(question.trim())}
          disabled={!brief || !hasKey || !model || !question.trim() || ask.isPending}
          className="rounded bg-sky-700 px-4 hover:bg-sky-600 disabled:opacity-50"
        >
          {ask.isPending ? "Asking…" : "Send"}
        </button>
      </div>
      {ask.isError && <p role="alert" className="text-red-400">{String(ask.error)}</p>}
      <p className="text-xs text-slate-500">
        Answers come from the AI model, not from System Vitals' measurements; check them against the findings. Any fix
        still has to be reviewed and approved in System Vitals.
      </p>
    </section>
  );
}
