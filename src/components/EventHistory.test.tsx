// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { HealthEvent, WindowsHealth } from "../api/types";
import EventHistory, { groupEvents } from "./EventHistory";

const ev = (over: Partial<HealthEvent>): HealthEvent => ({
  kind: "appCrash", timeMs: 2e12, subject: "a.exe", detail: "", resolved: false, ...over,
});

const health: WindowsHealth = {
  collectedMs: 3e12,
  events: [
    ev({ subject: "a.exe", detail: "exception c0000005", timeMs: 3e12 }),
    ev({ kind: "storeAppUpdateFailed", subject: "9N0DX20HK701-Microsoft.WindowsTerminal" }),
    ev({ subject: "a.exe", timeMs: 1e12 }),
  ],
  restartPending: true,
  problems: [],
};

vi.mock("../api/client", () => ({ api: { windowsHealth: async () => health } }));
afterEach(cleanup);

it("groups events by kind and subject, newest group first", () => {
  const g = groupEvents(health.events);
  expect(g.map((x) => [x.subject, x.events.length])).toEqual([["a.exe", 2], ["9N0DX20HK701-Microsoft.WindowsTerminal", 1]]);
});

it("shows grouped events, restart state and Store retries", async () => {
  render(
    <QueryClientProvider client={new QueryClient()}>
      <EventHistory />
    </QueryClientProvider>,
  );
  expect(await screen.findByText("A restart is waiting to finish updates.")).toBeTruthy();
  expect(screen.getByText("exception c0000005")).toBeTruthy();
  expect(screen.getByText("Retried by the Store")).toBeTruthy();
  expect(screen.getByText("2")).toBeTruthy();
});
