//! Error and control-flow types shared by the library.

use std::fmt;

use crate::value::Value;

/// A library-level error returned by fallible Langsam operations.
///
/// This is the error type callers of the library see. The VM's internal
/// non-local control flow is a separate type, [`Control`].
#[derive(Debug, Clone)]
pub enum Error {
    /// A feature that exists in the public API but is not implemented yet.
    NotImplemented(&'static str),
    /// A general runtime error described by a message.
    Message(String),
    /// An I/O failure, stored as a string so this type stays independent of
    /// `std::io`.
    Io(String),
    /// A language-level error with a kind, per D3. The reader uses `"read"`.
    Exception { kind: &'static str, message: String },
    /// An uncaught Langsam exception carrying its payload (D3/P12).
    Thrown(Value),
    /// The input ended in the middle of a form (the REPL buffers more, P13).
    Incomplete,
}

impl Error {
    /// Build a [`Error::Message`] from any string-like value.
    pub fn message(message: impl Into<String>) -> Self {
        Error::Message(message.into())
    }

    /// Build a kinded language-level error (a bridge to D3 exceptions).
    pub fn exception(kind: &'static str, message: impl Into<String>) -> Self {
        Error::Exception {
            kind,
            message: message.into(),
        }
    }

    /// The error kind, used for diagnostics and exception payloads.
    pub fn kind(&self) -> &str {
        match self {
            Error::NotImplemented(_) => "not-implemented",
            Error::Message(_) => "error",
            Error::Io(_) => "io",
            Error::Exception { kind, .. } => kind,
            Error::Thrown(_) => "throw",
            Error::Incomplete => "read",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotImplemented(what) => write!(f, "not implemented: {what}"),
            Error::Message(message) => f.write_str(message),
            Error::Io(message) => write!(f, "io error: {message}"),
            Error::Exception { kind, message } => write!(f, "{kind}: {message}"),
            Error::Thrown(payload) => write!(f, "uncaught exception: {payload:?}"),
            Error::Incomplete => write!(f, "incomplete input"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(err: std::io::Error) -> Self {
        Error::Io(err.to_string())
    }
}

/// Result alias for library operations.
pub type Result<T> = std::result::Result<T, Error>;

/// Internal non-local control-flow signal.
///
/// This is deliberately distinct from [`Error`]: `Error` reports a library
/// failure, whereas `Control` carries ordinary language control flow (early
/// `return`, `throw`) that the VM consumes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    /// An early return from the current function.
    Return,
    /// A thrown exception carrying its payload.
    Throw(crate::value::Value),
}
