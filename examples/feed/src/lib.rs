//! Phase 3 demo: a feed of 1,000 posts in a virtualized `ListView`. Posts
//! load a page at a time (`on_end_reached`); only the rows near the screen
//! exist, and their native views are reused as you scroll, so memory stays
//! flat however far you go. Every third post has a network image (with a
//! placeholder and an error builder); likes live in the app, not in the
//! (recycled) rows.
//!
//! The same app is written twice, once per syntax: [`ui_syntax::App`]
//! (exported to the platforms) and [`builders::App`]. A test checks that
//! both emit exactly the same native operations.

use std::collections::HashSet;
use std::rc::Rc;

use nilk::prelude::*;

/// Posts in all.
pub const TOTAL: usize = 1000;
/// Posts loaded at a time.
pub const PAGE: usize = 250;

#[derive(Clone, Debug, PartialEq)]
pub struct Post {
    pub id: usize,
    pub author: &'static str,
    pub minutes: u32,
    pub body: String,
    /// Every third post.
    pub image: Option<String>,
    pub likes: u32,
}

const AUTHORS: &[&str] = &[
    "Ada", "Grace", "Linus", "Margaret", "Dennis", "Barbara", "Ken", "Frances", "Alan", "Radia",
];
const WORDS: &[&str] = &[
    "rust", "layout", "native", "views", "scroll", "smooth", "today", "shipped", "a", "the", "new",
    "build", "phone", "widget", "and", "with", "tested", "fast", "memory", "flat", "list", "rows",
    "recycled", "flutter", "style", "api", "signals", "render", "diff", "frame",
];

/// The post with `id`: made up, but the same every time.
pub fn post(id: usize) -> Post {
    // A small LCG so lengths and words vary from post to post.
    let mut seed = (id as u64)
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    let mut next = move |n: usize| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((seed >> 33) as usize) % n
    };
    let len = 6 + next(40);
    let mut body: Vec<&str> = (0..len).map(|_| WORDS[next(WORDS.len())]).collect();
    body[0] = "Post";
    Post {
        id,
        author: AUTHORS[id % AUTHORS.len()],
        minutes: 1 + (id as u32 * 7) % 600,
        body: format!("{} #{id}.", body.join(" ")),
        image: id
            .is_multiple_of(3)
            .then(|| format!("https://picsum.photos/seed/nilk{id}/600/400")),
        likes: (next(200)) as u32,
    }
}

const PALETTE: &[Color] = &[
    Colors::INDIGO,
    Colors::TEAL,
    Colors::ORANGE,
    Colors::PINK,
    Colors::BLUE,
    Colors::BROWN,
];

const BACKGROUND: Color = Color::new(0xFFEE_EEEE);

fn avatar(p: &Post) -> BoxDecoration {
    BoxDecoration::new()
        .color(PALETTE[p.id % PALETTE.len()])
        .shape(BoxShape::Circle)
}

fn bold() -> TextStyle {
    TextStyle::new().font_weight(FontWeight::BOLD)
}

fn muted() -> TextStyle {
    TextStyle::new().font_size(13).color(Colors::GREY)
}

fn heart(liked: bool, likes: u32) -> String {
    let count = likes + u32::from(liked);
    if liked {
        format!("♥ {count}")
    } else {
        format!("♡ {count}")
    }
}

fn toggle(likes: Signal<HashSet<usize>>, id: usize) {
    likes.update(|s| {
        if !s.remove(&id) {
            s.insert(id);
        }
    });
}

/// The footer after the loaded posts.
fn footer_text(count: usize) -> String {
    if count < TOTAL {
        "Loading more…".to_string()
    } else {
        format!("That's all {TOTAL} posts")
    }
}

pub mod ui_syntax {
    use super::*;

    #[component]
    pub fn App() -> Widget {
        let count = use_signal(|| PAGE);
        let likes = use_signal(HashSet::<usize>::new);
        let posts = use_hook(|| Rc::new((0..TOTAL).map(|i| Rc::new(post(i))).collect::<Vec<_>>()));
        let controller = use_scroll_controller();
        let top = controller.clone();

        ui! {
            SafeArea(child: Column(children: [
                Container(color: Colors::WHITE, padding: EdgeInsets::symmetric(16, 12), child: Row(children: [
                    Text("Feed", style: bold().font_size(20)),
                    Spacer(),
                    ScrollStatus(controller: controller.clone(), count: count()),
                    GestureDetector(
                        on_tap: move |_| top.animate_to(0.0),
                        child: Padding(padding: EdgeInsets::only(16, 4, 0, 4),
                                       child: Text("Top", style: bold().color(Colors::INDIGO))),
                    ),
                ])),
                Expanded(child: Container(color: BACKGROUND, child: ListView::separated(
                    item_count: count() + 1,
                    item_builder: move |i| -> Widget {
                        if i == count.peek() {
                            return ui! { Footer(count: i) };
                        }
                        let p = posts[i].clone();
                        let liked = likes.with(|s| s.contains(&i));
                        ui! { PostCard(post: p, liked: liked, likes: likes) }
                    },
                    separator_builder: |_| SizedBox(height: 8),
                    controller: controller.clone(),
                    on_end_reached: move |_| {
                        if count.peek() < TOTAL {
                            count.set(count.peek() + PAGE);
                        }
                    },
                ))),
            ]))
        }
    }

    #[component]
    pub fn PostCard(post: Rc<Post>, liked: bool, likes: Signal<HashSet<usize>>) -> Widget {
        let id = post.id;
        let initial = &post.author[..1];
        let when = format!("{} min ago", post.minutes);
        let hearts = heart(liked, post.likes);
        let image = post.image.clone().unwrap_or_default();
        ui! {
            Container(color: Colors::WHITE, padding: EdgeInsets::all(16), child: Column(
                cross_axis_alignment: CrossAxisAlignment::Stretch,
                spacing: 12,
                children: [
                    Row(spacing: 12, children: [
                        Container(width: 40, height: 40, decoration: avatar(&post), child: Center(
                            child: Text(initial, style: bold().color(Colors::WHITE)))),
                        Expanded(child: Column(cross_axis_alignment: CrossAxisAlignment::Start, children: [
                            Text(post.author, style: bold()),
                            Text(when, style: muted()),
                        ])),
                    ]),
                    Text(post.body.clone()),
                    if !image.is_empty() {
                        ClipRRect(border_radius: BorderRadius::circular(8), child: Image::network(image,
                            height: 200,
                            fit: BoxFit::Cover,
                            placeholder: Container(color: BACKGROUND),
                            error_builder: |_| Center(child: Text("Couldn't load the image", style: muted())),
                        ))
                    },
                    Row(children: [
                        GestureDetector(on_tap: move |_| toggle(likes, id), child: Padding(
                            padding: EdgeInsets::symmetric(0, 4),
                            child: Text(hearts, style: bold().color(if liked { Colors::PINK } else { Colors::GREY })),
                        )),
                        Spacer(),
                        Text("#{id}", style: muted()),
                    ]),
                ],
            ))
        }
    }

    #[component]
    pub fn Footer(count: usize) -> Widget {
        ui! { Padding(padding: EdgeInsets::all(24), child: Center(child: Text(footer_text(count), style: muted()))) }
    }

    /// How far the feed is scrolled: its own component, so only it renders
    /// as the offset changes.
    #[component]
    pub fn ScrollStatus(controller: ScrollController, count: usize) -> Widget {
        let offset = controller.offset() as i64;
        ui! { Text("{count} posts · {offset}", style: muted()) }
    }
}

pub mod builders {
    use super::*;

    #[component]
    pub fn App() -> Widget {
        let count = use_signal(|| PAGE);
        let likes = use_signal(HashSet::<usize>::new);
        let posts = use_hook(|| Rc::new((0..TOTAL).map(|i| Rc::new(post(i))).collect::<Vec<_>>()));
        let controller = use_scroll_controller();
        let top = controller.clone();

        let header = Container::new()
            .color(Colors::WHITE)
            .padding(EdgeInsets::symmetric(16, 12))
            .child(Row::new().children(widgets![
                Text::new("Feed").style(bold().font_size(20)),
                Spacer::new(),
                ScrollStatus::new()
                    .controller(controller.clone())
                    .count(count()),
                GestureDetector::new()
                    .on_tap(move |_| top.animate_to(0.0))
                    .child(
                        Padding::new()
                            .padding(EdgeInsets::only(16, 4, 0, 4))
                            .child(Text::new("Top").style(bold().color(Colors::INDIGO))),
                    ),
            ]));

        let list = ListView::separated()
            .item_count(count() + 1)
            .item_builder(move |i| -> Widget {
                if i == count.peek() {
                    return Footer::new().count(i).into();
                }
                PostCard::new()
                    .post(posts[i].clone())
                    .liked(likes.with(|s| s.contains(&i)))
                    .likes(likes)
                    .into()
            })
            .separator_builder(|_| SizedBox::new().height(8))
            .controller(controller.clone())
            .on_end_reached(move |_| {
                if count.peek() < TOTAL {
                    count.set(count.peek() + PAGE);
                }
            });

        SafeArea::new()
            .child(Column::new().children(widgets![
                header,
                Expanded::new().child(Container::new().color(BACKGROUND).child(list)),
            ]))
            .into()
    }

    #[component]
    pub fn PostCard(post: Rc<Post>, liked: bool, likes: Signal<HashSet<usize>>) -> Widget {
        let id = post.id;
        let initial = &post.author[..1];
        let image = post.image.clone().map(|url| {
            ClipRRect::new()
                .border_radius(BorderRadius::circular(8))
                .child(
                    Image::network(url)
                        .height(200)
                        .fit(BoxFit::Cover)
                        .placeholder(Container::new().color(BACKGROUND))
                        .error_builder(|_| {
                            Center::new().child(Text::new("Couldn't load the image").style(muted()))
                        }),
                )
        });
        Container::new()
            .color(Colors::WHITE)
            .padding(EdgeInsets::all(16))
            .child(
                Column::new()
                    .cross_axis_alignment(CrossAxisAlignment::Stretch)
                    .spacing(12)
                    .children(widgets![
                        Row::new().spacing(12).children(widgets![
                            Container::new()
                                .width(40)
                                .height(40)
                                .decoration(avatar(&post))
                                .child(
                                    Center::new().child(
                                        Text::new(initial).style(bold().color(Colors::WHITE))
                                    )
                                ),
                            Expanded::new().child(
                                Column::new()
                                    .cross_axis_alignment(CrossAxisAlignment::Start)
                                    .children(widgets![
                                        Text::new(post.author).style(bold()),
                                        text!("{} min ago", post.minutes).style(muted()),
                                    ])
                            ),
                        ]),
                        Text::new(post.body.clone()),
                        image,
                        Row::new().children(widgets![
                            GestureDetector::new()
                                .on_tap(move |_| toggle(likes, id))
                                .child(Padding::new().padding(EdgeInsets::symmetric(0, 4)).child(
                                    Text::new(heart(liked, post.likes)).style(
                                        bold().color(if liked {
                                            Colors::PINK
                                        } else {
                                            Colors::GREY
                                        })
                                    )
                                )),
                            Spacer::new(),
                            text!("#{id}").style(muted()),
                        ]),
                    ]),
            )
            .into()
    }

    #[component]
    pub fn Footer(count: usize) -> Widget {
        Padding::new()
            .padding(EdgeInsets::all(24))
            .child(Center::new().child(Text::new(footer_text(count)).style(muted())))
            .into()
    }

    #[component]
    pub fn ScrollStatus(controller: ScrollController, count: usize) -> Widget {
        let offset = controller.offset() as i64;
        text!("{count} posts · {offset}").style(muted()).into()
    }
}

#[cfg(target_os = "android")]
nilk_android::export_app!(ui_syntax::App);

#[cfg(target_os = "ios")]
nilk_ios::export_app!(ui_syntax::App);
