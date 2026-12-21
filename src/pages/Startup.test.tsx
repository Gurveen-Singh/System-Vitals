// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Mode, StartupChange, StartupItem, StartupReport } from "../api/types";
import Startup from "./Startup";

const item = (over: Partial<StartupItem> & { name: string }): StartupItem => ({
  source: "runKeyUser",
  trigger: "signIn",
  command: "",
  exePath: null,
  enabled: true,
  signature: { status: "trusted", publisher: "Contoso Ltd" },
  microsoft: false,
  running: null,
  ...over,
});

const report: StartupReport = {
  collectedMs: Date.UTC(2026, 11, 10, 12),
  items: [
    item({ name: "Chat app", running: { processes: 2, memBytes: 200 * 1048576, cpuSeconds: 95, avgCpuPercent: 1.25, readBytes: 0, startedMs: Date.UTC(2026, 11, 10, 9) } }),
    item({ name: "Old helper", enabled: false }),
    item({ name: "OneDrive", microsoft: true, signature: { status: "trusted", publisher: "Microsoft Corporation" } }),
    item({ name: "Vendor service", source: "service", trigger: "automatic" }),
    item({ name: "Machine tool", source: "runKeyMachine" }),
  ],
  signIns: [
    { atMs: 3e12, startupAfterMs: 20_000 },
    { atMs: 2e12, startupAfterMs: 40_000 },
    { atMs: 1e12, startupAfterMs: 10_000 },
  ],
  boots: [3e12],
  unexpectedShutdowns: [2e12],
  problems: ["Scheduled tasks: 2 folders or tasks could not be read without administrator rights"],
};

let mode: Mode = "guided";
const turnOff = vi.fn(async (_source: string, _name: string, _fingerprint: string): Promise<StartupChange> => ({
  id: 1, createdMs: 0, source: "runKeyUser", name: "Chat app", status: "turnedOff", reason: null, before: null,
}));
vi.mock("../api/client", () => ({
  api: {
    startup: async () => report,
    settings: async () => ({ settings: { mode } }),
    previewStartupChange: async (source: string, name: string) => ({
      handler: { id: "startupItemOff", title: "t", changes: "c", undoable: true, requiresAdmin: source === "runKeyMachine" },
      source, name, details: "C:\\Apps\\chat.exe --tray", fingerprint: "fp1",
    }),
    turnOffStartupItem: (s: string, n: string, f: string) => turnOff(s, n, f),
    bootTiming: async () => null,
    readBootTiming: async () => ({ boots: [{ atMs: Date.UTC(2026, 11, 20, 8), bootMs: 41_000, mainPathMs: 21_000, postBootMs: 20_000 }], delays: [], readMs: 0 }),
    adminStatus: async () => ({ available: true, protectedLocation: false, signed: false, problem: null }),
  },
}));
beforeEach(() => { mode = "guided"; turnOff.mockClear(); });
afterEach(cleanup);

const show = () =>
  render(
    <QueryClientProvider client={new QueryClient()}>
      <Startup />
    </QueryClientProvider>,
  );

it("summarises sign-in time, counts and unreadable sources", async () => {
  show();
  expect(await screen.findByText("20 s")).toBeTruthy(); // median of 20, 40, 10
  expect(screen.getByText(/could not be read without administrator rights/)).toBeTruthy();
  // Chat app and Old helper are non-Microsoft, non-service; only Chat app is on.
  expect(screen.getByText("Non-Microsoft programs that start").nextSibling?.textContent).toBe("2");
});

it("hides Microsoft items and services until asked", async () => {
  show();
  expect(await screen.findByText("Chat app")).toBeTruthy();
  expect(screen.getByText("Yes, 200.0 MB, 1.3% CPU on average")).toBeTruthy();
  expect(screen.getByText(/95 s CPU time since/)).toBeTruthy();
  expect(screen.queryByText("OneDrive")).toBeNull();
  expect(screen.queryByText("Vendor service")).toBeNull();
  fireEvent.click(screen.getByLabelText("Show Microsoft items"));
  fireEvent.click(screen.getByLabelText("Show services"));
  expect(screen.getByText("OneDrive")).toBeTruthy();
  expect(screen.getByText("Vendor service")).toBeTruthy();
});

it("offers Turn off only for the user's own programs that are on", async () => {
  show();
  await screen.findByText("Chat app");
  expect(screen.getByRole("button", { name: "Turn off Chat app" })).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Turn off Old helper" })).toBeNull(); // already off
  // Programs for all users can be turned off too, with Windows' administrator prompt.
  expect(screen.getByRole("button", { name: "Turn off Machine tool" })).toBeTruthy();
});

it("changes nothing until the program is reviewed and approved", async () => {
  show();
  fireEvent.click(await screen.findByRole("button", { name: "Turn off Chat app" }));
  expect(await screen.findByText("C:\\Apps\\chat.exe --tray")).toBeTruthy();
  expect(screen.getByText(/Nothing is deleted or uninstalled/)).toBeTruthy();
  const button = screen.getByRole("button", { name: "Turn off" }) as HTMLButtonElement;
  expect(button.disabled).toBe(true);
  expect(turnOff).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("checkbox", { name: /I approve turning off/ }));
  fireEvent.click(button);
  await waitFor(() => expect(turnOff).toHaveBeenCalledWith("runKeyUser", "Chat app", "fp1"));
  expect(await screen.findByText(/will not start at your next sign-in/)).toBeTruthy();
});

it("cannot change anything in Analyze Only mode", async () => {
  mode = "analyzeOnly";
  show();
  fireEvent.click(await screen.findByRole("button", { name: "Turn off Chat app" }));
  expect(await screen.findByText(/Analyze Only mode/)).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Turn off" })).toBeNull();
  expect(screen.queryByRole("checkbox", { name: /I approve/ })).toBeNull();
});

it("reads start-up times only when asked", async () => {
  show();
  fireEvent.click(await screen.findByRole("button", { name: "Read start-up times" }));
  expect(await screen.findByText("41 s")).toBeTruthy();
  expect(screen.getByText("21 s")).toBeTruthy();
});

it("warns before an all-users change that Windows will ask for permission", async () => {
  show();
  fireEvent.click(await screen.findByRole("button", { name: "Turn off Machine tool" }));
  expect(await screen.findByText(/Windows will ask for administrator permission/)).toBeTruthy();
  expect(await screen.findByText(/cannot be checked against tampering/)).toBeTruthy();
});
