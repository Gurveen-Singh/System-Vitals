// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Settings as SettingsData } from "../api/types";
import { fromDraft, toDraft } from "../settingsForm";
import Settings from "./Settings";

const fixture: SettingsData = {
  mode: "analyzeOnly",
  sampleIntervalSecs: 5,
  retentionDays: 7,
  thresholds: {
    windowSecs: 300, minSamples: 12, sustainedFraction: 0.8, cpuHighPercent: 85,
    cpuThrottleFreqPercent: 70, cpuHotC: 90, memLowAvailablePercent: 10, hardFaultsHigh: 200,
    diskBusyPercent: 90, diskLatencyMs: 50, diskQueue: 4, freeSpaceLowPercent: 10,
    leakGrowthBytesPerMin: 50 * 1048576, vmMemoryPercent: 25, programCpuPercent: 25,
    signinSlowSecs: 30, startupItemsMany: 8, appCrashesMany: 3, reclaimableGb: 5, devServersMany: 3, virtualDiskLargeGb: 30,
  },
};

const save = vi.fn<(s: SettingsData) => Promise<void>>();
vi.mock("../api/client", () => ({
  api: {
    settings: async () => ({ settings: fixture, defaults: fixture, warning: null, logFile: "C:\\logs\\system-vitals.log" }),
    saveSettings: (s: SettingsData) => save(s),
    savedSampleCount: async () => 10,
    clearHistory: async () => 0,
  },
}));

beforeEach(() => { save.mockReset(); save.mockResolvedValue(); });
afterEach(cleanup);

const show = () =>
  render(
    <QueryClientProvider client={new QueryClient({ defaultOptions: { mutations: { retry: false } } })}>
      <Settings />
    </QueryClientProvider>,
  );

describe("settings form values", () => {
  it("converts units and leaves untouched values exact", () => {
    const draft = toDraft(fixture);
    expect(draft.sustainedFraction).toBe("80");
    expect(draft.leakGrowthBytesPerMin).toBe("50");
    expect(fromDraft(draft, fixture)).toEqual({ settings: fixture });
    const changed = fromDraft({ ...draft, sustainedFraction: "90" }, fixture);
    expect("settings" in changed && changed.settings.thresholds.sustainedFraction).toBe(0.9);
  });

  it("rejects blank and fractional whole-number fields", () => {
    const draft = toDraft(fixture);
    expect(fromDraft({ ...draft, cpuHighPercent: "" }, fixture)).toHaveProperty("error");
    expect(fromDraft({ ...draft, minSamples: "6.5" }, fixture)).toHaveProperty("error");
  });
});

describe("Settings page", () => {
  it("saves an edited threshold", async () => {
    show();
    fireEvent.change(await screen.findByLabelText("High CPU (%)"), { target: { value: "70" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(save).toHaveBeenCalledTimes(1));
    expect(save.mock.calls[0][0].thresholds.cpuHighPercent).toBe(70);
  });

  it("saves the operating mode only when chosen and saved", async () => {
    show();
    const guided = await screen.findByRole("radio", { name: /Guided/ });
    expect((screen.getByRole("radio", { name: /Analyze Only/ }) as HTMLInputElement).checked).toBe(true);
    fireEvent.click(guided);
    expect(save).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(save).toHaveBeenCalledTimes(1));
    expect(save.mock.calls[0][0].mode).toBe("guided");
  });

  it("requires confirmation before shortening history", async () => {
    show();
    fireEvent.change(await screen.findByLabelText("History retention (days)"), { target: { value: "2" } });
    const button = screen.getByRole("button", { name: "Save" }) as HTMLButtonElement;
    expect(button.disabled).toBe(true);
    fireEvent.click(screen.getByRole("checkbox"));
    expect(button.disabled).toBe(false);
  });

  it("shows the backend's validation message", async () => {
    save.mockRejectedValue("High CPU (%) must be between 50 and 100");
    show();
    fireEvent.change(await screen.findByLabelText("High CPU (%)"), { target: { value: "5" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    expect((await screen.findByRole("alert")).textContent).toContain("between 50 and 100");
  });
});
