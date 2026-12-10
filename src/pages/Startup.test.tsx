// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { StartupItem, StartupReport } from "../api/types";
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
    item({ name: "Chat app", running: { processes: 2, memBytes: 200 * 1048576 } }),
    item({ name: "Old helper", enabled: false }),
    item({ name: "OneDrive", microsoft: true, signature: { status: "trusted", publisher: "Microsoft Corporation" } }),
    item({ name: "Vendor service", source: "service", trigger: "automatic" }),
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

vi.mock("../api/client", () => ({ api: { startup: async () => report } }));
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
  expect(screen.getByText("Non-Microsoft programs that start").nextSibling?.textContent).toBe("1");
});

it("hides Microsoft items and services until asked", async () => {
  show();
  expect(await screen.findByText("Chat app")).toBeTruthy();
  expect(screen.getByText("Yes, 200.0 MB")).toBeTruthy();
  expect(screen.queryByText("OneDrive")).toBeNull();
  expect(screen.queryByText("Vendor service")).toBeNull();
  fireEvent.click(screen.getByLabelText("Show Microsoft items"));
  fireEvent.click(screen.getByLabelText("Show services"));
  expect(screen.getByText("OneDrive")).toBeTruthy();
  expect(screen.getByText("Vendor service")).toBeTruthy();
});
