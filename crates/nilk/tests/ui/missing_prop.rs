use nilk::prelude::*;

#[component]
fn Counter(start: i32) -> Element {
    rsx! { Text { "{start}" } }
}

#[component]
fn App() -> Element {
    rsx! { Counter {} }
}

fn main() {}
