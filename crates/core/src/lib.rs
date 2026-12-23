//! ThunderAPI core.
//!
//! Nothing in this crate (or in the engine) knows about the interface: the graphics
//! framework can be changed, or a CLI added, without touching it.

pub mod collections;
pub mod error;
pub mod folders;
pub mod link;
pub mod search;
pub mod secrets;
pub mod settings;
pub mod storage;
pub mod store;
pub mod text;

pub use error::{CoreError, UiError};
pub use text::{Lang, Text};
