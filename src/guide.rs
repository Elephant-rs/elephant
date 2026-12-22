// The guides live in `docs/guide/` as Markdown and are included here, so
// they read the same on GitHub and on docs.rs. Every Rust example in them
// is a doctest: `cargo test` compiles it, so the guides cannot drift from
// the API. This module holds no code and exists only in documentation
// builds (`cfg(doc)`) and doctest runs (`cfg(doctest)`).
#![doc = include_str!("../docs/guide/README.md")]

#[doc = include_str!("../docs/guide/01-getting-started.md")]
pub mod getting_started {}

#[doc = include_str!("../docs/guide/02-schema.md")]
pub mod schema {}

#[doc = include_str!("../docs/guide/03-select.md")]
pub mod select {}

#[doc = include_str!("../docs/guide/04-mutations.md")]
pub mod mutations {}

#[doc = include_str!("../docs/guide/05-execution.md")]
pub mod execution {}

#[cfg(all(
    feature = "uuid",
    feature = "chrono",
    feature = "rust_decimal",
    feature = "serde_json"
))]
#[doc = include_str!("../docs/guide/06-types.md")]
pub mod types {}

#[doc = include_str!("../docs/guide/07-connections.md")]
pub mod connections {}

#[doc = include_str!("../docs/guide/08-errors.md")]
pub mod errors {}

#[cfg(feature = "migrate")]
#[doc = include_str!("../docs/guide/09-migrations.md")]
pub mod migrations {}

#[doc = include_str!("../docs/guide/10-ai-reference.md")]
pub mod ai_reference {}
