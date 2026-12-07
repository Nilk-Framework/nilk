use nilk::prelude::*;

#[component]
fn Counter(start: i32) -> Widget {
    ui! { Text("{start}") }
}

#[component]
fn App() -> Widget {
    ui! { Column(children: [Counter()]) }
}

fn main() {}
