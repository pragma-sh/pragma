import { getCurrentWindow } from "@tauri-apps/api/window";
import { useSyncExternalStore } from "react";

import { createExternalStore } from "@/lib/external-store";

const focus = createExternalStore<boolean | null>(null);
let started = false;

/** Track OS focus and document visibility independently in each desktop window. */
export function startWindowFocusTracking(): void {
  if (started) return;
  started = true;
  const appWindow = getCurrentWindow();
  let focused: boolean | undefined;
  const sync = () => {
    if (focused !== undefined) focus.set(focused && document.visibilityState === "visible");
  };
  void appWindow.onFocusChanged(({ payload }) => {
    focused = payload;
    sync();
  });
  void appWindow
    .isFocused()
    .catch(() => document.hasFocus())
    .then((initial) => {
      // A newer focus event may already have arrived during the IPC call.
      focused ??= initial;
      sync();
      return undefined;
    });
  document.addEventListener("visibilitychange", sync);
}

/** Follow foreground changes for the lifetime of the window. */
export function onWindowFocusChange(listener: (focused: boolean) => void): void {
  const report = () => {
    const focused = focus.get();
    if (focused !== null) listener(focused);
  };
  focus.subscribe(report);
  report();
}

/** Only foreground tabs can acknowledge a report as seen. */
export function useWindowFocused(): boolean {
  return useSyncExternalStore(focus.subscribe, focus.get) ?? false;
}
