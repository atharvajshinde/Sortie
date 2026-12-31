//! The player's pilot: how the head moves and what it looks at.

pub mod attention;
pub mod body;
pub mod head;
pub mod scan;
pub mod weight;

pub use attention::{Attention, AutoLook, Focus, LookSettings, Sight};
pub use head::{Head, HeadFeel, Motion};
