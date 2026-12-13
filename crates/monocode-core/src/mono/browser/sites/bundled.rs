//! The adapter files compiled into the binary: `(path under adapters/, text)`. A test keeps this
//! list equal to the files in `adapters/` and their hashes equal to `manifest.json`.
pub const FILES: &[(&str, &str)] = &[
    (
        "arxiv/search.toml",
        include_str!("adapters/arxiv/search.toml"),
    ),
    (
        "bluesky/profile.toml",
        include_str!("adapters/bluesky/profile.toml"),
    ),
    (
        "bluesky/search.toml",
        include_str!("adapters/bluesky/search.toml"),
    ),
    (
        "crates/package.toml",
        include_str!("adapters/crates/package.toml"),
    ),
    (
        "devto/article.toml",
        include_str!("adapters/devto/article.toml"),
    ),
    ("devto/tag.toml", include_str!("adapters/devto/tag.toml")),
    (
        "github/issue.toml",
        include_str!("adapters/github/issue.toml"),
    ),
    ("github/pr.toml", include_str!("adapters/github/pr.toml")),
    (
        "github/repo.toml",
        include_str!("adapters/github/repo.toml"),
    ),
    (
        "github/trending.toml",
        include_str!("adapters/github/trending.toml"),
    ),
    (
        "hn/comments.toml",
        include_str!("adapters/hn/comments.toml"),
    ),
    ("hn/front.toml", include_str!("adapters/hn/front.toml")),
    ("hn/item.toml", include_str!("adapters/hn/item.toml")),
    ("hn/search.toml", include_str!("adapters/hn/search.toml")),
    ("hn/top.toml", include_str!("adapters/hn/top.toml")),
    (
        "lobsters/front.toml",
        include_str!("adapters/lobsters/front.toml"),
    ),
    (
        "npm/package.toml",
        include_str!("adapters/npm/package.toml"),
    ),
    (
        "pypi/package.toml",
        include_str!("adapters/pypi/package.toml"),
    ),
    (
        "reddit/subreddit.toml",
        include_str!("adapters/reddit/subreddit.toml"),
    ),
    (
        "reddit/thread.toml",
        include_str!("adapters/reddit/thread.toml"),
    ),
    (
        "stackoverflow/answers.toml",
        include_str!("adapters/stackoverflow/answers.toml"),
    ),
    (
        "stackoverflow/question.toml",
        include_str!("adapters/stackoverflow/question.toml"),
    ),
    (
        "stackoverflow/search.toml",
        include_str!("adapters/stackoverflow/search.toml"),
    ),
    ("v2ex/hot.toml", include_str!("adapters/v2ex/hot.toml")),
    ("v2ex/topic.toml", include_str!("adapters/v2ex/topic.toml")),
    (
        "wikipedia/search.toml",
        include_str!("adapters/wikipedia/search.toml"),
    ),
    (
        "wikipedia/summary.toml",
        include_str!("adapters/wikipedia/summary.toml"),
    ),
    (
        "youtube/search.toml",
        include_str!("adapters/youtube/search.toml"),
    ),
    (
        "youtube/transcript.toml",
        include_str!("adapters/youtube/transcript.toml"),
    ),
    (
        "youtube/video.toml",
        include_str!("adapters/youtube/video.toml"),
    ),
];
