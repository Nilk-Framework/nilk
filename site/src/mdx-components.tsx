import type { MDXComponents } from "mdx/types";
import { isValidElement, type ComponentProps, type ReactElement, type ReactNode } from "react";
import { highlight } from "@/components/RustCode";
import { docsHref } from "@/docs/nav";

/** A fenced code block: Rust and rsx! are highlighted at build time; other
 *  languages (toml, sh, kotlin, swift) are shown as they are. */
function Pre({ children }: ComponentProps<"pre">) {
  if (!isValidElement(children)) return <pre>{children}</pre>;
  const code = children as ReactElement<{ className?: string; children?: ReactNode }>;
  const lang = /language-(\w+)/.exec(code.props.className ?? "")?.[1] ?? "";
  const text = typeof code.props.children === "string" ? code.props.children.replace(/\n$/, "") : "";
  const body = lang === "rust" || lang === "rsx" ? highlight(text, lang) : text || code.props.children;
  return (
    <div className="doc-code" data-lang={lang || undefined}>
      <pre>
        <code>{body}</code>
      </pre>
    </div>
  );
}

/** Links to other docs pages are written `/docs/<slug>` in the content. */
function A({ href = "", ...rest }: ComponentProps<"a">) {
  const m = /^\/docs(?:\/([^#?]*))?([#?].*)?$/.exec(href);
  const to = m ? docsHref(m[1]?.replace(/\/$/, "") ?? "") + (m[2] ?? "") : href;
  const external = /^https?:/.test(to);
  return <a href={to} {...(external ? { rel: "noopener" } : {})} {...rest} />;
}

function Table(props: ComponentProps<"table">) {
  return (
    <div className="doc-table">
      <table {...props} />
    </div>
  );
}

const components: MDXComponents = { pre: Pre, a: A, table: Table };

export function useMDXComponents(): MDXComponents {
  return components;
}
