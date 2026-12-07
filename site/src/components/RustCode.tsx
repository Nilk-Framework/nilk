import type { ReactNode } from "react";
import type { Lang } from "./samples";

// A small build-time highlighter, enough for the snippets on this page.
// Runs on the server, so no highlighting library ships to the browser.
// `rsx` adds JSX-like tags and attribute names on top of the Rust rules.

type Rule = [className: string, pattern: string];

const RUST: Rule[] = [
  ["c", String.raw`\/\/[^\n]*`],
  ["s", String.raw`"(?:[^"\\]|\\.)*"`],
  ["a", String.raw`#\[[^\]]*\]`],
  ["m", String.raw`\b[A-Za-z_][A-Za-z0-9_]*!`],
  ["k", String.raw`\b(?:use|fn|let|mut|move|if|else|for|in|return|pub|struct|impl|match)\b`],
  ["n", String.raw`\b\d+(?:\.\d+)?\b`],
  ["t", String.raw`\b[A-Z][A-Za-z0-9_]*\b`],
  ["f", String.raw`\b[a-z_][a-z0-9_]*(?=\()`],
];

const RSX: Rule[] = [
  // Tags first, so `<View` and `</Text>` aren't read as plain types.
  // (`(?<!-)` keeps the `>` of a Rust `->` out.)
  ["tg", String.raw`<\/?[A-Z][A-Za-z0-9]*|\/?(?<!-)>`],
  // An attribute is a name directly followed by `=` (Rust has spaces around `=`).
  ["at", String.raw`\b[a-z_][a-z0-9_]*(?==)`],
  ...RUST,
];

function compile(rules: Rule[]) {
  return { re: new RegExp(rules.map(([, p]) => `(${p})`).join("|"), "g"), classes: rules.map(([c]) => c) };
}

const GRAMMARS = { rust: compile(RUST), rsx: compile(RSX) };

export function highlight(code: string, lang: Lang = "rust"): ReactNode[] {
  const { re, classes } = GRAMMARS[lang];
  const out: ReactNode[] = [];
  let last = 0;
  for (const m of code.matchAll(re)) {
    const i = m.index ?? 0;
    if (i > last) out.push(code.slice(last, i));
    const group = m.slice(1).findIndex((g) => g !== undefined);
    out.push(
      <span key={i} className={classes[group]}>
        {m[0]}
      </span>,
    );
    last = i + m[0].length;
  }
  if (last < code.length) out.push(code.slice(last));
  return out;
}

export function RustCode({ code, lang = "rust" }: { code: string; lang?: Lang }) {
  return (
    <pre>
      <code>{highlight(code.trim(), lang)}</code>
    </pre>
  );
}
