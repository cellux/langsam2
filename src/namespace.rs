//! Namespaces and Vars (D7).

use std::collections::HashMap;

use crate::value::{ObjId, Value};

/// A namespace: a named collection of Vars plus aliases and refers.
#[derive(Debug)]
pub struct Namespace {
    pub name: Box<str>,
    /// `name -> Var` bindings defined in this namespace.
    pub vars: HashMap<Box<str>, ObjId>,
    /// `alias -> Namespace` aliases.
    pub aliases: HashMap<Box<str>, ObjId>,
    /// `name -> Var` bindings referred from other namespaces.
    pub refers: HashMap<Box<str>, ObjId>,
}

impl Namespace {
    pub fn new(name: impl Into<Box<str>>) -> Self {
        Namespace {
            name: name.into(),
            vars: HashMap::new(),
            aliases: HashMap::new(),
            refers: HashMap::new(),
        }
    }
}

/// A stable binding cell.
#[derive(Debug)]
pub struct Var {
    pub namespace: Box<str>,
    pub name: Box<str>,
    pub root: Value,
    pub is_macro: bool,
    pub is_private: bool,
    pub doc: Option<Box<str>>,
}

impl Var {
    pub fn new(namespace: impl Into<Box<str>>, name: impl Into<Box<str>>) -> Self {
        Var {
            namespace: namespace.into(),
            name: name.into(),
            root: Value::NIL,
            is_macro: false,
            is_private: false,
            doc: None,
        }
    }
}
