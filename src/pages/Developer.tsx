import { useQuery, useQueryClient } from "@tanstack/react-query";
import { api } from "../api/client";
import type { DevKind, DevReport, DockerState } from "../api/types";
import { fmtBytes } from "../components/Bits";

const DOCKER: Record<DockerState, string> = {
  notInstalled: "Docker Desktop is not installed",
  notRunning: "Docker Desktop is installed but not running",
  running: "Docker is running",
  unreachable: "Docker Desktop is running but its engine did not answer",
};

const KIND: Record<DevKind, string> = {
  devServer: "Development server",
  buildDaemon: "Build daemon",
  database: "Database",
  runtime: "Runtime",
};

const duration = (secs: number) => (secs < 3600 ? `${Math.round(secs / 60)} min` : `${(secs / 3600).toFixed(1)} h`);

export default function Developer() {
  const client = useQueryClient();
  const { data: r, isLoading, isFetching, isError, error } = useQuery({
    queryKey: ["dev"],
    queryFn: () => api.devReport(false),
  });
  const refresh = () => client.fetchQuery({ queryKey: ["dev"], queryFn: () => api.devReport(true) });

  return (
    <div className="space-y-6">
      <header className="flex items-center justify-between">
        <h2 className="text-xl font-semibold">Developer environment</h2>
        <div className="flex items-center gap-3 text-xs text-slate-500">
          {r && <span>Read {new Date(r.collectedMs).toLocaleTimeString()}</span>}
          <button onClick={refresh} disabled={isFetching} className="rounded bg-slate-800 px-3 py-1.5 text-sm text-slate-200 hover:bg-slate-700 disabled:opacity-50">
            {isFetching ? "Reading…" : "Refresh"}
          </button>
        </div>
      </header>
      {isLoading && <p>Reading WSL, Docker and development processes…</p>}
      {isError && <p role="alert" className="text-red-400">Could not read the developer environment: {String(error)}</p>}
      {r && (
        <>
          {r.problems.length > 0 && (
            <ul role="alert" className="text-sm text-yellow-200">{r.problems.map((p) => <li key={p}>{p}</li>)}</ul>
          )}
          <Wsl r={r} />
          <Docker r={r} />
          <Processes r={r} />
          <p className="text-xs text-slate-500">
            Read-only: nothing is started, stopped or removed. Docker is read through its engine API; no commands are
            run. Commands shown are for you to run if you choose.
          </p>
        </>
      )}
    </div>
  );
}

function Section({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <section className="space-y-2 rounded-lg border border-slate-800 bg-slate-900 p-4">
      <h3 className="text-sm font-medium">{title}</h3>
      {children}
    </section>
  );
}

function Wsl({ r }: { r: DevReport }) {
  const w = r.wsl;
  return (
    <Section title="WSL">
      {w.distros.length === 0 ? (
        <p className="text-sm text-slate-400">No WSL distributions are registered for your account.</p>
      ) : (
        <p className="text-sm">
          Distributions: {w.distros.map((d) => `${d.name} (WSL ${d.version}${d.default ? ", default" : ""})`).join(", ")}
        </p>
      )}
      <p className="text-sm">
        Virtual machine:{" "}
        {w.vmRunning ? `running${w.vmMemoryBytes !== null ? `, using ${fmtBytes(w.vmMemoryBytes)}` : " (memory not readable)"}` : "not running"}
      </p>
      <p className="text-sm">
        Memory limit:{" "}
        {w.memoryLimit ?? (w.configFound ? "not set in .wslconfig (Windows default)" : "no .wslconfig file (Windows default)")}
      </p>
      {w.virtualDisks.length > 0 && (
        <table className="w-full text-sm">
          <tbody>
            {w.virtualDisks.map((d) => (
              <tr key={d.path} className="border-t border-slate-800">
                <td className="py-1 pr-2">{d.owner}</td>
                <td className="break-all py-1 pr-2 text-xs text-slate-400">{d.path}</td>
                <td className="whitespace-nowrap py-1 text-right tabular-nums">{fmtBytes(d.bytes)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </Section>
  );
}

function Docker({ r }: { r: DevReport }) {
  const d = r.docker;
  const s = d.space;
  const running = d.containers.filter((c) => c.state === "running").length;
  return (
    <Section title="Docker">
      <p className="text-sm">
        {DOCKER[d.state]}
        {d.version && ` (engine ${d.version})`}
        {d.detail && <span className="block text-xs text-slate-500">{d.detail}</span>}
      </p>
      {s && (
        <>
          <p className="text-sm">
            {running} running and {d.containers.length - running} stopped containers; {s.images} images; {s.volumes} volumes.
          </p>
          <table className="w-full text-sm">
            <tbody>
              {[
                ["Unused images", s.unusedImagesBytes, "docker image prune -a"],
                ["Unused build cache", s.buildCacheReclaimable, "docker builder prune"],
                ["Stopped containers", s.stoppedContainersBytes, "docker container prune"],
                ["Volumes (data, never counted as removable)", s.volumesBytes, ""],
              ].map(([label, bytes, cmd]) => (
                <tr key={label as string} className="border-t border-slate-800">
                  <td className="py-1 pr-2">{label}</td>
                  <td className="py-1 pr-2 font-mono text-xs text-slate-400">{cmd}</td>
                  <td className="py-1 text-right tabular-nums">{fmtBytes(bytes as number)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </>
      )}
      {d.containers.length > 0 && (
        <ul className="text-xs text-slate-400">
          {d.containers.map((c) => <li key={c.name}>{c.name} ({c.image}): {c.status}</li>)}
        </ul>
      )}
    </Section>
  );
}

function Processes({ r }: { r: DevReport }) {
  return (
    <Section title="Development processes">
      {r.apps.length > 0 && (
        <p className="text-sm">
          {r.apps.map((a) => `${a.name}: ${a.processes} processes, ${fmtBytes(a.memBytes)}`).join(" · ")}
        </p>
      )}
      {r.processes.length === 0 ? (
        <p className="text-sm text-slate-400">No development servers, runtimes, build daemons or databases are running.</p>
      ) : (
        <table className="w-full text-sm">
          <thead className="text-left text-slate-400">
            <tr>
              <th scope="col" className="py-1 font-normal">Process</th>
              <th scope="col" className="py-1 font-normal">Kind</th>
              <th scope="col" className="py-1 font-normal">Ports</th>
              <th scope="col" className="py-1 font-normal">Memory</th>
              <th scope="col" className="py-1 font-normal">Running</th>
            </tr>
          </thead>
          <tbody>
            {r.processes.map((p) => (
              <tr key={p.pid} className="border-t border-slate-800 align-top">
                <td className="py-1 pr-2">
                  {p.tool ? `${p.tool} (${p.name})` : p.name} <span className="text-xs text-slate-500">PID {p.pid}</span>
                  {p.orphaned && <span className="ml-2 rounded bg-yellow-900 px-1.5 text-xs text-yellow-100">left behind</span>}
                  <span className="block max-w-xl truncate text-xs text-slate-500" title={p.command}>{p.command}</span>
                </td>
                <td className="py-1 pr-2 text-xs">{KIND[p.kind]}</td>
                <td className="py-1 pr-2 tabular-nums">{p.ports.join(", ") || "—"}</td>
                <td className="py-1 pr-2 tabular-nums">{fmtBytes(p.memBytes)}</td>
                <td className="py-1 tabular-nums">{duration(p.uptimeSecs)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </Section>
  );
}
