import { MotionConfig } from "motion/react";
import { useEffect, useLayoutEffect, useRef, useState } from "react";

import { constants, type AgentTrayItem } from "@pragma-sh/constants";

import { AgentTrayList } from "@/components/tray/AgentTrayList";
import {
  agentTraySnapshot,
  hideAgentTray,
  onAgentTraySnapshot,
  openAgentTrayTarget,
  setAgentTrayHeight,
} from "@/lib/tauri";
import { THEME_CHANGED_EVENT } from "@/lib/theme";
import { ThemeScopeProvider } from "@/state/theme-context";

/** The published agents, or null until the first read lands. */
function useAgentTrayItems(): AgentTrayItem[] | null {
  const [items, setItems] = useState<AgentTrayItem[] | null>(null);
  useEffect(() => {
    let cancelled = false;
    const unlisten = onAgentTraySnapshot((snapshot) => setItems(snapshot.items));
    void unlisten
      // Read only once listening, so no change can fall between the two; one
      // that has already arrived is newer than what this returns.
      .then(() => agentTraySnapshot())
      .then((snapshot) => {
        if (!cancelled) setItems((current) => current ?? snapshot.items);
        return undefined;
      })
      .catch((cause: unknown) => {
        console.warn("agent tray: failed to read agents", cause);
        if (!cancelled) setItems((current) => current ?? []);
      });
    return () => {
      cancelled = true;
      void unlisten.then((stop) => stop());
    };
  }, []);
  return items;
}

/**
 * Root of the popover under the menu bar / tray icon (`main.tsx` renders it
 * instead of `App`). It only displays what the main window publishes.
 */
export function TrayApp() {
  const items = useAgentTrayItems();
  const root = useRef<HTMLDivElement | null>(null);
  const reported = useRef<number | null>(null);

  // Measured after every render rather than by a `ResizeObserver`, which does
  // not fire while the window is still hidden waiting for its first height.
  useLayoutEffect(() => {
    if (!items || !root.current) return;
    const height = Math.ceil(root.current.getBoundingClientRect().height);
    if (height === reported.current) return;
    reported.current = height;
    void setAgentTrayHeight(height);
  });

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") void hideAgentTray();
    };
    // The window outlives a theme edit made in Settings, whose change event
    // stays in the main window; re-read the theme each time this one opens.
    const onFocus = () => window.dispatchEvent(new Event(THEME_CHANGED_EVENT));
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("focus", onFocus);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("focus", onFocus);
    };
  }, []);

  return (
    <MotionConfig reducedMotion="user">
      <ThemeScopeProvider projectId={null}>
        <div
          ref={root}
          className="flex flex-col overflow-hidden rounded-lg bg-sidebar text-sidebar-foreground select-none"
          style={{ maxHeight: constants.agentTray.maxHeight }}
        >
          {items ? (
            <AgentTrayList items={items} onOpen={(target) => void openAgentTrayTarget(target)} />
          ) : null}
        </div>
      </ThemeScopeProvider>
    </MotionConfig>
  );
}
