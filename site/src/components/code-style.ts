"use client";

import { DEFAULT_STYLE, STYLES, STYLE_KEY, type StyleId } from "./samples";

// The selected code style, shared by every switcher on the page and
// remembered across visits. The pre-paint script in layout.tsx has already
// put the saved choice on <html data-code>, which the CSS uses to show the
// right panel before React loads.

const listeners = new Set<() => void>();
let current: StyleId | null = null;

function isStyle(v: unknown): v is StyleId {
  return STYLES.some((s) => s.id === v);
}

function read(): StyleId {
  try {
    const saved = localStorage.getItem(STYLE_KEY);
    if (isStyle(saved)) return saved;
  } catch {}
  return DEFAULT_STYLE;
}

export function subscribe(listener: () => void) {
  listeners.add(listener);
  // Another tab changed it.
  const onStorage = (e: StorageEvent) => {
    if (e.key === STYLE_KEY && isStyle(e.newValue)) setStyle(e.newValue, false);
  };
  window.addEventListener("storage", onStorage);
  return () => {
    listeners.delete(listener);
    window.removeEventListener("storage", onStorage);
  };
}

export function getSnapshot(): StyleId {
  return (current ??= read());
}

export function getServerSnapshot(): StyleId {
  return DEFAULT_STYLE;
}

export function setStyle(style: StyleId, save = true) {
  current = style;
  document.documentElement.dataset.code = style;
  if (save) {
    try {
      localStorage.setItem(STYLE_KEY, style);
    } catch {}
  }
  listeners.forEach((l) => l());
}
