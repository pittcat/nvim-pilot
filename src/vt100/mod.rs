//! Vendored `vt100` 0.15.2 (MIT, see `LICENSE` and `UPSTREAM.md`) with local
//! grapheme-cluster cell patches. Kept as an internal module so publishing the
//! crate preserves the patched terminal behavior instead of silently falling
//! back to the upstream registry release.

#![allow(dead_code)]
#![allow(clippy::all)]

mod attrs;
mod cell;
mod grid;
mod parser;
mod row;
mod screen;
mod term;

#[allow(unused_imports)]
pub use attrs::Color;
#[allow(unused_imports)]
pub use cell::Cell;
pub use parser::Parser;
#[allow(unused_imports)]
pub use screen::{MouseProtocolEncoding, MouseProtocolMode, Screen};
