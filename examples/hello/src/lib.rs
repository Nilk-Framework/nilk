//! The Phase 1 demo, now also a gallery of the Phase 3 widgets: styled and
//! rich text, box decorations (shadows, borders, gradients, circles),
//! SafeArea, Stack/Positioned, Wrap, AspectRatio, Opacity, ClipRRect and
//! Expanded, with the window size from `use_window`.

use nilk::prelude::*;

#[component]
pub fn App() -> Widget {
    let mut presses = use_signal(|| 0u32);
    let window = use_window();
    let faded = presses() % 2 == 1;
    let label = match presses() {
        0 => "Tap the button".to_string(),
        n => format!("Tapped {n} times"),
    };
    let caption = TextStyle::new().font_size(13).color(Colors::GREY);
    let bold = TextStyle::new().font_weight(FontWeight::BOLD);
    let italic = TextStyle::new()
        .font_style(FontStyle::Italic)
        .color(Colors::INDIGO);
    let underline = TextStyle::new().decoration(TextDecoration::Underline);
    let strike = TextStyle::new().decoration(TextDecoration::LineThrough);
    let long = "Text that is too long for two lines is cut off with an ellipsis, \
                however wide the screen is, as long as it is not very wide at all.";
    let shadow = BoxShadow::new()
        .color(Color::new(0x4000_0000))
        .offset(Offset::new(0, 3))
        .blur_radius(8);
    let card = BoxDecoration::new()
        .color(Colors::WHITE)
        .border_radius(BorderRadius::circular(12))
        .box_shadow([shadow]);
    let avatar = BoxDecoration::new()
        .color(Colors::AMBER)
        .shape(BoxShape::Circle)
        .border(Border::all(Colors::WHITE, 3))
        .box_shadow([shadow]);
    let uneven = BoxDecoration::new().color(Color::new(0xFFEE_EEEE)).border(
        Border::new()
            .left(BorderSide::new(Colors::RED, 6))
            .bottom(BorderSide::new(Colors::BLUE, 2)),
    );
    let banner = BoxDecoration::new()
        .gradient(
            LinearGradient::new([Colors::INDIGO, Colors::PURPLE, Colors::PINK])
                .begin(Alignment::TOP_LEFT)
                .end(Alignment::BOTTOM_RIGHT),
        )
        .border_radius(BorderRadius::circular(16));
    let chip = BoxDecoration::new()
        .border(Border::all(Colors::GREY, 1))
        .border_radius(BorderRadius::circular(14));
    let chips = ["Rust", "Taffy", "Kotlin", "UIKit", "Flutter-style"];
    ui! {
        SafeArea(child: Padding(padding: EdgeInsets::all(16), child: Column(
            cross_axis_alignment: CrossAxisAlignment::Stretch,
            spacing: 12,
            children: [
                Text("{window.size.width}x{window.size.height} {window.orientation():?}",
                     style: caption),
                Text::rich(TextSpan(style: TextStyle::new().font_size(20), children: [
                    TextSpan(text: "Rich "),
                    TextSpan(text: "bold ", style: bold),
                    TextSpan(text: "italic ", style: italic),
                    TextSpan(text: "under", style: underline),
                    TextSpan(text: "struck", style: strike),
                ])),
                Text(long, max_lines: 2, overflow: TextOverflow::Ellipsis),
                Text("Centred and spaced", text_align: TextAlign::Center,
                     style: TextStyle::new().letter_spacing(3).font_weight(FontWeight::W300)),
                Row(spacing: 12, children: [
                    Expanded(child: Container(height: 56, decoration: card,
                                              child: Center(child: Text("Card")))),
                    Container(width: 56, height: 56, decoration: avatar),
                    Container(width: 56, height: 56, decoration: uneven),
                ]),
                Stack(children: [
                    Container(height: 90, decoration: banner),
                    Positioned(top: 8, right: 8, child: ClipRRect(
                        border_radius: BorderRadius::circular(12),
                        child: Container(color: Colors::AMBER, padding: EdgeInsets::symmetric(8, 4),
                                         child: Text("badge")),
                    )),
                    Positioned(left: 16, bottom: 12, child: Text("Stack + gradient",
                        style: TextStyle::new().color(Colors::WHITE))),
                ]),
                Wrap(spacing: 8, run_spacing: 8, children: [
                    for name in chips {
                        Container(decoration: chip.clone(), padding: EdgeInsets::symmetric(12, 4),
                                  child: Text(name))
                    },
                ]),
                Row(children: [
                    SizedBox(width: 120, child: AspectRatio(aspect_ratio: 16.0 / 9.0,
                        child: Opacity(opacity: if faded { 0.3 } else { 1.0 },
                            child: Container(color: Colors::PURPLE)))),
                    Expanded(child: Center(child: Text(label))),
                ]),
                Center(child: Button(label: "Tap me", on_pressed: move |_| presses += 1)),
            ],
        )))
    }
}

#[cfg(target_os = "android")]
nilk_android::export_app!(App);

#[cfg(target_os = "ios")]
nilk_ios::export_app!(App);
