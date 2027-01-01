import { useSyncExternalStore } from "react";

/** The button that opens Ask Grace, where the keyboard goes back to. */
export const ASK_BUTTON = "ask-grace";

// Each screen brings its own frame, so the drawer's state lives outside them:
// it stays open, with what was typed, while the person looks at a source.
let state = { open: false, draft: "" };
const listeners = new Set<() => void>();

function set(next: Partial<typeof state>) {
  state = { ...state, ...next };
  for (const listener of listeners) listener();
}

// The question field takes the keyboard when the drawer opens, and not again
// on each page the person goes to while it stays open.
let opening = false;
export function justOpened(): boolean {
  const was = opening;
  opening = false;
  return was;
}

const setOpen = (open: boolean) => {
  opening = open;
  set({ open });
};
const setDraft = (draft: string) => set({ draft });

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function useAskDrawer() {
  return { ...useSyncExternalStore(subscribe, () => state), setOpen, setDraft };
}
