//! Type descriptors and fixed-slot records (P10, `PLAN.md` §6).
//!
//! A type descriptor has a name, a single parent, a fixed field list (parent
//! fields followed by the child's own), user metadata, and a `builtin` flag.
//! Records are instances of a user descriptor. Invoking a descriptor delegates
//! to `Type/new`: scalar/sequential conversion for built-ins, record
//! construction for user types.

use crate::error::{Error, Result};
use crate::heap::Object;
use crate::value::{ObjId, Value};
use crate::vm::{arity_error, truthy, Vm};

impl Vm {
    pub(crate) fn alloc_type(
        &mut self,
        name: &str,
        id: u32,
        parent: Option<ObjId>,
        fields: Vec<Box<str>>,
        builtin: bool,
    ) -> Value {
        let obj = self.alloc_object(Object::Type {
            name: name.into(),
            id,
            parent,
            fields,
            meta: Value::NIL,
            builtin,
        });
        Value::object(obj)
    }

    pub(crate) fn install_builtin_types(&mut self) {
        const NAMES: &[&str] = &[
            "Nil",
            "Boolean",
            "Int",
            "UInt",
            "Float",
            "Char",
            "String",
            "Symbol",
            "Keyword",
            "Cons",
            "Vector",
            "Tuple",
            "VectorSlice",
            "StringSlice",
            "Map",
            "Struct",
            "Buffer",
            "Function",
            "Native",
            "Reference",
            "Iterator",
            "Type",
            "Protocol",
            "Method",
            "Namespace",
            "Var",
            "Exception",
            "Record",
            "Foreign",
        ];
        for (id, name) in NAMES.iter().enumerate() {
            let value = self.alloc_type(name, id as u32, None, Vec::new(), true);
            self.push_root(value);
            let var = self.ensure_var(self.core_namespace, name);
            self.set_var_value(var, value);
            self.pop_root();
            if let Value::Ref(obj) = value {
                self.types.insert(Box::from(*name), obj);
            }
        }
    }

    /// The type descriptor of a value.
    pub fn type_of(&self, value: Value) -> ObjId {
        let name = match value {
            Value::Nil => "Nil",
            Value::Bool(_) => "Boolean",
            Value::Int(_) => "Int",
            Value::UInt(_) => "UInt",
            Value::Float(_) => "Float",
            Value::Char(_) => "Char",
            Value::Ref(id) => match self.heap.get(id) {
                Object::Record { descriptor, .. } => return *descriptor,
                other => other.kind(),
            },
        };
        self.types[name]
    }

    /// The built-in type descriptor named `name`, if any.
    pub fn builtin_type(&self, name: &str) -> Option<ObjId> {
        self.types.get(name).copied()
    }

    /// Whether `value` satisfies the type descriptor `type_value` (identity,
    /// walking the single-parent chain).
    pub fn isa_type(&self, value: Value, type_value: Value) -> bool {
        let Value::Ref(target) = type_value else {
            return false;
        };
        let mut current = Some(self.type_of(value));
        while let Some(id) = current {
            if id == target {
                return true;
            }
            current = match self.heap.get(id) {
                Object::Type { parent, .. } => *parent,
                _ => None,
            };
        }
        false
    }

    /// Whether a value's type descriptor is a built-in type. Built-in types use
    /// the runtime fast paths and are closed to built-in-protocol overrides.
    pub(crate) fn is_builtin_type(&self, value: Value) -> bool {
        match self.heap.get(self.type_of(value)) {
            Object::Type { builtin, .. } => *builtin,
            _ => true,
        }
    }

    /// The field names of a type descriptor.
    pub(crate) fn type_fields(&self, type_id: ObjId) -> Vec<Box<str>> {
        match self.heap.get(type_id) {
            Object::Type { fields, .. } => fields.clone(),
            _ => Vec::new(),
        }
    }

    /// The index of a record field by keyword or symbol name.
    pub(crate) fn record_field_index(&self, descriptor: ObjId, key: Value) -> Option<usize> {
        let name = match key {
            Value::Ref(id) => match self.heap.get(id) {
                Object::Keyword(name) | Object::Symbol(name) => &**name,
                _ => return None,
            },
            _ => return None,
        };
        match self.heap.get(descriptor) {
            Object::Type { fields, .. } => fields.iter().position(|field| &**field == name),
            _ => None,
        }
    }

    /// Define a user type descriptor, appending its fields after the parent's.
    pub(crate) fn define_type(
        &mut self,
        name: &str,
        parent: Option<ObjId>,
        own_fields: Vec<Box<str>>,
    ) -> Result<ObjId> {
        let mut fields = match parent {
            Some(parent) => match self.heap.get(parent) {
                Object::Type {
                    fields,
                    builtin: false,
                    ..
                } => fields.clone(),
                Object::Type { builtin: true, .. } => {
                    return Err(Error::exception(
                        "type",
                        "parent must be a user-defined type",
                    ))
                }
                _ => return Err(Error::exception("type", "parent must be a Type")),
            },
            None => Vec::new(),
        };
        for field in own_fields {
            if fields.iter().any(|existing| **existing == *field) {
                return Err(Error::exception(
                    "type",
                    format!("duplicate field: {field}"),
                ));
            }
            fields.push(field);
        }
        let id = self.next_type_id;
        self.next_type_id += 1;
        let value = self.alloc_type(name, id, parent, fields, false);
        self.generation += 1;
        self.method_cache.clear();
        let Value::Ref(obj) = value else {
            unreachable!("alloc_type returns a Ref")
        };
        Ok(obj)
    }

    /// `Type/new`: construct a record or convert a scalar/sequential value.
    pub(crate) fn type_new(&mut self, type_id: ObjId, arg: Value) -> Result<Value> {
        let (name, builtin) = match self.heap.get(type_id) {
            Object::Type { name, builtin, .. } => (name.to_string(), *builtin),
            _ => return Err(Error::exception("type", "expected a Type")),
        };
        if !builtin {
            return self.construct_record(type_id, arg);
        }
        match name.as_str() {
            "Int" => convert_int(self, arg),
            "UInt" => convert_uint(self, arg),
            "Float" => convert_float(self, arg),
            "String" => Ok(self.alloc_string(self.string_form(arg))),
            "Char" => convert_char(self, arg),
            "Boolean" => Ok(Value::bool(truthy(arg))),
            "Vector" => {
                let items = self.sequence_items(arg).ok_or_else(|| {
                    Error::exception(
                        "type",
                        format!("cannot convert a {} to a Vector", self.type_name(arg)),
                    )
                })?;
                Ok(self.alloc_vector(items))
            }
            "Tuple" => {
                let items = self.sequence_items(arg).ok_or_else(|| {
                    Error::exception(
                        "type",
                        format!("cannot convert a {} to a Tuple", self.type_name(arg)),
                    )
                })?;
                Ok(self.alloc_tuple(items))
            }
            "Map" => self.convert_map(arg),
            "Struct" => self.convert_struct(arg),
            "Buffer" => convert_buffer(self, arg),
            "Symbol" => convert_named(self, arg, false),
            "Keyword" => convert_named(self, arg, true),
            "Exception" => Ok(self.alloc_exception(arg)),
            _ => Err(Error::exception(
                "type",
                format!("cannot construct a {name}"),
            )),
        }
    }

    /// Convert an associative value to a mutable `Map`, validating keys.
    fn convert_map(&mut self, arg: Value) -> Result<Value> {
        let entries = self.associative_entries(arg, "Map")?;
        self.build_map(entries)
    }

    /// Convert an associative value to an immutable `Struct`, validating keys.
    fn convert_struct(&mut self, arg: Value) -> Result<Value> {
        let entries = self.associative_entries(arg, "Struct")?;
        self.build_struct(entries)
    }

    /// The `(key, value)` entries of a map-like value.
    fn associative_entries(&mut self, arg: Value, what: &str) -> Result<Vec<(Value, Value)>> {
        match arg {
            Value::Nil => Ok(Vec::new()),
            Value::Ref(id) => {
                enum Source {
                    Entries(Vec<(Value, Value)>),
                    Record(ObjId, Vec<Value>),
                }
                let source = match self.heap.get(id) {
                    Object::Map(map) | Object::Struct(map) => Source::Entries(map.live_entries()),
                    Object::Record { descriptor, fields } => {
                        Source::Record(*descriptor, fields.clone())
                    }
                    _ => {
                        return Err(Error::exception(
                            "type",
                            format!("cannot convert a {} to a {what}", self.type_name(arg)),
                        ))
                    }
                };
                match source {
                    Source::Entries(entries) => Ok(entries),
                    Source::Record(descriptor, fields) => {
                        let names = self.type_fields(descriptor);
                        let mut entries = Vec::with_capacity(fields.len());
                        for (name, value) in names.iter().zip(fields) {
                            let key = self.alloc_keyword(name);
                            entries.push((key, value));
                        }
                        Ok(entries)
                    }
                }
            }
            _ => Err(Error::exception(
                "type",
                format!("cannot convert a {} to a {what}", self.type_name(arg)),
            )),
        }
    }

    fn construct_record(&mut self, type_id: ObjId, arg: Value) -> Result<Value> {
        let Value::Ref(id) = arg else {
            return Err(Error::exception(
                "type",
                format!("cannot construct a record from a {}", self.type_name(arg)),
            ));
        };
        match self.heap.get(id) {
            Object::Record { descriptor, .. } => {
                return if *descriptor == type_id {
                    Ok(arg)
                } else {
                    Err(Error::exception(
                        "type",
                        "record is an instance of a different descriptor",
                    ))
                };
            }
            Object::Map(_) | Object::Struct(_) => {}
            _ => {
                return Err(Error::exception(
                    "type",
                    format!("cannot construct a record from a {}", self.type_name(arg)),
                ))
            }
        }
        let fields = self.type_fields(type_id);
        let mut values = Vec::with_capacity(fields.len());
        for field in &fields {
            let key = self.alloc_keyword(field);
            values.push(self.collection_get(arg, key)?);
        }
        let record = self.alloc_object(Object::Record {
            descriptor: type_id,
            fields: values,
        });
        Ok(Value::object(record))
    }
}

fn convert_int(vm: &mut Vm, arg: Value) -> Result<Value> {
    match arg {
        Value::Int(i) => Ok(Value::int(i)),
        Value::UInt(u) => Ok(Value::int(u as i64)),
        Value::Float(f) => Ok(Value::int(f as i64)),
        Value::Char(c) => Ok(Value::int(c as i64)),
        Value::Bool(b) => Ok(Value::int(b as i64)),
        Value::Ref(id) => {
            match vm.heap.get(id) {
                Object::String(text) => text.trim().parse::<i64>().map(Value::int).map_err(|_| {
                    Error::exception("cast", format!("cannot convert {text:?} to Int"))
                }),
                _ => Err(Error::exception(
                    "cast",
                    format!("cannot convert a {} to Int", vm.type_name(arg)),
                )),
            }
        }
        _ => Err(Error::exception(
            "cast",
            format!("cannot convert a {} to Int", vm.type_name(arg)),
        )),
    }
}

fn convert_uint(vm: &mut Vm, arg: Value) -> Result<Value> {
    match arg {
        Value::UInt(u) => Ok(Value::uint(u)),
        Value::Int(i) if i >= 0 => Ok(Value::uint(i as u64)),
        Value::Float(f) if f >= 0.0 => Ok(Value::uint(f as u64)),
        Value::Char(c) => Ok(Value::uint(c as u64)),
        Value::Bool(b) => Ok(Value::uint(b as u64)),
        Value::Ref(id) => {
            match vm.heap.get(id) {
                Object::String(text) => text.trim().parse::<u64>().map(Value::uint).map_err(|_| {
                    Error::exception("cast", format!("cannot convert {text:?} to UInt"))
                }),
                _ => Err(Error::exception(
                    "cast",
                    format!("cannot convert a {} to UInt", vm.type_name(arg)),
                )),
            }
        }
        _ => Err(Error::exception(
            "cast",
            format!("cannot convert a {} to UInt", vm.type_name(arg)),
        )),
    }
}

fn convert_float(vm: &mut Vm, arg: Value) -> Result<Value> {
    match arg {
        Value::Float(f) => Ok(Value::float(f)),
        Value::Int(i) => Ok(Value::float(i as f64)),
        Value::UInt(u) => Ok(Value::float(u as f64)),
        Value::Ref(id) => match vm.heap.get(id) {
            Object::String(text) => {
                text.trim().parse::<f64>().map(Value::float).map_err(|_| {
                    Error::exception("cast", format!("cannot convert {text:?} to Float"))
                })
            }
            _ => Err(Error::exception(
                "cast",
                format!("cannot convert a {} to Float", vm.type_name(arg)),
            )),
        },
        _ => Err(Error::exception(
            "cast",
            format!("cannot convert a {} to Float", vm.type_name(arg)),
        )),
    }
}

fn convert_char(vm: &mut Vm, arg: Value) -> Result<Value> {
    match arg {
        Value::Char(c) => Ok(Value::char(c)),
        Value::Int(i) => u32::try_from(i)
            .ok()
            .and_then(char::from_u32)
            .map(Value::char)
            .ok_or_else(|| Error::exception("cast", format!("{i} is not a valid Char"))),
        Value::Ref(id) => match vm.heap.get(id) {
            Object::String(text) => {
                let mut chars = text.chars();
                match (chars.next(), chars.next()) {
                    (Some(c), None) => Ok(Value::char(c)),
                    _ => Err(Error::exception(
                        "cast",
                        format!("cannot convert {text:?} to a Char"),
                    )),
                }
            }
            _ => Err(Error::exception(
                "cast",
                format!("cannot convert a {} to Char", vm.type_name(arg)),
            )),
        },
        _ => Err(Error::exception(
            "cast",
            format!("cannot convert a {} to Char", vm.type_name(arg)),
        )),
    }
}

fn convert_buffer(vm: &mut Vm, arg: Value) -> Result<Value> {
    let Value::Ref(id) = arg else {
        return Err(Error::exception(
            "cast",
            format!("cannot convert a {} to a Buffer", vm.type_name(arg)),
        ));
    };
    let bytes = match vm.heap.get(id) {
        Object::Buffer(bytes) => bytes.clone(),
        Object::String(text) => text.as_bytes().to_vec(),
        Object::Vector(items) => {
            let mut bytes = Vec::with_capacity(items.len());
            for item in items {
                match item {
                    Value::Int(i) if (0..=255).contains(i) => bytes.push(*i as u8),
                    _ => {
                        return Err(Error::exception(
                            "cast",
                            "buffer elements must be integers in 0..255",
                        ))
                    }
                }
            }
            bytes
        }
        _ => {
            return Err(Error::exception(
                "cast",
                format!("cannot convert a {} to a Buffer", vm.type_name(arg)),
            ))
        }
    };
    Ok(vm.alloc_buffer(bytes))
}

fn convert_named(vm: &mut Vm, arg: Value, keyword: bool) -> Result<Value> {
    let Value::Ref(id) = arg else {
        return Err(Error::exception(
            "cast",
            format!(
                "cannot convert a {} to a {}",
                vm.type_name(arg),
                if keyword { "Keyword" } else { "Symbol" }
            ),
        ));
    };
    let name = match vm.heap.get(id) {
        Object::String(name) | Object::Symbol(name) | Object::Keyword(name) => name.to_string(),
        _ => {
            return Err(Error::exception(
                "cast",
                format!(
                    "cannot convert a {} to a {}",
                    vm.type_name(arg),
                    if keyword { "Keyword" } else { "Symbol" }
                ),
            ))
        }
    };
    Ok(if keyword {
        vm.alloc_keyword(&name)
    } else {
        vm.alloc_symbol(&name)
    })
}

/// Resolve a value or symbol to a `Type` descriptor.
pub(crate) fn resolve_type_value(vm: &Vm, value: Value) -> Result<ObjId> {
    match value {
        Value::Ref(id) => match vm.heap.get(id) {
            Object::Type { .. } => Ok(id),
            Object::Symbol(name) => {
                let var = vm
                    .resolve_var(name)
                    .ok_or_else(|| Error::exception("type", format!("unbound type: {name}")))?;
                match vm.var_value(var) {
                    Value::Ref(id) if matches!(vm.heap.get(id), Object::Type { .. }) => Ok(id),
                    _ => Err(Error::exception("type", format!("not a type: {name}"))),
                }
            }
            _ => Err(Error::exception("type", "expected a Type")),
        },
        _ => Err(Error::exception("type", "expected a Type")),
    }
}

pub(crate) fn native_isa(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 2 {
        return Err(arity_error(2, args.len()));
    }
    Ok(Value::bool(vm.isa_type(args[0], args[1])))
}

pub(crate) fn native_type(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 1 {
        return Err(arity_error(1, args.len()));
    }
    Ok(Value::object(vm.type_of(args[0])))
}

pub(crate) fn native_type_p(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 1 {
        return Err(arity_error(1, args.len()));
    }
    Ok(Value::bool(matches!(
        args[0],
        Value::Ref(id) if matches!(vm.heap.get(id), Object::Type { .. })
    )))
}

pub(crate) fn native_record_p(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 1 {
        return Err(arity_error(1, args.len()));
    }
    Ok(Value::bool(matches!(
        args[0],
        Value::Ref(id) if matches!(vm.heap.get(id), Object::Record { .. })
    )))
}

pub(crate) fn native_type_name(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 1 {
        return Err(arity_error(1, args.len()));
    }
    let type_id = resolve_type_value(vm, args[0])?;
    let name = match vm.heap.get(type_id) {
        Object::Type { name, .. } => name.to_string(),
        _ => return Err(Error::exception("type", "expected a Type")),
    };
    Ok(vm.alloc_symbol(&name))
}

pub(crate) fn native_deftype(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    // (deftype Name [fields...]) or (deftype Name Parent [fields...])
    if args.len() < 2 || args.len() > 3 {
        return Err(Error::exception(
            "syntax",
            "deftype expects a name, an optional parent, and a field vector",
        ));
    }
    let name = vm
        .symbol_name(args[0])
        .map(str::to_string)
        .ok_or_else(|| Error::exception("syntax", "deftype name must be a symbol"))?;
    let (parent, fields_value) = if args.len() == 3 {
        (Some(resolve_type_value(vm, args[1])?), args[2])
    } else {
        (None, args[1])
    };
    let fields = match fields_value {
        Value::Nil => Vec::new(),
        Value::Ref(id) => vm
            .vector_items(id)
            .ok_or_else(|| Error::exception("syntax", "deftype fields must be a vector"))?,
        _ => {
            return Err(Error::exception(
                "syntax",
                "deftype fields must be a vector",
            ))
        }
    };
    let mut own_fields = Vec::with_capacity(fields.len());
    for field in fields {
        let field = vm
            .symbol_name(field)
            .map(Box::<str>::from)
            .ok_or_else(|| Error::exception("syntax", "deftype fields must be symbols"))?;
        own_fields.push(field);
    }
    let type_id = vm.define_type(&name, parent, own_fields)?;
    let value = Value::object(type_id);
    vm.push_root(value);
    let var = vm.ensure_var(vm.current_namespace, &name);
    vm.set_var_value(var, value);
    vm.pop_root();
    Ok(value)
}

pub(crate) fn native_set_type_meta(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 2 {
        return Err(arity_error(2, args.len()));
    }
    let type_id = resolve_type_value(vm, args[0])?;
    if let Object::Type { meta, .. } = vm.obj_mut(type_id) {
        *meta = args[1];
    }
    vm.generation += 1;
    vm.method_cache.clear();
    Ok(args[1])
}

pub(crate) fn native_type_meta(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 1 {
        return Err(arity_error(1, args.len()));
    }
    let type_id = resolve_type_value(vm, args[0])?;
    Ok(match vm.obj(type_id) {
        Object::Type { meta, .. } => *meta,
        _ => Value::NIL,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vm::Vm;

    fn eval(source: &str) -> Result<Value> {
        Vm::new().eval_str(source)
    }

    fn eval_repr(source: &str) -> String {
        let mut vm = Vm::new();
        let value = vm
            .eval_str(source)
            .unwrap_or_else(|err| panic!("failed to evaluate {source:?}: {err}"));
        vm.repr(value)
    }

    #[test]
    fn records_construct_from_map_like_values() {
        assert_eq!(
            eval_repr("(do (deftype Point [x y]) (Point {:x 1 :y 2}))"),
            "#<Point :x 1 :y 2>"
        );
        // Missing fields default to nil.
        assert_eq!(
            eval_repr("(do (deftype Point [x y]) (get (Point {:x 1}) :y))"),
            "nil"
        );
    }

    #[test]
    fn records_construct_from_exact_instances() {
        let source = "(do (deftype P [x]) (let [p (P {:x 1})] (= p (P p))))";
        assert_eq!(eval_repr(source), "true");
        let source = "(do (deftype P [x]) (deftype Q [x]) (Q (P {:x 1})))";
        assert_eq!(eval(source).unwrap_err().kind(), "type");
    }

    #[test]
    fn inheritance_appends_fields() {
        assert_eq!(
            eval_repr(
                "(do (deftype Point [x y]) (deftype Point3 Point [z]) (Point3 {:x 1 :y 2 :z 3}))"
            ),
            "#<Point3 :x 1 :y 2 :z 3>"
        );
        assert_eq!(
            eval_repr("(do (deftype Point [x y]) (deftype Point3 Point [z]) (isa? (Point3 {:x 1 :y 2 :z 3}) Point))"),
            "true"
        );
    }

    #[test]
    fn duplicate_fields_and_bad_parents_are_rejected() {
        assert_eq!(
            eval("(do (deftype Point [x y]) (deftype Bad Point [x]))")
                .unwrap_err()
                .kind(),
            "type"
        );
        assert_eq!(eval("(do (deftype Bad [x x]))").unwrap_err().kind(), "type");
        assert_eq!(
            eval("(do (deftype Bad Int [x]))").unwrap_err().kind(),
            "type"
        );
    }

    #[test]
    fn isa_reflects_descriptor_identity() {
        assert_eq!(
            eval_repr("(do (deftype P [x]) (isa? (P {:x 1}) P))"),
            "true"
        );
        assert_eq!(
            eval_repr("(do (deftype P [x]) (isa? (P {:x 1}) Int))"),
            "false"
        );
    }

    #[test]
    fn type_invocation_converts_scalars_and_sequentials() {
        assert_eq!(eval_repr("(Int 3.9)"), "3");
        assert_eq!(eval_repr("(Float 3)"), "3.0");
        assert_eq!(eval_repr("(String 5)"), "\"5\"");
        assert_eq!(eval_repr("(Char 97)"), "#\\a");
        assert_eq!(eval_repr("(Vector '(1 2 3))"), "@[1 2 3]");
        assert_eq!(eval_repr("(len (Buffer \"ab\"))"), "2");
    }

    #[test]
    fn unsupported_conversions_raise() {
        assert_eq!(eval("(Int :foo)").unwrap_err().kind(), "cast");
        assert_eq!(eval("(Char 1.5)").unwrap_err().kind(), "cast");
    }

    #[test]
    fn user_types_dispatch_through_protocols() {
        let source =
            "(do (deftype P [x]) (extend-type P Showable (repr [self] \"P!\")) (repr (P {:x 1})))";
        assert_eq!(eval_repr(source), "\"P!\"");
        let source = "(do (deftype P [x]) (extend-type P Sized (len [self] 99)) (len (P {:x 1})))";
        assert_eq!(eval_repr(source), "99");
    }

    #[test]
    fn protocol_redefinition_invalidates_cache() {
        let source = "(do (deftype P [x]) \
                      (extend-type P Showable (repr [self] \"A\")) \
                      (def before (repr (P {:x 1}))) \
                      (extend-type P Showable (repr [self] \"B\")) \
                      (list before (repr (P {:x 1}))))";
        assert_eq!(eval_repr(source), "(\"A\" \"B\")");
    }

    #[test]
    fn metadata_redefinition_invalidates_cache() {
        // Redefining metadata bumps the generation and clears the cache; a
        // subsequent protocol extension is observed immediately.
        let source = "(do (deftype P [x]) \
                      (extend-type P Showable (repr [self] \"A\")) \
                      (def before (repr (P {:x 1}))) \
                      (set-type-meta! P {:v 2}) \
                      (extend-type P Showable (repr [self] \"B\")) \
                      (list before (type-meta P) (repr (P {:x 1}))))";
        assert_eq!(eval_repr(source), "(\"A\" {:v 2} \"B\")");
    }

    #[test]
    fn record_fields_are_fixed() {
        assert_eq!(
            eval("(do (deftype P [x]) (put! (P {:x 1}) :y 2))")
                .unwrap_err()
                .kind(),
            "put"
        );
        assert_eq!(
            eval_repr("(do (deftype P [x]) (contains? (P {:x 1}) :x))"),
            "true"
        );
        assert_eq!(
            eval_repr("(do (deftype P [x]) (contains? (P {:x 1}) :y))"),
            "false"
        );
    }
}
