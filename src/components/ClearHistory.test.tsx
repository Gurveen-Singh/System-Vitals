// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import ClearHistory from "./ClearHistory";

const clear = vi.fn(async (n: number) => n);
vi.mock("../api/client", () => ({
  api: { savedSampleCount: async () => 1234, clearHistory: (n: number) => clear(n) },
}));
afterEach(cleanup);

it("deletes nothing until the named number of samples is confirmed", async () => {
  render(<QueryClientProvider client={new QueryClient()}><ClearHistory /></QueryClientProvider>);
  expect(await screen.findByText(/1,234 samples saved/)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Clear saved history…" }));
  expect(clear).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "Keep them" }));
  expect(clear).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "Clear saved history…" }));
  fireEvent.click(screen.getByRole("button", { name: "Yes, delete 1,234 samples" }));
  await waitFor(() => expect(clear).toHaveBeenCalledWith(1234));
});
