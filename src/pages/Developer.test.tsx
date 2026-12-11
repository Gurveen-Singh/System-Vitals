// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { DevReport } from "../api/types";
import Developer from "./Developer";

const GB = 1024 ** 3;
let report: DevReport;
vi.mock("../api/client", () => ({ api: { devReport: async () => report } }));
afterEach(cleanup);

const base = (): DevReport => ({
  collectedMs: 0,
  wsl: { distros: [], virtualDisks: [], vmRunning: false, vmMemoryBytes: null, memoryLimit: null, configFound: false },
  docker: { state: "notRunning", version: null, detail: null, space: null, containers: [] },
  apps: [],
  processes: [],
  problems: [],
});

const show = () =>
  render(
    <QueryClientProvider client={new QueryClient()}>
      <Developer />
    </QueryClientProvider>,
  );

it("explains an empty environment", async () => {
  report = base();
  show();
  expect(await screen.findByText("Docker Desktop is installed but not running")).toBeTruthy();
  expect(screen.getByText(/No WSL distributions/)).toBeTruthy();
  expect(screen.getByText(/no .wslconfig file/)).toBeTruthy();
});

it("shows Docker space with volumes kept apart, and flags left-behind processes", async () => {
  report = base();
  report.docker = {
    state: "running", version: "27.1", detail: null,
    space: { images: 4, imagesBytes: 6 * GB, unusedImagesBytes: 3 * GB, buildCacheBytes: GB, buildCacheReclaimable: GB,
      volumes: 2, volumesBytes: 9 * GB, stoppedContainersBytes: 0 },
    containers: [{ name: "db", image: "postgres", state: "exited", status: "Exited (0) 2 days ago", writableBytes: 0 }],
  };
  report.wsl = { ...report.wsl, vmRunning: true, vmMemoryBytes: 2 * GB, memoryLimit: "4GB", configFound: true };
  report.processes = [
    { pid: 7, name: "node.exe", kind: "devServer", tool: "Vite", ports: [5173], memBytes: 100 * 1024 ** 2, uptimeSecs: 600, orphaned: false, command: "node vite" },
    { pid: 8, name: "node.exe", kind: "runtime", tool: null, ports: [], memBytes: 50 * 1024 ** 2, uptimeSecs: 9000, orphaned: true, command: "node old.js" },
  ];
  show();
  expect(await screen.findByText("Docker is running (engine 27.1)")).toBeTruthy();
  expect(screen.getByText("docker image prune -a")).toBeTruthy();
  expect(screen.getByText("Volumes (data, never counted as removable)")).toBeTruthy();
  expect(screen.getByText(/0 running and 1 stopped/)).toBeTruthy();
  expect(screen.getByText("Memory limit: 4GB")).toBeTruthy();
  expect(screen.getByText("5173")).toBeTruthy();
  expect(screen.getAllByText("left behind")).toHaveLength(1);
});
