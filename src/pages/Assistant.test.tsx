// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import Assistant, { COPY_INTRO } from "./Assistant";

const brief = vi.fn(async (_programs: boolean) => ({ id: "b1", text: "# System Vitals summary\nMemory is running low" }));
const ask = vi.fn(async (..._args: unknown[]) => ({ text: "Close some tabs.", inputTokens: 1200, outputTokens: 40, declined: false, truncated: false }));
const saveKey = vi.fn(async (_p: string, _k: string) => {});
let keys = { anthropic: false, openAi: false };
vi.mock("../api/client", () => ({
  api: {
    assistantBrief: (p: boolean) => brief(p),
    assistantAsk: (...a: unknown[]) => ask(...a),
    assistantKeys: async () => keys,
    assistantSaveKey: (p: string, k: string) => saveKey(p, k),
    assistantForgetKey: async () => {},
    assistantModels: async () => [{ id: "claude-opus-5-5", name: "Claude Opus 5.5" }],
  },
}));
const writeText = vi.fn(async (_t: string) => {});
beforeEach(() => {
  localStorage.clear();
  keys = { anthropic: false, openAi: false };
  brief.mockClear(); ask.mockClear(); saveKey.mockClear(); writeText.mockClear();
  Object.assign(navigator, { clipboard: { writeText } });
});
afterEach(cleanup);

const show = () => render(<QueryClientProvider client={new QueryClient()}><Assistant /></QueryClientProvider>);

it("shows the summary before copying it, and copies exactly that", async () => {
  show();
  expect(screen.queryByRole("button", { name: "Copy summary" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Prepare summary" }));
  expect(((await screen.findByLabelText("Summary")) as HTMLTextAreaElement).value).toContain("Memory is running low");
  fireEvent.click(screen.getByRole("button", { name: "Copy summary" }));
  await waitFor(() => expect(writeText).toHaveBeenCalledWith(COPY_INTRO + "# System Vitals summary\nMemory is running low"));
  expect(await screen.findByText(/Paste it into claude.ai/)).toBeTruthy();
  expect(ask).not.toHaveBeenCalled();
});

it("can leave program names out", async () => {
  show();
  fireEvent.click(screen.getByLabelText("Include program names"));
  fireEvent.click(screen.getByRole("button", { name: "Prepare summary" }));
  await waitFor(() => expect(brief).toHaveBeenCalledWith(false));
});

it("needs a key and a prepared summary before anything is sent", async () => {
  show();
  fireEvent.click(screen.getByLabelText(/Your API key/));
  const send = (await screen.findByRole("button", { name: "Send" })) as HTMLButtonElement;
  fireEvent.change(screen.getByLabelText("Question"), { target: { value: "Why slow?" } });
  expect(send.disabled).toBe(true);
  expect(screen.getByText(/does not include API access/)).toBeTruthy();
  fireEvent.change(screen.getByLabelText("API key"), { target: { value: "sk-ant-test-key-123" } });
  fireEvent.click(screen.getByRole("button", { name: "Save key" }));
  await waitFor(() => expect(saveKey).toHaveBeenCalledWith("anthropic", "sk-ant-test-key-123"));
  expect(ask).not.toHaveBeenCalled();
});

it("asks about the summary that was shown, with the default model", async () => {
  keys = { anthropic: true, openAi: false };
  show();
  fireEvent.click(screen.getByLabelText(/Your API key/));
  fireEvent.click(screen.getByRole("button", { name: "Prepare summary" }));
  await screen.findByLabelText("Summary");
  await screen.findByText(/An API key is saved/);
  fireEvent.change(screen.getByLabelText("Question"), { target: { value: "Why slow?" } });
  fireEvent.click(screen.getByRole("button", { name: "Send" }));
  await waitFor(() => expect(ask).toHaveBeenCalledWith("anthropic", "claude-opus-5-5", "b1", [], "Why slow?"));
  expect(await screen.findByText("Close some tabs.")).toBeTruthy();
  expect(screen.getByText(/1,200 tokens in, 40 out/)).toBeTruthy();
});
