// A drawing of the `feed` example, not a screenshot: cards scroll on a
// loop (paused under prefers-reduced-motion). Follows the page's theme.

type Post = { author: string; minutes: number; body: string; likes: number; liked?: boolean; image?: boolean };

const POSTS: Post[] = [
  { author: "Ada", minutes: 1, body: "Shipped a native layout today. Rows recycled, memory flat.", likes: 42, liked: true, image: true },
  { author: "Grace", minutes: 8, body: "Signals render the diff. Smooth scroll with the new list.", likes: 17 },
  { author: "Linus", minutes: 15, body: "Tested on the phone: fast build, Flutter-style API.", likes: 103 },
  { author: "Margaret", minutes: 22, body: "Native views, laid out in Rust.", likes: 8, image: true },
];

function Card({ post, id }: { post: Post; id: number }) {
  return (
    <div className="card">
      <div className="who">
        <i>{post.author[0]}</i>
        <div>
          <b>{post.author}</b>
          <small>{post.minutes} min ago</small>
        </div>
      </div>
      <p>{post.body}</p>
      {post.image && (
        <div className="img">
          <svg viewBox="0 0 24 24">
            <rect x="3" y="4" width="18" height="16" rx="2" />
            <circle cx="9" cy="10" r="2" />
            <path d="m21 16-5-5-9 9" />
          </svg>
        </div>
      )}
      <div className="foot">
        <span className={post.liked ? "like" : undefined}>
          {post.liked ? "♥" : "♡"} {post.likes}
        </span>
        <small>#{id}</small>
      </div>
    </div>
  );
}

export function Phone() {
  return (
    <figure className="phone-wrap" aria-hidden="true">
      <div className="phone">
        <div className="phone-screen">
          <div className="app-bar">
            <b>Feed</b>
            <small>250 posts</small>
            <span>Top</span>
          </div>
          <div className="feed">
            <div className="feed-track">
              {/* Two identical copies, so the loop is seamless. */}
              {[0, 1].map((copy) => (
                <div key={copy}>
                  {POSTS.map((p, i) => (
                    <Card key={i} post={p} id={i} />
                  ))}
                </div>
              ))}
            </div>
          </div>
        </div>
      </div>
      <figcaption>
        The <code>feed</code> example: a virtualized <code>ListView</code>
      </figcaption>
    </figure>
  );
}
