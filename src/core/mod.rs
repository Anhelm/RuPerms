//! RuPerms core: the permission engine and everything that can be tested
//! without a running game.
//!
//! The core never references host traits or the game SDK, so `cargo test`
//! runs it anywhere. The Horizon glue lives in [`crate::horizon`].

pub mod commands;
pub mod defaults;
pub mod engine;
pub mod json;
pub mod model;
pub mod node;
pub mod store;
pub mod toml_lite;
pub mod tristate;

pub use commands::{Args, Op, Outcome, Sender};
pub use defaults::{Config, DEFAULT_CONFIG_TOML, DEFAULT_GROUPS_TOML};
pub use engine::{AnswerError, NodeDefault, Resolved, Value, ValueType};
pub use model::Database;
pub use store::{from_json, to_json, FORMAT_VERSION};
pub use toml_lite::Document;
pub use tristate::Tristate;
