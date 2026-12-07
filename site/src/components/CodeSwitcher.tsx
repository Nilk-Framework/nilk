"use client";

import { useId, useRef, useSyncExternalStore, type KeyboardEvent, type ReactNode } from "react";
import { getServerSnapshot, getSnapshot, setStyle, subscribe } from "./code-style";
import { STYLES, type StyleId } from "./samples";

/**
 * Tabs for one code sample in each style (WAI-ARIA tabs pattern, automatic
 * activation). The selection is shared page-wide and saved.
 *
 * Which panel shows is decided by CSS from <html data-code>, so the saved
 * choice is right on first paint, before hydration. All panels share one
 * grid cell, so the box is as tall as the tallest and switching never
 * moves the page.
 */
export function CodeSwitcher({ panes, label }: { panes: Record<StyleId, ReactNode>; label: string }) {
  const selected = useSyncExternalStore(subscribe, getSnapshot, getServerSnapshot);
  const tabs = useRef<(HTMLButtonElement | null)[]>([]);
  const id = useId();

  function onKeyDown(e: KeyboardEvent) {
    const i = STYLES.findIndex((s) => s.id === selected);
    const last = STYLES.length - 1;
    const next =
      e.key === "ArrowRight" ? (i === last ? 0 : i + 1)
      : e.key === "ArrowLeft" ? (i === 0 ? last : i - 1)
      : e.key === "Home" ? 0
      : e.key === "End" ? last
      : -1;
    if (next < 0) return;
    e.preventDefault();
    setStyle(STYLES[next].id);
    tabs.current[next]?.focus();
  }

  return (
    <div className="switcher">
      <div className="tablist" role="tablist" aria-label={label} onKeyDown={onKeyDown}>
        {STYLES.map((s, i) => (
          <button
            key={s.id}
            ref={(el) => {
              tabs.current[i] = el;
            }}
            type="button"
            role="tab"
            className={`tab tab-${s.id}`}
            id={`${id}-tab-${s.id}`}
            aria-controls={`${id}-panel-${s.id}`}
            aria-selected={s.id === selected}
            tabIndex={s.id === selected ? 0 : -1}
            onClick={() => setStyle(s.id)}
          >
            {s.label}
            {s.preview && (
              <>
                <span className="preview-chip" aria-hidden="true">Preview</span>
                <span className="sr-only"> (preview)</span>
              </>
            )}
          </button>
        ))}
      </div>
      <div className="panes">
        {STYLES.map((s) => (
          <div
            key={s.id}
            className={`pane pane-${s.id}`}
            role="tabpanel"
            id={`${id}-panel-${s.id}`}
            aria-labelledby={`${id}-tab-${s.id}`}
            tabIndex={0}
          >
            {s.preview && <p className="pane-note">Preview: not in the current build yet.</p>}
            {panes[s.id]}
          </div>
        ))}
      </div>
    </div>
  );
}
