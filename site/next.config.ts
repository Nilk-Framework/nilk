import type { NextConfig } from "next";

// A fully static site: `next build` writes plain files to `out/`,
// which Cloudflare Pages serves as is.
const config: NextConfig = {
  output: "export",
  images: { unoptimized: true },
};

export default config;
