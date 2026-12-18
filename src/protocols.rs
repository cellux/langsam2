//! Protocols, method dispatch, and dispatch caches (P9, D8).
//!
//! A protocol is a named set of methods with optional defaults. Implementations
//! live in a `(protocol, type)` extension table; the resolved implementation is
//! memoized in a dispatch cache that a generation counter invalidates whenever
//! an implementation changes. Built-in types use the runtime fast paths and are
//! closed to built-in-protocol overrides.

use crate::error::{Error, Result};
use crate::heap::Object;
use crate::value::{ObjId, Value};
use crate::vm::{arity_error, build_call, build_list, Vm};

impl Vm {
    pub(crate) fn alloc_protocol(&mut self, name: &str, methods: Vec<Box<str>>) -> Value {
        let obj = self.alloc_object(Object::Protocol {
            name: name.into(),
            methods,
        });
        Value::object(obj)
    }

    pub(crate) fn alloc_method(&mut self, protocol: ObjId, name: &str) -> Value {
        let obj = self.alloc_object(Object::Method {
            protocol,
            name: name.into(),
        });
        Value::object(obj)
    }

    pub(crate) fn install_builtin_protocols(&mut self) {
        const PROTOCOLS: &[(&str, &[&str])] = &[
            ("Equatable", &["equal"]),
            ("Hashable", &["hash"]),
            ("Comparable", &["cmp"]),
            ("Arithmetic", &["add", "sub", "mul", "div", "mod", "neg"]),
            ("Indexable", &["get", "put", "del", "contains"]),
            ("Sized", &["len"]),
            ("Iterable", &["iter"]),
            ("Iterator", &["deref", "next"]),
            ("Invokable", &["invoke"]),
            ("Showable", &["repr", "str"]),
            ("Sliceable", &["slice"]),
        ];
        for (name, methods) in PROTOCOLS {
            let value = self.alloc_protocol(name, methods.iter().map(|m| Box::from(*m)).collect());
            self.push_root(value);
            let var = self.ensure_var(self.core_namespace, name);
            self.set_var_value(var, value);
            self.pop_root();
            if let Value::Ref(id) = value {
                self.builtin_protocols.insert(Box::from(*name), id);
            }
        }
    }

    pub(crate) fn builtin_protocol(&self, name: &str) -> Option<ObjId> {
        self.builtin_protocols.get(name).copied()
    }

    pub(crate) fn register_default(
        &mut self,
        protocol: ObjId,
        method: ObjId,
        implementation: Value,
    ) {
        self.defaults.insert((protocol, method), implementation);
        self.generation += 1;
        self.method_cache.clear();
    }

    pub(crate) fn register_extension(
        &mut self,
        protocol: ObjId,
        type_id: ObjId,
        method: &str,
        implementation: Value,
    ) {
        let entry = self.extensions.entry((protocol, type_id)).or_default();
        match entry.iter_mut().find(|(name, _)| &**name == method) {
            Some(slot) => slot.1 = implementation,
            None => entry.push((Box::from(method), implementation)),
        }
        self.generation += 1;
        self.method_cache.clear();
    }

    fn lookup_implementation(
        &self,
        protocol: ObjId,
        type_id: ObjId,
        method: ObjId,
    ) -> Option<Value> {
        if let Some(value) = self.method_cache.get(&(protocol, type_id, method)) {
            return Some(*value);
        }
        let name = match self.heap.get(method) {
            Object::Symbol { name, .. } => name.as_str(),
            _ => return None,
        };
        if let Some(methods) = self.extensions.get(&(protocol, type_id)) {
            if let Some((_, value)) = methods.iter().find(|(n, _)| &**n == name) {
                return Some(*value);
            }
        }
        self.defaults.get(&(protocol, method)).copied()
    }

    /// Dispatch a user protocol method call.
    pub(crate) fn dispatch_method(
        &mut self,
        protocol: ObjId,
        method: Value,
        receiver: Value,
        args: &[Value],
    ) -> Result<Value> {
        let Value::Ref(method_id) = method else {
            return Err(Error::exception("protocol", "method name must be a symbol"));
        };
        let type_id = self.type_of(receiver);
        let implementation = self.lookup_implementation(protocol, type_id, method_id);
        let Some(implementation) = implementation else {
            let protocol_name = match self.heap.get(protocol) {
                Object::Protocol { name, .. } => name.to_string(),
                _ => "<protocol>".to_string(),
            };
            let method_name = match self.heap.get(method_id) {
                Object::Symbol { name, .. } => name.to_string(),
                _ => "<method>".to_string(),
            };
            return Err(Error::exception(
                "protocol",
                format!(
                    "no implementation of {protocol_name}/{method_name} for {}",
                    self.type_name(receiver)
                ),
            ));
        };
        self.method_cache
            .insert((protocol, type_id, method_id), implementation);
        let mut call_args = Vec::with_capacity(args.len() + 1);
        call_args.push(receiver);
        call_args.extend_from_slice(args);
        self.call_value(implementation, &call_args)
    }

    /// Look up an extension for a built-in protocol method, if one is defined.
    ///
    /// Built-in types are closed: their operations use the fast path and never
    /// consult the extension table. User types (P10) dispatch here.
    pub(crate) fn extension_for(
        &self,
        protocol_name: &str,
        method: &str,
        receiver: Value,
    ) -> Option<Value> {
        if self.extensions.is_empty() || self.is_builtin_type(receiver) {
            return None;
        }
        let protocol = self.builtin_protocol(protocol_name)?;
        let type_id = self.type_of(receiver);
        let methods = self.extensions.get(&(protocol, type_id))?;
        methods
            .iter()
            .find(|(name, _)| &**name == method)
            .map(|(_, value)| *value)
    }

    /// Try a built-in protocol extension for `(receiver, args...)`.
    pub(crate) fn try_extension(
        &mut self,
        protocol_name: &str,
        method: &str,
        receiver: Value,
        args: &[Value],
    ) -> Result<Option<Value>> {
        let Some(implementation) = self.extension_for(protocol_name, method, receiver) else {
            return Ok(None);
        };
        let mut call_args = Vec::with_capacity(args.len() + 1);
        call_args.push(receiver);
        call_args.extend_from_slice(args);
        Ok(Some(self.call_value(implementation, &call_args)?))
    }
}

/// Resolve a value or symbol to a `Protocol`.
pub(crate) fn resolve_protocol_value(vm: &Vm, value: Value) -> Result<ObjId> {
    match value {
        Value::Ref(id) => match vm.heap.get(id) {
            Object::Protocol { .. } => Ok(id),
            Object::Symbol { name, .. } => {
                let var = vm.resolve_var(name).ok_or_else(|| {
                    Error::exception("protocol", format!("unbound protocol: {name}"))
                })?;
                match vm.var_value(var) {
                    Value::Ref(id) if matches!(vm.heap.get(id), Object::Protocol { .. }) => Ok(id),
                    _ => Err(Error::exception(
                        "protocol",
                        format!("not a protocol: {name}"),
                    )),
                }
            }
            _ => Err(Error::exception("protocol", "expected a Protocol")),
        },
        _ => Err(Error::exception("protocol", "expected a Protocol")),
    }
}

pub(crate) fn native_defprotocol(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    let Some(name_value) = args.first().copied() else {
        return Err(Error::exception("syntax", "defprotocol expects a name"));
    };
    let name = vm
        .unqualified_symbol_name(name_value)
        .map(str::to_string)
        .ok_or_else(|| {
            Error::exception("syntax", "defprotocol name must be an unqualified symbol")
        })?;
    let mut method_names: Vec<String> = Vec::new();
    let mut defaults: Vec<(String, Value)> = Vec::new();
    for clause in &args[1..] {
        let items = vm
            .list_to_vec(*clause)
            .ok_or_else(|| Error::exception("syntax", "protocol method must be a list"))?;
        if items.len() < 2 {
            return Err(Error::exception(
                "syntax",
                "protocol method needs a name and a parameter vector",
            ));
        }
        let method_name = vm
            .unqualified_symbol_name(items[0])
            .map(str::to_string)
            .ok_or_else(|| {
                Error::exception(
                    "syntax",
                    "protocol method name must be an unqualified symbol",
                )
            })?;
        method_names.push(method_name.clone());
        if items.len() > 2 {
            let mut fn_items = Vec::with_capacity(items.len());
            fn_items.push(vm.alloc_symbol("fn"));
            fn_items.push(items[1]);
            fn_items.extend_from_slice(&items[2..]);
            defaults.push((method_name, build_list(vm, &fn_items)));
        }
    }
    let methods: Vec<Box<str>> = method_names
        .iter()
        .map(|name| Box::from(name.as_str()))
        .collect();
    let protocol_value = vm.alloc_protocol(&name, methods);
    vm.push_root(protocol_value);
    let Value::Ref(protocol_id) = protocol_value else {
        unreachable!("alloc_protocol returns a Ref")
    };
    let protocol_var = vm.ensure_var(vm.current_namespace, &name);
    vm.set_var_value(protocol_var, protocol_value);
    for method_name in &method_names {
        let method_value = vm.alloc_method(protocol_id, method_name);
        vm.push_root(method_value);
        let var = vm.ensure_var(vm.current_namespace, method_name);
        vm.set_var_value(var, method_value);
        vm.pop_root();
    }
    vm.pop_root();
    if defaults.is_empty() {
        return Ok(Value::NIL);
    }
    let mut items = Vec::with_capacity(defaults.len() + 1);
    items.push(vm.alloc_symbol("do"));
    for (method_name, fn_form) in defaults {
        let protocol_symbol = vm.alloc_symbol(&name);
        let method_symbol = vm.alloc_symbol(&method_name);
        let protocol_quote = build_call(vm, "quote", &[protocol_symbol]);
        let method_quote = build_call(vm, "quote", &[method_symbol]);
        items.push(build_call(
            vm,
            "register-default",
            &[protocol_quote, method_quote, fn_form],
        ));
    }
    Ok(build_list(vm, &items))
}

pub(crate) fn native_extend_type(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() < 3 {
        return Err(Error::exception(
            "syntax",
            "extend-type expects a type, a protocol, and method clauses",
        ));
    }
    let type_expr = args[0];
    let protocol_expr = args[1];
    let mut items = vec![vm.alloc_symbol("do")];
    for clause in &args[2..] {
        let clause_items = vm
            .list_to_vec(*clause)
            .ok_or_else(|| Error::exception("syntax", "extend-type method must be a list"))?;
        if clause_items.len() < 2 {
            return Err(Error::exception(
                "syntax",
                "extend-type method needs a name and a parameter vector",
            ));
        }
        let method_quote = build_call(vm, "quote", &[clause_items[0]]);
        let mut fn_items = Vec::with_capacity(clause_items.len());
        fn_items.push(vm.alloc_symbol("fn"));
        fn_items.push(clause_items[1]);
        fn_items.extend_from_slice(&clause_items[2..]);
        let fn_form = build_list(vm, &fn_items);
        items.push(build_call(
            vm,
            "extend*",
            &[type_expr, protocol_expr, method_quote, fn_form],
        ));
    }
    Ok(build_list(vm, &items))
}

pub(crate) fn native_extend_star(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 4 {
        return Err(arity_error(4, args.len()));
    }
    let type_id = crate::types::resolve_type_value(vm, args[0])?;
    let protocol = resolve_protocol_value(vm, args[1])?;
    let method_name = vm
        .unqualified_symbol_name(args[2])
        .map(str::to_string)
        .ok_or_else(|| Error::exception("syntax", "method name must be an unqualified symbol"))?;
    vm.register_extension(protocol, type_id, &method_name, args[3]);
    Ok(Value::NIL)
}

pub(crate) fn native_register_default(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 3 {
        return Err(arity_error(3, args.len()));
    }
    let protocol = resolve_protocol_value(vm, args[0])?;
    let Value::Ref(method) = args[1] else {
        return Err(Error::exception("syntax", "method name must be a symbol"));
    };
    if !matches!(vm.heap.get(method), Object::Symbol { .. }) {
        return Err(Error::exception("syntax", "method name must be a symbol"));
    }
    vm.register_default(protocol, method, args[2]);
    Ok(Value::NIL)
}

pub(crate) fn native_protocol_p(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 1 {
        return Err(arity_error(1, args.len()));
    }
    Ok(Value::bool(matches!(
        args[0],
        Value::Ref(id) if matches!(vm.heap.get(id), Object::Protocol { .. })
    )))
}
