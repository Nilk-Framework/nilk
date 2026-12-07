// The three ways to write Nilk UI, and the code samples shown in each.
// Shared by the switcher, the side-by-side grid and the pre-paint script
// in layout.tsx, so they always agree.

export type StyleId = "builders" | "flutter" | "rn";
export type Lang = "rust" | "rsx";

export type CodeStyle = {
  id: StyleId;
  label: string;
  lang: Lang;
  /** Not in the current build yet (rsx! ships later). */
  preview?: boolean;
};

export const STYLES: CodeStyle[] = [
  { id: "builders", label: "Rust builders", lang: "rust" },
  { id: "flutter", label: "Flutter style", lang: "rust" },
  { id: "rn", label: "React Native style", lang: "rsx", preview: true },
];

export const DEFAULT_STYLE: StyleId = "flutter";
/** localStorage key, and the <html data-code> attribute the CSS reads. */
export const STYLE_KEY = "nilk-code-style";

export const COUNTER: Record<StyleId, string> = {
  builders: `
#[component]
fn Counter() -> Widget {
    let mut count = use_signal(|| 0);
    Column::new()
        .spacing(12.0)
        .children([
            text!("Count: {count}").into(),
            Button::new()
                .label("+1")
                .on_pressed(move |_| count += 1)
                .into(),
        ])
        .into()
}`,
  flutter: `
#[component]
fn Counter() -> Widget {
    let mut count = use_signal(|| 0);
    ui! {
        Column(spacing: 12, children: [
            Text("Count: {count}"),
            Button(
                label: "+1",
                on_pressed: move |_| count += 1,
            ),
        ])
    }
}`,
  rn: `
#[component]
fn Counter() -> Widget {
    let mut count = use_signal(|| 0);
    rsx! {
        <View style={styles.container}>
            <Text>"Count: {count}"</Text>
            <Button
                label="+1"
                on_press={move |_| count += 1}
            />
        </View>
    }
}

StyleSheet! {
    styles {
        container: { gap: 12 },
    }
}`,
};
