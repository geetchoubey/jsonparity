//! JSON Parity engine core: streaming tokenizer, hashed tape and semantic
//! diff. Pure Rust, no WASM dependencies.
#![forbid(unsafe_code)]

pub mod diag;
pub mod diff;
pub mod encoding;
pub mod hash;
pub mod ignore;
pub(crate) mod json;
pub mod number;
pub mod options;
pub mod patch;
pub mod path;
pub mod session;
pub mod strings;
pub mod suggest;
pub mod tape;
pub mod tokenizer;
pub mod view;

pub use diag::{Code, Diagnostic, Position, Severity};
pub use diff::{DiffJob, Status, diff};
pub use options::{DiffOptions, KeyRule, KeySpec, Tolerance};
pub use patch::{PatchJob, patch};
pub use session::{Doc, Session};
pub use tape::{DocStatus, Document, KeyEntry, Kind, Node, flags};
pub use view::{View, ViewInput, ViewOptions};
