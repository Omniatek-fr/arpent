//! Arpent engine: everything that is not user interface.
//!
//! The engine is synchronous on purpose. Every storage is a [`fs::Volume`]; scanning,
//! file operations and archiving only know that trait, so they behave the same on a
//! local disk and on a network share.

pub mod error;
pub mod fs;
pub mod model;
pub mod path;
pub mod task;

pub use error::{Error, ErrorCode, Result};
pub use fs::{ReadStream, Volume, WriteStream};
pub use model::*;
pub use path::RelPath;
pub use task::Task;
