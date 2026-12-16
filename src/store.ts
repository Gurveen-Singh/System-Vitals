import { create } from "zustand";

export type Page = "dashboard" | "diagnostics" | "processes" | "startup" | "storage" | "developer" | "activity" | "settings";

interface UiState {
  page: Page;
  setPage: (p: Page) => void;
}

export const useUi = create<UiState>((set) => ({
  page: "dashboard",
  setPage: (page) => set({ page }),
}));
