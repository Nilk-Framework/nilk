import createMDX from "@next/mdx";
import type { NextConfig } from "next";

// A fully static site: `next build` writes plain files to `out/`, which a
// Cloudflare Worker serves at nilk.dev, and the /docs pages at
// docs.nilk.dev (see worker/index.js).
const config: NextConfig = {
  output: "export",
  images: { unoptimized: true },
  pageExtensions: ["ts", "tsx", "mdx"],
  env: {
    // Where the docs pages are, as links see them: under /docs while
    // developing, at the root of docs.nilk.dev once built.
    NEXT_PUBLIC_DOCS_BASE: process.env.NODE_ENV === "development" ? "/docs" : "",
    NEXT_PUBLIC_SITE_URL: process.env.NODE_ENV === "development" ? "" : "https://nilk.dev",
  },
};

const withMDX = createMDX({
  options: {
    // Tables, and ids on headings (to link to a section).
    remarkPlugins: ["remark-gfm"],
    rehypePlugins: ["rehype-slug"],
  },
});

export default withMDX(config);
