import { Brand } from "@/components/Logo";
import { Phone } from "@/components/Phone";
import { CodeSwitcher } from "@/components/CodeSwitcher";
import { RustCode } from "@/components/RustCode";
import { COUNTER, STYLES, type StyleId } from "@/components/samples";
import { docsUrl } from "@/docs/nav";
import { ThemeToggle } from "@/components/ThemeToggle";

// The counter in each style, highlighted once at build time.
const COUNTER_PANES = Object.fromEntries(
  STYLES.map((s) => [s.id, <RustCode key={s.id} code={COUNTER[s.id]} lang={s.lang} />]),
) as Record<StyleId, React.ReactNode>;

const FEATURES = [
  {
    title: "Real native views",
    icon: <><rect x="6" y="2" width="12" height="20" rx="3" /><path d="M10 18h4" /></>,
    body: <>Text, buttons, text fields, images and scroll views are the platform’s own widgets. You get the platform’s own text rendering, keyboard and scroll physics.</>,
  },
  {
    title: "Flutter’s layout rules",
    icon: <><rect x="3" y="3" width="18" height="18" rx="2" /><path d="M3 9h18M9 9v12" /></>,
    body: <>Layout runs in Rust on <a href="https://github.com/DioxusLabs/taffy">Taffy</a>: constraints go down, sizes go up, parents place children. Widgets like <code>Padding</code>, <code>Row</code> and <code>Center</code> don’t create native views at all.</>,
  },
  {
    title: "Fine-grained signals",
    icon: <path d="M13 2 4 14h7l-1 8 9-12h-7z" />,
    body: <><code>count += 1</code> on a signal replaces <code>setState</code>. Only the components that read a signal re-render, and the diff touches only what changed.</>,
  },
  {
    title: "Lists that stay flat",
    icon: <path d="M4 6h16M4 12h16M4 18h10" />,
    body: <><code>ListView</code> builds only the rows near the screen and reuses their native views as you scroll. In the 1,000-post feed, the live view count stays between 73 and 84.</>,
  },
  {
    title: "Three styles, one engine",
    icon: <path d="M8 6 2 12l6 6M16 6l6 6-6 6" />,
    body: <>Write plain Rust builders, Flutter-style <code>ui!</code>, or React Native-style <code>rsx!</code>. You can mix them in one app, and they all build the same widgets.</>,
  },
  {
    title: "Test without a phone",
    icon: <><path d="M9 11l3 3 8-8" /><path d="M20 12v7a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h11" /></>,
    body: <>A mock backend records every native operation. Tests tap, type and scroll with <code>cargo test</code>. No emulator needed.</>,
  },
];

// Shown full width under the grid: a preview.
const WEB3 = {
  title: "Wallets in a hook. Nothing signs without a tap.",
  icon: <><rect x="3" y="6" width="18" height="14" rx="2" /><path d="M3 10h18M16 15h2" /><path d="M6 6V5a2 2 0 0 1 2-2h10" /></>,
  body: <><code>use_wallet</code> connects a wallet, and <code>use_balance</code> and <code>use_send_transaction</code> work the same on EVM, Solana and Stellar. <code>ConnectButton</code>, <code>AccountChip</code> and <code>NetworkSwitcher</code> come ready to drop in. Every signature needs a real tap or key press, and keys and session secrets use a type that can’t be printed or serialized.</>,
  note: <>In 0.0.12 on crates.io as <code>nilk-web3</code>, <code>nilk-evm</code>, <code>nilk-solana</code> and <code>nilk-stellar</code>. Connecting from a phone arrives with WalletConnect for Android and iOS.</>,
};

type Mapping = { from: string; to: string; anchor: string };

const COMING_FROM: { id: string; title: string; guide: string; preview?: boolean; rows: Mapping[] }[] = [
  {
    id: "react-native",
    title: "Coming from React Native?",
    guide: docsUrl("from-react-native"),
    rows: [
      { from: "<View>", to: "<View>", anchor: "view" },
      { from: "<Text>", to: "<Text>", anchor: "text" },
      { from: "<FlatList>", to: "<FlatList>", anchor: "flatlist" },
      { from: "<TextInput>", to: "<TextInput>", anchor: "textinput" },
      { from: "StyleSheet.create", to: "StyleSheet!", anchor: "stylesheet" },
    ],
  },
  {
    id: "flutter",
    title: "Coming from Flutter?",
    guide: docsUrl("from-flutter"),
    rows: [
      { from: "Container", to: "Container", anchor: "container" },
      { from: "ListView.builder", to: "ListView::builder", anchor: "listviewbuilder" },
      { from: "GestureDetector", to: "GestureDetector", anchor: "gesturedetector" },
      { from: "TextField", to: "TextField", anchor: "textfield" },
      { from: "setState(() => n++)", to: "n += 1", anchor: "setstate" },
    ],
  },
];

const ROADMAP = [
  { done: true, title: "Phase 1: Bootstrap", body: <>Rust drives native views on Android over JNI and on iOS through UIKit.</> },
  { done: true, title: "Phase 2: Core runtime", body: <>Signals, components and hooks, a virtual tree and diff, the <code>ui!</code> macro, and the builder API.</> },
  { done: true, title: "Phase 3: Layout and widgets", body: <>Flutter-style layout, text and decoration, gestures, text fields, images, scroll views and virtualized lists.</> },
  { done: true, title: "React Native style", body: <>The <code>rsx!</code> macro, with <code>View</code>, <code>TextInput</code>, <code>FlatList</code> and <code>StyleSheet!</code>, mapped onto the same widgets.</> },
  { done: true, title: "The cargo nilk CLI", body: <>Create, build and run apps: <code>cargo nilk new</code>, <code>run android</code>, <code>build ios</code> and <code>doctor</code>. The Gradle and Xcode projects are generated for you.</> },
  { done: true, title: "Phase 4: Hot reload", body: <>Save a <code>ui!</code> or <code>rsx!</code> edit and the running app updates in place, keeping its state. Values and style sheets too: colors, enums, text styles, <code>StyleSheet!</code>. Android first; the iOS simulator next.</> },
  { done: true, title: "Navigation", body: <>A stack <code>Navigator</code> with typed routes; screens below keep their state. Android's back button pops, and screens can handle back themselves. Context for sharing state.</> },
  { done: true, title: "Async", body: <>Tasks on a background pool with results applied on the UI thread: <code>use_resource</code>, <code>use_future</code> and <code>spawn</code>, cancelled when their component unmounts.</> },
  { done: true, title: "Lifecycle", body: <>Foreground and background, memory warnings, and state that survives Android recreating the app: <code>use_app_state</code>, <code>use_memory_warning</code>, <code>use_saved_signal</code>.</> },
  { done: true, title: "Plugins", body: <>Typed calls and events between Rust and Kotlin or Swift. <code>cargo nilk plugin new</code> makes one; apps that depend on it get its native code built in, with nothing to set up.</> },
  { done: true, title: "First plugins", body: <>Storage, HTTP, device info, clipboard, haptics, opening links and sharing, as <code>nilk-*</code> crates.</> },
  { done: true, title: "More plugins", body: <>Permissions, secure storage (Keystore and Keychain), the photo picker and camera, and local notifications with their taps.</> },
  { done: false, title: "Web3", body: <>Wallet hooks, EVM, Solana and Stellar crates, and wallet widgets shipped in 0.0.12. Next: WalletConnect on Android and iOS.</> },
];

export default function Home() {
  return (
    <>
      <a className="skip" href="#main">Skip to content</a>

      <header className="nav">
        <div className="wrap nav-inner">
          <Brand />
          <nav aria-label="Sections">
            <a href="#code">Your way</a>
            <a href="#features">Features</a>
            <a href="#coming-from">Coming from</a>
            <a href="#status">Status</a>
            <a href={docsUrl("")}>Docs</a>
          </nav>
          <ThemeToggle />
        </div>
      </header>

      <main id="main">
        <section className="hero">
          <div className="wrap hero-inner">
            <div className="hero-copy">
              <p className="eyebrow">
                <span className="dot" aria-hidden="true" /> Early preview · 0.0.12 on crates.io
              </p>
              <h1>
                Native mobile apps,
                <br />
                <span className="accent">written in Rust.</span>
              </h1>
              <p className="lede">
                Write them the Flutter way, the React Native way, or plain Rust. Every style renders the platform’s own
                views: Android Views on Android, UIKit on iOS. There’s no web view and no custom canvas.
              </p>
              <div className="cta">
                <a className="btn btn-primary" href="#code">See the code</a>
                <a className="btn btn-ghost" href="#status">Where it’s at</a>
              </div>
              <ul className="facts" aria-label="At a glance">
                <li><strong>100+</strong> host tests</li>
                <li><strong>73–84</strong> live views across 1,000 posts</li>
                <li><strong>0.95%</strong> janky frames</li>
              </ul>
            </div>
            <Phone />
          </div>
        </section>

        <section id="code" className="section">
          <div className="wrap wrap-wide">
            <h2>Write it your way</h2>
            <p className="sub">The same counter, written three ways.</p>

            {/* Side by side on wide screens… */}
            <div className="ways">
              {STYLES.map((s) => (
                <figure className="way" key={s.id}>
                  <figcaption>
                    {s.label}
                    {s.preview && <span className="preview-chip">Preview</span>}
                  </figcaption>
                  {COUNTER_PANES[s.id]}
                </figure>
              ))}
            </div>
            {/* …and one at a time, with tabs, on narrower ones. */}
            <div className="ways-tabs">
              <CodeSwitcher label="Code style" panes={COUNTER_PANES} />
            </div>

            <p className="ways-line">Same engine. Same native output. Mix styles in one app.</p>
            <p className="note">
              All three are tested to produce identical native operations.
            </p>
          </div>
        </section>

        <section id="features" className="section alt">
          <div className="wrap">
            <h2>What you get</h2>
            <div className="grid">
              {FEATURES.map((f) => (
                <article className="feature" key={f.title}>
                  <div className="ico" aria-hidden="true">
                    <svg viewBox="0 0 24 24">{f.icon}</svg>
                  </div>
                  <h3>{f.title}</h3>
                  <p>{f.body}</p>
                </article>
              ))}
              <article className="feature feature-wide">
                <div className="ico" aria-hidden="true">
                  <svg viewBox="0 0 24 24">{WEB3.icon}</svg>
                </div>
                <div>
                  <h3>
                    {WEB3.title}
                    <span className="preview-chip">Preview</span>
                  </h3>
                  <p>{WEB3.body}</p>
                  <p className="feature-note">
                    {WEB3.note} <a href={docsUrl("plugins/web3-widgets")}>See the widgets <span aria-hidden="true">→</span></a>
                  </p>
                </div>
              </article>
            </div>
          </div>
        </section>

        <section id="coming-from" className="section">
          <div className="wrap">
            <h2>Coming from another framework?</h2>
            <p className="sub">Widgets keep the names you know from React Native and Flutter. The differences are mostly Rust spelling.</p>
            <div className="from-cards">
              {COMING_FROM.map((card) => (
                <article className="from-card" key={card.id} aria-labelledby={`from-${card.id}`}>
                  <h3 id={`from-${card.id}`}>
                    {card.title}
                    {card.preview && <span className="preview-chip">Preview</span>}
                  </h3>
                  <ul>
                    {card.rows.map((row) => (
                      <li key={row.anchor}>
                        <a href={`${card.guide}#${row.anchor}`}>
                          <code className="from">{row.from}</code>
                          <span className="arrow" aria-hidden="true">→</span>
                          <span className="sr-only"> becomes </span>
                          <code className="to">{row.to}</code>
                        </a>
                      </li>
                    ))}
                  </ul>
                  <a className="from-guide" href={card.guide}>
                    Read the guide <span aria-hidden="true">→</span>
                  </a>
                </article>
              ))}
            </div>
          </div>
        </section>

        <section id="status" className="section alt">
          <div className="wrap">
            <h2>Where it’s at</h2>
            <p className="sub">
              Nilk is in early development. An early preview, <a href="https://crates.io/crates/nilk">0.0.12, is on crates.io</a>.
              Start an app with <code>cargo install cargo-nilk</code>, then <code>cargo nilk new my_app</code> and{" "}
              <code>cargo nilk run android</code>. Here’s what’s done and what has been checked.
            </p>
            <ol className="roadmap">
              {ROADMAP.map((r) => (
                <li key={r.title} className={r.done ? "done" : "next"}>
                  <span className="badge">{r.done ? "Done" : "Next"}</span>
                  <h3>{r.title}</h3>
                  <p>{r.body}</p>
                </li>
              ))}
            </ol>
            <div className="platforms">
              <div className="platform">
                <h3>Android <span className="pill ok">Checked on a device</span></h3>
                <p>Release builds were run on a phone with Android 14: the login and feed examples, rotation, and scrolling through all 1,000 posts.</p>
              </div>
              <div className="platform">
                <h3>iOS <span className="pill wait">Compiles, not run yet</span></h3>
                <p>The UIKit backend type-checks for device and simulator. It hasn’t been run on an iPhone yet.</p>
              </div>
            </div>
          </div>
        </section>
      </main>

      <footer className="footer">
        <div className="wrap footer-inner">
          <Brand />
          <p>A mobile UI framework in Rust. Not affiliated with Google, Meta, Flutter or React Native.</p>
        </div>
      </footer>
    </>
  );
}
