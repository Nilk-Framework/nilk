//! Phase 3 demo: a login form. Controlled text fields with validation, a
//! show/hide toggle on a `GestureDetector`, the logo from the app's assets,
//! a decorated card, and a button that stays disabled (`on_pressed: None`)
//! until the form is valid.
//!
//! The same app is written twice, once per syntax: [`ui_syntax::App`]
//! (exported to the platforms) and [`builders::App`]. A test checks that
//! both emit exactly the same native operations.

use nilk::prelude::*;

/// Why `email` is not acceptable (`None`: it is, or nothing is typed yet).
pub fn email_error(email: &str) -> Option<&'static str> {
    let at = email.find('@');
    match at {
        _ if email.is_empty() => None,
        Some(i) if i > 0 && email[i + 1..].contains('.') && !email.ends_with('.') => None,
        _ => Some("Enter a valid email address"),
    }
}

pub const MIN_PASSWORD: usize = 6;

pub fn can_sign_in(email: &str, password: &str) -> bool {
    !email.is_empty() && email_error(email).is_none() && password.chars().count() >= MIN_PASSWORD
}

fn card() -> BoxDecoration {
    BoxDecoration::new()
        .color(Colors::WHITE)
        .border_radius(BorderRadius::circular(16))
        .box_shadow([BoxShadow::new()
            .color(Color::new(0x2200_0000))
            .offset(Offset::new(0, 4))
            .blur_radius(12)])
}

fn background() -> BoxDecoration {
    BoxDecoration::new().gradient(
        LinearGradient::new([Color::new(0xFFE8_EAF6), Color::new(0xFFF3_E5F5)])
            .begin(Alignment::TOP_CENTER)
            .end(Alignment::BOTTOM_CENTER),
    )
}

fn title() -> TextStyle {
    TextStyle::new().font_size(26).font_weight(FontWeight::BOLD)
}

fn label() -> TextStyle {
    TextStyle::new()
        .font_size(13)
        .font_weight(FontWeight::W600)
        .color(Colors::GREY)
}

fn error() -> TextStyle {
    TextStyle::new().font_size(13).color(Colors::RED)
}

fn link() -> TextStyle {
    TextStyle::new()
        .color(Colors::INDIGO)
        .font_weight(FontWeight::W600)
}

pub mod ui_syntax {
    use super::*;

    #[component]
    pub fn App() -> Widget {
        let user = use_signal(|| None::<String>);
        match user() {
            Some(name) => ui! { Welcome(name: name, on_sign_out: move |_| user.set(None)) },
            None => ui! { LoginForm(on_sign_in: move |name| user.set(Some(name))) },
        }
    }

    #[component]
    pub fn LoginForm(on_sign_in: EventHandler<String>) -> Widget {
        let email = use_signal(String::new);
        let password = use_signal(String::new);
        let show = use_signal(|| false);

        let valid = can_sign_in(&email(), &password());
        let submit = move |to: &EventHandler<String>| {
            if can_sign_in(&email.peek(), &password.peek()) {
                to.call(email.peek());
            }
        };
        let on_key = {
            let to = on_sign_in.clone();
            move |_: String| submit(&to)
        };
        let on_button = valid.then(|| EventHandler::new(move |_: PressEvent| submit(&on_sign_in)));
        let bad_email = email_error(&email()).unwrap_or_default();
        let toggle = if show() { "Hide" } else { "Show" };

        ui! {
            DecoratedBox(decoration: background(), child: SafeArea(child: SingleChildScrollView(
                padding: EdgeInsets::all(24),
                child: Column(cross_axis_alignment: CrossAxisAlignment::Stretch, spacing: 16, children: [
                    Center(child: Image::asset("logo.png", width: 72, height: 72)),
                    Text("Welcome back", style: title(), text_align: TextAlign::Center),
                    Container(decoration: card(), padding: EdgeInsets::all(20), child: Column(
                        cross_axis_alignment: CrossAxisAlignment::Stretch,
                        spacing: 8,
                        children: [
                            Text("EMAIL", style: label()),
                            TextField(
                                value: email(),
                                on_changed: move |s| email.set(s),
                                keyboard_type: TextInputType::EmailAddress,
                                text_input_action: TextInputAction::Next,
                                decoration: InputDecoration::new().hint_text("you@example.com"),
                            ),
                            if !bad_email.is_empty() { Text(bad_email, style: error()) },
                            SizedBox(height: 8),
                            Text("PASSWORD", style: label()),
                            Row(children: [
                                Expanded(child: TextField(
                                    value: password(),
                                    on_changed: move |s| password.set(s),
                                    on_submitted: on_key,
                                    obscure_text: !show(),
                                    decoration: InputDecoration::new()
                                        .hint_text(format!("At least {MIN_PASSWORD} characters")),
                                )),
                                GestureDetector(
                                    on_tap: move |_| show.set(!show.peek()),
                                    child: Padding(padding: EdgeInsets::all(12),
                                                   child: Text(toggle, style: link())),
                                ),
                            ]),
                        ],
                    )),
                    Button(
                        label: "Sign in",
                        on_pressed: on_button,
                    ),
                ]),
            ))),
        }
    }

    #[component]
    pub fn Welcome(name: String, on_sign_out: EventHandler<PressEvent>) -> Widget {
        ui! {
            SafeArea(child: Center(child: Column(spacing: 16, children: [
                Image::asset("logo.png", width: 96, height: 96),
                Text("Signed in as {name}", style: title().font_size(20)),
                Button(label: "Sign out", on_pressed: on_sign_out),
            ])))
        }
    }
}

pub mod builders {
    use super::*;

    #[component]
    pub fn App() -> Widget {
        let user = use_signal(|| None::<String>);
        match user() {
            Some(name) => Welcome::new()
                .name(name)
                .on_sign_out(move |_| user.set(None))
                .into(),
            None => LoginForm::new()
                .on_sign_in(move |name| user.set(Some(name)))
                .into(),
        }
    }

    #[component]
    pub fn LoginForm(on_sign_in: EventHandler<String>) -> Widget {
        let email = use_signal(String::new);
        let password = use_signal(String::new);
        let show = use_signal(|| false);

        let valid = can_sign_in(&email(), &password());
        let submit = move |to: &EventHandler<String>| {
            if can_sign_in(&email.peek(), &password.peek()) {
                to.call(email.peek());
            }
        };
        let on_key = {
            let to = on_sign_in.clone();
            move |_: String| submit(&to)
        };
        let on_button = valid.then(|| EventHandler::new(move |_: PressEvent| submit(&on_sign_in)));
        let bad_email = email_error(&email()).unwrap_or_default();
        let toggle = if show() { "Hide" } else { "Show" };

        let fields = Column::new()
            .cross_axis_alignment(CrossAxisAlignment::Stretch)
            .spacing(8)
            .children(widgets![
                Text::new("EMAIL").style(label()),
                TextField::new()
                    .value(email())
                    .on_changed(move |s| email.set(s))
                    .keyboard_type(TextInputType::EmailAddress)
                    .text_input_action(TextInputAction::Next)
                    .decoration(InputDecoration::new().hint_text("you@example.com")),
                (!bad_email.is_empty()).then(|| Text::new(bad_email).style(error())),
                SizedBox::new().height(8),
                Text::new("PASSWORD").style(label()),
                Row::new().children(widgets![
                    Expanded::new().child(
                        TextField::new()
                            .value(password())
                            .on_changed(move |s| password.set(s))
                            .on_submitted(on_key)
                            .obscure_text(!show())
                            .decoration(
                                InputDecoration::new()
                                    .hint_text(format!("At least {MIN_PASSWORD} characters")),
                            ),
                    ),
                    GestureDetector::new()
                        .on_tap(move |_| show.set(!show.peek()))
                        .child(
                            Padding::new()
                                .padding(EdgeInsets::all(12))
                                .child(Text::new(toggle).style(link())),
                        ),
                ]),
            ]);

        DecoratedBox::new()
            .decoration(background())
            .child(
                SafeArea::new().child(
                    SingleChildScrollView::new()
                        .padding(EdgeInsets::all(24))
                        .child(
                            Column::new()
                                .cross_axis_alignment(CrossAxisAlignment::Stretch)
                                .spacing(16)
                                .children(widgets![
                                    Center::new()
                                        .child(Image::asset("logo.png").width(72).height(72)),
                                    Text::new("Welcome back")
                                        .style(title())
                                        .text_align(TextAlign::Center),
                                    Container::new()
                                        .decoration(card())
                                        .padding(EdgeInsets::all(20))
                                        .child(fields),
                                    Button::new().label("Sign in").on_pressed(on_button),
                                ]),
                        ),
                ),
            )
            .into()
    }

    #[component]
    pub fn Welcome(name: String, on_sign_out: EventHandler<PressEvent>) -> Widget {
        SafeArea::new()
            .child(
                Center::new().child(Column::new().spacing(16).children(widgets![
                    Image::asset("logo.png").width(96).height(96),
                    text!("Signed in as {name}").style(title().font_size(20)),
                    Button::new().label("Sign out").on_pressed(on_sign_out),
                ])),
            )
            .into()
    }
}

#[cfg(target_os = "android")]
nilk_android::export_app!(ui_syntax::App);

#[cfg(target_os = "ios")]
nilk_ios::export_app!(ui_syntax::App);
