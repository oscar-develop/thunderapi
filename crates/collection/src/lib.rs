//! ThunderAPI collections: OpenCollection YAML folders, read and written as Bruno does.
//!
//! OpenCollection YAML is the only format ThunderAPI saves collections in. Nothing here knows
//! about the window or the network.

pub mod convert;
pub mod model;
pub mod tree;
pub mod watch;
pub mod yaml;

pub use model::*;
pub use tree::{Collection, Error, Node, NodeKind};
