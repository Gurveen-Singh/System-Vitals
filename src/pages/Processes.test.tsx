// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { makeProcess } from "../testData";
import Processes from "./Processes";

vi.mock("../api/client", () => ({
  api: {
    processes: async () => [
      makeProcess({ pid: 10, name: "parent.exe", uptimeSecs: 100 }),
      makeProcess({
        pid: 11,
        parentPid: 10,
        name: "child.exe",
        class: "thirdPartyService",
        classReasons: ["Hosts a Windows service."],
        signature: { status: "trusted", publisher: "Contoso Ltd" },
        services: ["ContosoSvc"],
      }),
    ],
  },
}));

afterEach(cleanup);

const show = () =>
  render(
    <QueryClientProvider client={new QueryClient()}>
      <Processes />
    </QueryClientProvider>,
  );

it("shows details with signature, services and parent", async () => {
  show();
  fireEvent.click(await screen.findByText("child.exe"));
  expect(screen.getByText("Contoso Ltd")).toBeTruthy();
  expect(screen.getByText("ContosoSvc")).toBeTruthy();
  expect(screen.getByText("parent.exe (10)")).toBeTruthy();
  expect(screen.getByText("Hosts a Windows service.")).toBeTruthy();
});

it("collapses a branch and filters by class keeping the parent", async () => {
  show();
  fireEvent.click(await screen.findByLabelText("Collapse parent.exe (10)"));
  expect(screen.queryByText("child.exe")).toBeNull();
  fireEvent.change(screen.getByLabelText("Filter by classification"), { target: { value: "thirdPartyService" } });
  expect(screen.getByText("child.exe")).toBeTruthy();
  expect(screen.getByText("parent.exe")).toBeTruthy();
});
