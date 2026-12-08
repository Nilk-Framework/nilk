import type { Metadata } from "next";
import { notFound } from "next/navigation";
import { DOCS_URL, PAGES, SECTIONS, docsHref, findPage } from "@/docs/nav";

type Props = { params: Promise<{ slug?: string[] }> };

export const dynamicParams = false;

export function generateStaticParams() {
  return PAGES.map((p) => ({ slug: p.slug ? p.slug.split("/") : [] }));
}

async function pageFor(params: Props["params"]) {
  const slug = ((await params).slug ?? []).join("/");
  const page = findPage(slug);
  if (!page) notFound();
  return page;
}

export async function generateMetadata({ params }: Props): Promise<Metadata> {
  const page = await pageFor(params);
  const title = page.slug ? `${page.title} · Nilk docs` : "Nilk docs";
  const url = `${DOCS_URL}/${page.slug}`;
  return {
    title,
    description: page.description,
    alternates: { canonical: url },
    openGraph: { type: "article", url, title, description: page.description },
  };
}

export default async function DocPage({ params }: Props) {
  const page = await pageFor(params);
  const { default: Content } = await import(`@/docs/${page.slug || "index"}.mdx`);
  const i = PAGES.indexOf(page);
  const prev = PAGES[i - 1];
  const next = PAGES[i + 1];
  const toc = SECTIONS.map((s) => (
    <div key={s.title} className="docs-side-section">
      <p>{s.title}</p>
      <ul>
        {s.pages.map((p) => (
          <li key={p.slug}>
            <a href={docsHref(p.slug)} aria-current={p === page ? "page" : undefined}>
              {p.title}
            </a>
          </li>
        ))}
      </ul>
    </div>
  ));
  return (
    <div className="docs wrap docs-wrap">
      <nav className="docs-side" aria-label="Docs">
        {toc}
      </nav>
      <main id="main" className="docs-main">
        {/* Small screens: the page list folds away above the page. */}
        <details className="docs-menu">
          <summary>Pages · {page.title}</summary>
          <nav aria-label="Docs pages">{toc}</nav>
        </details>
        <article className="prose">
          <Content />
        </article>
        <nav className="docs-pager" aria-label="Previous and next page">
          {prev ? (
            <a href={docsHref(prev.slug)} rel="prev">
              <span>Previous</span>
              {prev.title}
            </a>
          ) : (
            <span />
          )}
          {next && (
            <a href={docsHref(next.slug)} rel="next" className="next">
              <span>Next</span>
              {next.title}
            </a>
          )}
        </nav>
      </main>
    </div>
  );
}
