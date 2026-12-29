use nilk::prelude::*;

#[component]
fn Label<'a>(text: &'a str) -> Widget {
    ui! { Text(text) }
}

fn main() {}
