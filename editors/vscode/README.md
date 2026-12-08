# Nilk for VS Code

Highlighting and snippets for [Nilk](https://github.com/Nilk-Framework/nilk)
in Rust files.

## Highlighting

The extension adds to VS Code's Rust highlighting; it doesn't replace it.
Inside Nilk's macros it shows:

- **`ui! { .. }`**: widget names (`Column`, `Text`, `EdgeInsets::all`),
  named arguments (`child:`, `on_pressed:`), `if` / `else` / `for` items,
  and `{expr}` interpolation in strings.
- **`rsx! { .. }`**: tags, attributes, fragments (`<>..</>`), `{expr}`
  attributes and children, tags inside closures
  (`render_item={|item, _| <Row .. />}`), and string interpolation.
- **`StyleSheet! { .. }`**: sheet names, entry names and style properties.
- **`text!("..")`**: string interpolation.

Rust inside `{ }` keeps Rust's own highlighting.

## Snippets

| Prefix | Inserts |
| --- | --- |
| `component` | a `#[component]` function with a `ui!` body |
| `component-rsx` | a `#[component]` function with an `rsx!` body |
| `ui!`, `rsx!` | a macro block |
| `column`, `row`, `button`, `for-item` | common `ui!` items |
| `stylesheet!` | a `StyleSheet!` with one entry |
| `text!` | an interpolated `text!` |
| `signal`, `memo`, `effect`, `use_context` | hooks |
| `navigator`, `nav` | a `Navigator` with a route `match`, and `use_navigator` |
| `export_app` | the Android and iOS `export_app!` lines |

## Developing

The extension is plain JSON: there's no code to build.

```sh
cd editors/vscode
npm install
npm test          # grammar tests in test/*.test.rs
npm run package   # builds nilk-<version>.vsix
code --install-extension nilk-0.1.0.vsix
```

To try changes without packaging, open `editors/vscode` in VS Code and press
F5. That starts a second VS Code window with the extension loaded.

Each grammar test is a line of Rust followed by `//  ^^^ scope` lines that
say which scope the characters above the carets must have; `- scope` means
they must not have it. The tests run against
`test/rust-stub.tmLanguage.json`, a small stand-in for VS Code's Rust
grammar, so they don't need VS Code installed.

The macro grammars are documented in `crates/nilk-syntax/src/lib.rs`
(`ui!`), `rsx.rs` and `stylesheet.rs`. When those change, update
`syntaxes/nilk.injection.tmLanguage.json` and add a test.

## License

MIT OR Apache-2.0, like the rest of Nilk.
