use nilk::prelude::*;

#[component]
fn Picker<T: Clone + PartialEq + 'static>(items: Vec<T>, title: String) -> Widget {
    ui! { Text("{title}: {items.len()}") }
}

fn main() {
    let _w: Widget = ui! { Picker(items: vec![1, 2]) };
}
