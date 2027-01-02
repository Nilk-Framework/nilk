// The docs pages, in reading order: the sidebar, the previous/next links,
// the static routes and the sitemap all come from this list. A page's slug
// is its file in src/docs ("" is index.mdx; "plugins/http" is
// plugins/http.mdx) and its path on docs.nilk.dev.

export type DocPage = { slug: string; title: string; description: string };
export type DocSection = { title: string; pages: DocPage[] };

export const SECTIONS: DocSection[] = [
  {
    title: "Getting started",
    pages: [
      { slug: "", title: "Introduction", description: "What Nilk is, what it can do today, and where to start." },
      { slug: "install", title: "Installation", description: "The Rust toolchain, the Android SDK and NDK, Xcode, and cargo nilk doctor." },
      { slug: "first-app", title: "Your first app", description: "Create an app with cargo nilk new, run it on a phone, and test it on your computer." },
      { slug: "cli", title: "CLI and Nilk.toml", description: "Every cargo nilk command, and every Nilk.toml setting." },
      { slug: "mcp-server", title: "MCP server", description: "cargo nilk mcp: let AI coding assistants (Claude Code, Cursor, VS Code) build, run and inspect your app." },
    ],
  },
  {
    title: "Building UI",
    pages: [
      { slug: "syntaxes", title: "Three ways to write UI", description: "Builders, Flutter-style ui! and React Native-style rsx!: one widget API, three syntaxes." },
      { slug: "components", title: "Components", description: "#[component] functions, props, defaults, children and event handlers." },
      { slug: "state", title: "State and hooks", description: "Signals, memos, effects, context and the rules of hooks." },
      { slug: "layout", title: "Layout", description: "Rows, columns, stacks, padding, alignment and how Nilk lays out with Taffy." },
      { slug: "widgets", title: "Widgets", description: "Text, buttons, gestures, text fields, images, scroll views and lists." },
      { slug: "styling", title: "Styling", description: "Colors, text styles, decorations, and StyleSheet! for rsx!." },
    ],
  },
  {
    title: "Apps",
    pages: [
      { slug: "navigation", title: "Navigation", description: "Native screens: stacks, results, modals, headers, back, tabs, deep links and saved stacks." },
      { slug: "async", title: "Async", description: "Background tasks, use_resource and use_future, with results applied on the UI thread." },
      { slug: "lifecycle", title: "Lifecycle", description: "App state, memory warnings, and state that survives Android recreating the app." },
      { slug: "hot-reload", title: "Hot reload", description: "Edit ui!, rsx! and StyleSheet! blocks and see the change in the running app, with state kept." },
      { slug: "testing", title: "Testing", description: "Run apps on a mock backend on your computer, and mock the native side of plugins." },
    ],
  },
  {
    title: "Plugins",
    pages: [
      { slug: "plugins", title: "Using plugins", description: "Add a plugin crate to an app: what cargo nilk wires in, and what the app declares." },
      { slug: "plugins/writing", title: "Writing a plugin", description: "Channels, Kotlin and Swift code, events, the manifest and tests." },
      { slug: "plugins/storage", title: "Storage", description: "nilk-storage: key-value storage of any serde value." },
      { slug: "plugins/secure-storage", title: "Secure storage", description: "nilk-secure-storage: secrets in the Android Keystore and the iOS Keychain." },
      { slug: "plugins/local-auth", title: "Local auth", description: "nilk-local-auth: fingerprint, Face ID and the device PIN or passcode." },
      { slug: "plugins/date-picker", title: "Date picker", description: "nilk-date-picker: the native date and time pickers, and the Date and Time types." },
      { slug: "plugins/calendar", title: "Calendar", description: "nilk-calendar: add events to the user's calendar, in the system's own editor." },
      { slug: "plugins/http", title: "HTTP", description: "nilk-http: HTTP requests with JSON, in pure Rust." },
      { slug: "plugins/query", title: "Queries", description: "nilk-query: cached, shared and retried data fetching, like TanStack Query." },
      { slug: "plugins/network", title: "Network", description: "nilk-network: whether the device is online, and on Wi-Fi or a metered connection." },
      { slug: "plugins/crypto", title: "Crypto", description: "nilk-crypto: random bytes, UUIDs, SHA-2, HMAC, PBKDF2 and AES-256-GCM, in pure Rust." },
      { slug: "nilk-mcp", title: "MCP client", description: "nilk-mcp: connect to any MCP server, list and call tools, read resources and prompts." },
      { slug: "plugins/permissions", title: "Permissions", description: "nilk-permissions: check and request runtime permissions." },
      { slug: "plugins/image-picker", title: "Image picker", description: "nilk-image-picker: pick photos or take one with the camera." },
      { slug: "plugins/notifications", title: "Notifications", description: "nilk-notifications: local notifications, now or scheduled, and their taps." },
      { slug: "plugins/device-info", title: "Device info", description: "nilk-device-info: the model, maker and OS version." },
      { slug: "plugins/clipboard", title: "Clipboard", description: "nilk-clipboard: copy and paste text." },
      { slug: "plugins/haptics", title: "Haptics", description: "nilk-haptics: impacts, selection ticks and notification feedback." },
      { slug: "plugins/url-launcher", title: "URL launcher", description: "nilk-url-launcher: open links in the browser or another app." },
      { slug: "plugins/share", title: "Share", description: "nilk-share: the system share sheet." },
      { slug: "web3", title: "Web3", description: "Connect wallets, read balances, decode, check and sign transactions on EVM, Solana and Stellar." },
      { slug: "plugins/web3-widgets", title: "Web3 widgets", description: "nilk-web3: ConnectButton, AccountChip and NetworkSwitcher, their variants and themes." },
    ],
  },
  {
    title: "Guides",
    pages: [
      { slug: "from-flutter", title: "Coming from Flutter", description: "Flutter's widgets, state and idioms, and their Nilk equivalents." },
      { slug: "from-react-native", title: "Coming from React Native", description: "React Native's components, styles and hooks, and their Nilk equivalents." },
      { slug: "platforms", title: "Platforms and devices", description: "Android and iOS specifics, physical devices, and known limitations." },
      { slug: "architecture", title: "How Nilk works", description: "The reactive runtime, the virtual tree, layout and the native backends." },
    ],
  },
];

export const PAGES: DocPage[] = SECTIONS.flatMap((s) => s.pages);

export function findPage(slug: string): DocPage | undefined {
  return PAGES.find((p) => p.slug === slug);
}

/** A docs page's link: under /docs in development, else at the root of docs.nilk.dev. */
export function docsHref(slug: string): string {
  const base = process.env.NEXT_PUBLIC_DOCS_BASE ?? "";
  return slug ? `${base}/${slug}` : base || "/";
}

export const DOCS_URL = "https://docs.nilk.dev";

/** A docs page's link from the main site: docs.nilk.dev, or /docs while developing. */
export function docsUrl(slug: string): string {
  return process.env.NEXT_PUBLIC_SITE_URL ? `${DOCS_URL}/${slug}` : `/docs/${slug}`;
}
export const REPO_URL = "https://github.com/Nilk-Framework/nilk";
