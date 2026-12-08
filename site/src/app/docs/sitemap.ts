import type { MetadataRoute } from "next";
import { DOCS_URL, PAGES } from "@/docs/nav";

export const dynamic = "force-static";

/** docs.nilk.dev/sitemap.xml (built as out/docs/sitemap.xml). */
export default function sitemap(): MetadataRoute.Sitemap {
  return PAGES.map((p) => ({
    url: `${DOCS_URL}/${p.slug}`,
    changeFrequency: "weekly",
    priority: p.slug ? 0.7 : 1,
  }));
}
