import { lazy, Suspense } from "react";
import { useQuery } from "@tanstack/react-query";
import { api } from "./api/client";
import { useUi, type Page } from "./store";
import Dashboard from "./pages/Dashboard";

// Only the Dashboard is needed at start; other pages are loaded when first opened.
const Diagnostics = lazy(() => import("./pages/Diagnostics"));
const Processes = lazy(() => import("./pages/Processes"));
const Startup = lazy(() => import("./pages/Startup"));
const Storage = lazy(() => import("./pages/Storage"));
const Developer = lazy(() => import("./pages/Developer"));
const Settings = lazy(() => import("./pages/Settings"));
const Activity = lazy(() => import("./pages/Activity"));
const History = lazy(() => import("./pages/History"));
const Assistant = lazy(() => import("./pages/Assistant"));

const NAV: { id: Page; label: string }[] = [
  { id: "dashboard", label: "Dashboard" },
  { id: "history", label: "History" },
  { id: "diagnostics", label: "Diagnostic Center" },
  { id: "assistant", label: "Assistant" },
  { id: "processes", label: "Process Explorer" },
  { id: "startup", label: "Startup" },
  { id: "storage", label: "Storage" },
  { id: "developer", label: "Developer" },
  { id: "activity", label: "Activity" },
  { id: "settings", label: "Settings" },
];

export default function App() {
  const { page, setPage } = useUi();
  const mode = useQuery({ queryKey: ["settings"], queryFn: api.settings }).data?.settings.mode;
  return (
    <div className="flex h-screen">
      <nav aria-label="Primary" className="w-52 shrink-0 border-r border-slate-800 p-3">
        <h1 className="mb-4 px-2 text-lg font-semibold">System Vitals</h1>
        <p className="mb-3 px-2 text-xs text-slate-400">Mode: {mode === "guided" ? "Guided" : "Analyze Only"}</p>
        <ul className="space-y-1">
          {NAV.map((n) => (
            <li key={n.id}>
              <button
                onClick={() => setPage(n.id)}
                aria-current={page === n.id ? "page" : undefined}
                className={`w-full rounded px-2 py-1.5 text-left text-sm ${
                  page === n.id ? "bg-slate-800 text-white" : "text-slate-400 hover:bg-slate-900"
                }`}
              >
                {n.label}
              </button>
            </li>
          ))}
        </ul>
      </nav>
      <main className="flex-1 overflow-auto p-6">
        <Suspense fallback={<p className="text-sm text-slate-500">Loading…</p>}>
          {page === "dashboard" && <Dashboard />}
          {page === "history" && <History />}
          {page === "diagnostics" && <Diagnostics />}
          {page === "assistant" && <Assistant />}
          {page === "processes" && <Processes />}
          {page === "startup" && <Startup />}
          {page === "storage" && <Storage />}
          {page === "developer" && <Developer />}
          {page === "activity" && <Activity />}
          {page === "settings" && <Settings />}
        </Suspense>
      </main>
    </div>
  );
}
