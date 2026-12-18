//! A Rust implementation of the Langsam language.
//!
//! The design and phase breakdown live in
//! `docs/20261130-initial-implementation/`. This crate is the reusable
//! library; the `langsam` binary is a thin CLI over it.

pub mod error;
pub mod reader;
pub mod value;
pub mod vm;

pub use error::{Control, Error, Result};
pub use reader::ReadContext;
pub use value::{ObjId, Value};
pub use vm::{Config, Vm};

pub(crate) mod bytecode;
pub(crate) mod compiler;
pub(crate) mod embedded;
pub(crate) mod gc;
pub(crate) mod heap;
pub(crate) mod map;
pub(crate) mod namespace;
pub(crate) mod naming;
pub(crate) mod protocols;
pub(crate) mod types;

/// The crate version, as reported by `langsam --version`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
