import type { Metadata, Viewport } from "next";
import { DEFAULT_STYLE, STYLES, STYLE_KEY } from "@/components/samples";
import { bodyFont, headingFont } from "./fonts";
import "./globals.css";

const title = "Nilk: native mobile apps in Rust";
const description =
  "Nilk is a mobile UI framework written in Rust. Write your app once with a Flutter-style widget API; it renders real native views on Android and iOS.";

export const metadata: Metadata = {
  metadataBase: new URL("https://nilk.dev"),
  title,
  description,
  alternates: { canonical: "/" },
  icons: { icon: "/favicon.svg", apple: "/apple-touch-icon.png" },
  openGraph: {
    type: "website",
    url: "/",
    title,
    description: "A Flutter-style widget API in Rust that renders real native views on Android and iOS.",
    images: [{ url: "/og.png", width: 1200, height: 630, alt: "Nilk: native mobile apps in Rust" }],
  },
  twitter: { card: "summary_large_image" },
};

export const viewport: Viewport = {
  themeColor: [
    { media: "(prefers-color-scheme: light)", color: "#f4f4f4" },
    { media: "(prefers-color-scheme: dark)", color: "#0a0a0a" },
  ],
};

// Runs before first paint, so a saved choice never flashes the default:
// the theme (else the system setting) and the code style (else Flutter).
const prePaint = `(function(){var d=document.documentElement;try{var t=localStorage.getItem("theme");if(t!=="light"&&t!=="dark")t=matchMedia("(prefers-color-scheme: dark)").matches?"dark":"light";d.dataset.theme=t}catch(e){}var c=${JSON.stringify(DEFAULT_STYLE)};try{var s=localStorage.getItem(${JSON.stringify(STYLE_KEY)});if(${JSON.stringify(STYLES.map((x) => x.id))}.indexOf(s)>=0)c=s}catch(e){}d.dataset.code=c})()`;

export default function RootLayout({ children }: { children: React.ReactNode }) {
  return (
    <html lang="en" className={`${headingFont.variable} ${bodyFont.variable}`} suppressHydrationWarning>
      <head>
        <script dangerouslySetInnerHTML={{ __html: prePaint }} />
      </head>
      <body>{children}</body>
    </html>
  );
}
