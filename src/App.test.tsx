// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import App from "./App";

// Every backend call stays pending: this test is only about pages being loaded and shown.
vi.mock("./api/client", () => ({
  api: new Proxy({}, { get: () => () => new Promise(() => {}) }),
}));
afterEach(cleanup);

const PAGES: [string, string][] = [
  ["History", "History"],
  ["Diagnostic Center", "Diagnostic Center"],
  ["Assistant", "Assistant"],
  ["Process Explorer", "Process Explorer"],
  ["Startup", "Startup"],
  ["Storage", "Storage"],
  ["Developer", "Developer environment"],
  ["Activity", "Activity"],
  ["Settings", "Settings"],
];

it("loads each page when it is first opened", async () => {
  render(
    <QueryClientProvider client={new QueryClient()}>
      <App />
    </QueryClientProvider>,
  );
  expect(screen.getByRole("heading", { level: 2, name: "Dashboard" })).toBeTruthy();
  for (const [button, heading] of PAGES) {
    fireEvent.click(screen.getByRole("button", { name: button }));
    expect(await screen.findByRole("heading", { level: 2, name: heading }, { timeout: 10_000 })).toBeTruthy();
  }
}, 30_000);
