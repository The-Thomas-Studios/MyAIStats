import { create } from "zustand";
import type { Progress } from "@/bindings/Progress";

interface UiState {
  scan: Progress | null;
  scanning: boolean;
  setScan: (p: Progress | null, scanning: boolean) => void;
}

export const useUiStore = create<UiState>()((set) => ({
  scan: null,
  scanning: false,
  setScan: (scan, scanning) => set({ scan, scanning }),
}));
