use nilk::prelude::*;

fn main() {
    let _a: Widget = ui! { Padding(child: Text("x")) };
    let _b: Widget = Opacity::new().child(Text::new("x")).into();
}
