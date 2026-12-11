//! The adapter files compiled into the binary: `(path under adapters/, text)`. A test keeps this
//! list equal to the files in `adapters/` and their hashes equal to `manifest.json`.
pub const FILES: &[(&str, &str)] = &[
    (
        "arxiv/search.toml",
        include_str!("adapters/arxiv/search.toml"),
    ),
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
