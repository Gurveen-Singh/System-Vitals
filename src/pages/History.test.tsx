// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { TrendPoint } from "../api/types";
import History from "./History";

const point = (tsMs: number, cpuMax: number): TrendPoint => ({
  tsMs, samples: 10, cpuAvg: 20, cpuMax, memUsedAvg: 60, memUsedMax: 70, diskActiveAvg: 5, gpuAvg: null,
});
const trend = vi.fn(async (hours: number) => (hours === 1 ? [] : [point(Date.UTC(2026, 11, 17, 9), 40), point(Date.UTC(2026, 11, 17, 10), 87)]));
vi.mock("../api/client", () => ({
  api: { trend: (h: number) => trend(h), settings: async () => ({ settings: { retentionDays: 7 } }) },
}));
// The chart needs a real layout engine; its data preparation is tested in trendSeries.test.ts.
vi.mock("../components/TrendChart", () => ({ default: () => <div>chart</div> }));
afterEach(cleanup);

const show = () => render(<QueryClientProvider client={new QueryClient()}><History /></QueryClientProvider>);

it("summarises the peak and how much of the range has data", async () => {
  show();
  expect(await screen.findByText(/Highest CPU: 87%/)).toBeTruthy();
  expect(screen.getByText(/Data covers about 1% of this range/)).toBeTruthy();
  expect(screen.getByText("History is kept for 7 days (Settings).")).toBeTruthy();
  expect(trend).toHaveBeenCalledWith(24);
});

it("asks for the chosen range and says when nothing was saved", async () => {
  show();
  fireEvent.click(screen.getByRole("button", { name: "Last hour" }));
  await waitFor(() => expect(trend).toHaveBeenCalledWith(1));
  expect(await screen.findByText(/Nothing saved in this range/)).toBeTruthy();
  expect(screen.getByRole("button", { name: "Last hour" }).getAttribute("aria-pressed")).toBe("true");
});
