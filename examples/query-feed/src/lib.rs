//! nilk-query demo: a feed of 200 posts from a (fake, in-process) paged
//! API.
//!
//! - The posts come from `use_infinite_query`, twenty at a time; the next
//!   page is fetched when the list's end comes near (`on_end_reached`).
//! - Refresh refetches every loaded page, in order.
//! - Like is a mutation with an optimistic update: the heart changes at
//!   once, in the cached pages, and the server's count replaces it.
//! - The "Writers" line has one query per author on the loaded pages,
//!   with `use_queries`: authors already fetched aren't fetched again as
//!   more pages load.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use nilk::prelude::*;
use nilk::task::sleep;
use nilk_query::*;

/// Posts in all.
pub const TOTAL: u32 = 200;
/// Posts per page.
pub const PAGE: u32 = 20;

const AUTHORS: &[&str] = &[
    "Ada", "Grace", "Linus", "Margaret", "Dennis", "Barbara", "Ken",
];

#[derive(Clone, Debug, PartialEq)]
pub struct Post {
    pub id: u32,
    pub author: u32,
    pub body: String,
    pub likes: u32,
    pub liked: bool,
}

/// A page of the feed, and the cursor of the next one.
#[derive(Clone, Debug, PartialEq)]
pub struct FeedPage {
    pub posts: Vec<Post>,
    pub next: Option<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Author {
    pub id: u32,
    pub name: String,
    pub posts: u32,
}

/// The fake API. Everything it answers takes `delay`.
pub struct Server {
    delay: Duration,
    /// Post id to (likes, liked by me).
    likes: Mutex<HashMap<u32, (u32, bool)>>,
    pub page_reads: AtomicUsize,
    pub author_reads: AtomicUsize,
}

impl Server {
    pub fn new(delay: Duration) -> Arc<Server> {
        Arc::new(Server {
            delay,
            likes: Mutex::new(HashMap::new()),
            page_reads: AtomicUsize::new(0),
            author_reads: AtomicUsize::new(0),
        })
    }

    fn post(&self, id: u32) -> Post {
        let (likes, liked) = self
            .likes
            .lock()
            .unwrap()
            .get(&id)
            .copied()
            .unwrap_or(((id * 7) % 50, false));
        let author = id % AUTHORS.len() as u32;
        Post {
            id,
            author,
            body: format!(
                "Post #{id}: notes from {} on shipping native apps in Rust.",
                AUTHORS[author as usize]
            ),
            likes,
            liked,
        }
    }

    pub async fn page(self: Arc<Self>, cursor: u32) -> Result<FeedPage, String> {
        self.page_reads.fetch_add(1, Ordering::SeqCst);
        sleep(self.delay).await;
        let end = (cursor + PAGE).min(TOTAL);
        Ok(FeedPage {
            posts: (cursor..end).map(|id| self.post(id)).collect(),
            next: (end < TOTAL).then_some(end),
        })
    }

    /// Toggles my like of post `id`; returns the post as it is now.
    pub async fn like(self: Arc<Self>, id: u32) -> Result<Post, String> {
        sleep(self.delay).await;
        let base = self.post(id);
        self.likes.lock().unwrap().insert(
            id,
            if base.liked {
                (base.likes - 1, false)
            } else {
                (base.likes + 1, true)
            },
        );
        Ok(self.post(id))
    }

    pub async fn author(self: Arc<Self>, id: u32) -> Result<Author, String> {
        self.author_reads.fetch_add(1, Ordering::SeqCst);
        sleep(self.delay).await;
        let n = AUTHORS.len() as u32;
        Ok(Author {
            id,
            name: AUTHORS[id as usize].to_string(),
            posts: TOTAL / n + u32::from(id < TOTAL % n),
        })
    }
}

/// Shared with components: compared by pointer, as props must be
/// `PartialEq`.
#[derive(Clone)]
pub struct Api(pub Arc<Server>);
impl PartialEq for Api {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

type Pages = InfiniteData<FeedPage, u32>;

/// The feed query, written once for the hook, prefetching and the cache.
pub fn feed(server: &Arc<Server>) -> InfiniteQueryOptions<&'static str, FeedPage, u32, String> {
    let s = server.clone();
    infinite_query_options(
        "feed",
        0,
        move |_, cursor| s.clone().page(cursor),
        |last: &FeedPage, _, _, _| last.next,
    )
    .stale_time(Duration::from_secs(60))
}

fn author(server: &Arc<Server>, id: u32) -> QueryOptions<(&'static str, u32), Author, String> {
    let s = server.clone();
    query_options(("author", id), move |(_, id)| s.clone().author(id))
        .stale_time(Duration::from_secs(300))
}

/// Replaces post `id` in the cached pages with `f(post)`.
fn update_post(client: &QueryClient, id: u32, f: impl Fn(&mut Post)) {
    client.update_query_data("feed", |pages: Option<&Pages>| {
        let mut pages = pages?.clone();
        for page in &mut pages.pages {
            for post in &mut page.posts {
                if post.id == id {
                    f(post);
                }
            }
        }
        Some(pages)
    });
}

fn heart(p: &Post) -> String {
    if p.liked {
        format!("♥ {}", p.likes)
    } else {
        format!("♡ {}", p.likes)
    }
}

/// The app, on a server that answers in 600 ms.
#[component]
pub fn App() -> Widget {
    static SERVER: OnceLock<Arc<Server>> = OnceLock::new();
    provide_query_client(use_hook(QueryClient::new));
    let api = Api(SERVER
        .get_or_init(|| Server::new(Duration::from_millis(600)))
        .clone());
    ui! { Feed(api: api) }
}

#[component]
pub fn Feed(api: Api) -> Widget {
    let server = api.0.clone();
    let client = use_query_client();
    let feed = use_infinite_query_with(feed(&server));

    let (c1, c2, c3) = (client.clone(), client.clone(), client.clone());
    let s = server.clone();
    let like = use_mutation_with(
        mutation_options(move |id: u32| s.clone().like(id))
            .on_mutate(move |id: &u32| {
                c1.cancel_queries("feed");
                let before = c1.get_query_data::<Pages>("feed");
                update_post(&c1, *id, |p| {
                    p.liked = !p.liked;
                    p.likes = if p.liked {
                        p.likes + 1
                    } else {
                        p.likes.saturating_sub(1)
                    };
                });
                before
            })
            .on_success(move |post: &Post, _, _| {
                let post = post.clone();
                update_post(&c2, post.id, move |p| *p = post.clone());
            })
            .on_error(move |_, _, before| {
                if let Some(before) = before {
                    c3.set_query_data("feed", before.clone());
                }
            }),
    );

    let posts: Vec<Post> = feed
        .with_data(|d| d.map(|d| d.items(|page| &page.posts).cloned().collect()))
        .unwrap_or_default();

    // One query per author on the loaded pages, in order of first post.
    let mut ids: Vec<u32> = Vec::new();
    for p in &posts {
        if !ids.contains(&p.author) {
            ids.push(p.author);
        }
    }
    let writers = use_queries(ids.iter().map(|id| author(&server, *id)).collect());
    let writers: Vec<String> = writers
        .iter()
        .map(|q| {
            q.data()
                .map_or("…".to_string(), |a| format!("{} ({})", a.name, a.posts))
        })
        .collect();
    let writers = format!("Writers: {}", writers.join(", "));

    let status = if feed.is_loading() {
        "Loading…".to_string()
    } else if feed.is_refetching() && !feed.is_fetching_next_page() {
        format!("{} posts · refreshing", posts.len())
    } else {
        format!("{} posts", posts.len())
    };
    let footer = if let Some(e) = feed.error() {
        format!("Couldn't load: {e}")
    } else if feed.is_fetching_next_page() {
        "Loading more…".to_string()
    } else if feed.is_success() && !feed.has_next_page() {
        format!("That's all {TOTAL} posts")
    } else {
        String::new()
    };

    let list = FlatList::new()
        .data(posts)
        .render_item(move |p: &Post, _| -> Widget {
            let id = p.id;
            let who = AUTHORS[p.author as usize];
            let body = p.body.clone();
            let hearts = heart(p);
            ui! {
                Padding(padding: EdgeInsets::symmetric(16, 10), child: Column(spacing: 4, children: [
                    Text(who, style: TextStyle::new().font_weight(FontWeight::BOLD)),
                    Text(body),
                    Button(label: hearts, on_pressed: move |_| like.mutate(id)),
                ]))
            }
        })
        .item_separator(|_| SizedBox::new().height(1.0))
        .estimated_item_size(110)
        .on_end_reached(move |_| feed.fetch_next_page());

    ui! {
        SafeArea(child: Column(children: [
            Padding(padding: EdgeInsets::symmetric(16, 12), child: Row(children: [
                Text("Feed", style: TextStyle::new().font_weight(FontWeight::BOLD).font_size(20)),
                Spacer(),
                Text(status),
                Button(label: "Refresh", on_pressed: move |_| feed.refetch()),
            ])),
            Padding(padding: EdgeInsets::symmetric(16, 0), child: Text(writers)),
            Expanded(child: { list }),
            Padding(padding: EdgeInsets::all(8), child: Text(footer)),
        ]))
    }
}

#[cfg(target_os = "android")]
nilk_android::export_app!(App);

#[cfg(target_os = "ios")]
nilk_ios::export_app!(App);
