use nilk::prelude::*;

#[component]
fn Counter(start: i32) -> Widget {
    ui! { Text("{start}") }
}

fn main() {
    let _w: Widget = Counter::new().into();
}
