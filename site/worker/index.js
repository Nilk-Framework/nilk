// One deployment, two hosts: nilk.dev is the site, docs.nilk.dev the docs.
// `next build` writes both to out/; the docs pages are out/docs/**. This
// Worker runs first for every request and picks the files by hostname:
//
//   docs.nilk.dev/x       → out/docs/x (or, failing that, out/x: shared
//                           files such as /_next bundles, fonts and icons)
//   docs.nilk.dev/docs/x  → 301 docs.nilk.dev/x
//   nilk.dev/docs/x       → 301 docs.nilk.dev/x
//   nilk.dev/x            → out/x

const DOCS_HOST = "docs.nilk.dev";

/** `/docs/a/b` → `/a/b`, `/docs` → `/`; null for other paths. */
function stripDocs(path) {
  if (path === "/docs" || path === "/docs/") return "/";
  return path.startsWith("/docs/") ? path.slice("/docs".length) : null;
}

function redirect(url, host, path) {
  const to = new URL(url);
  to.hostname = host;
  to.protocol = "https:";
  to.port = "";
  to.pathname = path;
  return Response.redirect(to.toString(), 301);
}

async function docs(request, url, env) {
  const stripped = stripDocs(url.pathname);
  if (stripped !== null) return redirect(url, DOCS_HOST, stripped);
  // Shared build output: no need to look under /docs first.
  if (url.pathname.startsWith("/_next/")) return env.ASSETS.fetch(request);
  const inner = new URL(url);
  inner.pathname = url.pathname === "/" ? "/docs" : `/docs${url.pathname}`;
  const page = await env.ASSETS.fetch(new Request(inner, request));
  if (page.status !== 404) return page;
  return env.ASSETS.fetch(request);
}

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    if (url.hostname === DOCS_HOST) return docs(request, url, env);
    const stripped = stripDocs(url.pathname);
    if (stripped !== null) return redirect(url, DOCS_HOST, stripped);
    return env.ASSETS.fetch(request);
  },
};
