use nilk::prelude::*;

#[component]
pub fn App() -> Widget {
    let mut count = use_signal(|| 0);
    ui! {
        SafeArea(child: Center(child: Column(spacing: 12, children: [
            Text("Count: {count}", style: TextStyle::new().font_size(24)),
            Button(label: "+1", on_pressed: move |_| count += 1),
        ])))
    }
}

#[cfg(target_os = "android")]
nilk_android::export_app!(App);

#[cfg(target_os = "ios")]
nilk_ios::export_app!(App);
