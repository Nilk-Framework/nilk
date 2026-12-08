import { Mark } from "@/components/Logo";
import { ThemeToggle } from "@/components/ThemeToggle";
import { REPO_URL, docsHref } from "@/docs/nav";

export default function DocsLayout({ children }: { children: React.ReactNode }) {
  const site = process.env.NEXT_PUBLIC_SITE_URL || "/";
  return (
    <>
      <a className="skip" href="#main">Skip to content</a>
      <header className="nav">
        <div className="wrap docs-wrap nav-inner">
          <a className="brand" href={docsHref("")} aria-label="Nilk docs home">
            <Mark className="brand-mark" />
            <span>nilk</span>
            <span className="brand-docs">docs</span>
          </a>
          <nav aria-label="Site">
            <a href={site}>nilk.dev</a>
            <a href={REPO_URL}>GitHub</a>
            <a href="https://crates.io/crates/nilk">crates.io</a>
          </nav>
          <ThemeToggle />
        </div>
      </header>
      {children}
    </>
  );
}
