use nilk::prelude::*;

#[component]
fn App() -> Element {
    rsx! { Button { label: "ok", enabled: "yes" } }
}

fn main() {}
