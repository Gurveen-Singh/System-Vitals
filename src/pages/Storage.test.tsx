// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { StorageCategory, StorageStatus } from "../api/types";
import Storage from "./Storage";

const GB = 1024 ** 3;
const cat = (over: Partial<StorageCategory> & Pick<StorageCategory, "kind" | "safety">): StorageCategory => ({
  bytes: 0, reclaimableBytes: 0, reclaimableFiles: 0, locations: [], preview: [], advice: "advice", ...over,
});

let status: StorageStatus;
const start = vi.fn(async () => {});
vi.mock("../api/client", () => ({
  api: { settings: async () => ({ settings: { mode: "analyzeOnly" } }), storageStatus: async () => status, startStorageScan: () => start(), cancelStorageScan: async () => {} },
}));
afterEach(cleanup);

const drive = { mount: "C:\\", fileSystem: "NTFS", totalBytes: 100 * GB, freeBytes: 40 * GB, removable: false, system: true, media: "ssd" as const, bus: "NVMe", model: "Example SSD" };

const show = () =>
  render(
    <QueryClientProvider client={new QueryClient()}>
      <Storage />
    </QueryClientProvider>,
  );

it("offers a scan and shows drives before the first scan", async () => {
  status = { running: false, files: 0, bytes: 0, elapsedMs: 0, drives: [drive], last: null };
  show();
  expect(await screen.findByText("NVMe SSD")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Scan storage" }));
  await waitFor(() => expect(start).toHaveBeenCalled());
});

it("totals only safe and your-decision space, and previews what would be removed", async () => {
  status = {
    running: false, files: 0, bytes: 0, elapsedMs: 0, drives: [drive],
    last: {
      startedMs: 0, finishedMs: 30_000, profilePath: "C:\\Users\\a", profileBytes: 10 * GB, filesScanned: 1000,
      complete: true, unreadableFolders: 0,
      categories: [
        cat({ kind: "tempFiles", safety: "safe", bytes: 2 * GB, reclaimableBytes: GB, reclaimableFiles: 3,
          preview: [{ path: "C:\\Users\\a\\AppData\\Local\\Temp\\old.tmp", bytes: GB, modifiedMs: null }] }),
        cat({ kind: "virtualDisks", safety: "never", bytes: 50 * GB }),
        cat({ kind: "windowsUpdateCache", safety: "advanced", bytes: 3 * GB, reclaimableBytes: 3 * GB }),
      ],
      folders: [{ path: "C:\\Users\\a\\AppData", bytes: 8 * GB, depth: 1 }, { path: "C:\\Users\\a\\AppData\\Local", bytes: 7 * GB, depth: 2 }],
      largestFiles: [],
    },
  };
  show();
  expect(await screen.findByText("1.0 GB")).toBeTruthy(); // reclaimable total: temp only
  fireEvent.click(screen.getByRole("button", { name: /Temporary files/ }));
  expect(screen.getByText("Would be removed: 3 files; largest shown")).toBeTruthy();
  expect(screen.getByText("C:\\Users\\a\\AppData\\Local\\Temp\\old.tmp")).toBeTruthy();
  expect(screen.queryByText("Local")).toBeNull();
  fireEvent.click(screen.getByLabelText("Expand AppData"));
  expect(screen.getByText("Local")).toBeTruthy();
});
