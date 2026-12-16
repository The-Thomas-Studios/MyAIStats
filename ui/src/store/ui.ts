import { create } from "zustand";
import type { Progress } from "@/bindings/Progress";
import type { SessionRow } from "@/bindings/SessionRow";

interface UiState {
  scan: Progress | null;
  scanning: boolean;
  setScan: (p: Progress | null, scanning: boolean) => void;
  /** Command palette open. */
  palette: boolean;
  setPalette: (open: boolean) => void;
  /** A session the Sessions screen should open (set by the palette). */
  openSession: SessionRow | null;
  setOpenSession: (s: SessionRow | null) => void;
  /** The guided tour of the interface is running. */
  tour: boolean;
  setTour: (on: boolean) => void;
}

export const useUiStore = create<UiState>()((set) => ({
  scan: null,
  scanning: false,
  setScan: (scan, scanning) => set({ scan, scanning }),
  palette: false,
  setPalette: (palette) => set({ palette }),
  openSession: null,
  setOpenSession: (openSession) => set({ openSession }),
  tour: false,
  setTour: (tour) => set({ tour }),
}));
