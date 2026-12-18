//! The Langsam reader: source text to values, per D5 and the readable subset
//! of D2/D4.
//!
//! The reader is byte-oriented. The input is always a valid `&str`, tokens are
//! delimited only by ASCII bytes, and every slice taken at a token or character
//! boundary is therefore valid UTF-8.

use std::collections::HashMap;

use crate::error::{Error, Result};
use crate::naming::parse_qualified;
use crate::value::Value;
use crate::vm::Vm;

/// Namespace context for `::` keyword resolution.
///
/// `PLAN.md`/D7 defer full namespaces to P5, so the reader carries just enough
/// state to resolve `::name` and `::alias/name`. The default current namespace
/// is `user` (the REPL namespace).
#[derive(Debug, Clone)]
pub struct ReadContext {
    /// The namespace used to resolve `::name`.
    pub current_namespace: String,
    /// Namespace aliases used to resolve `::alias/name`.
    pub aliases: HashMap<String, String>,
}

impl Default for ReadContext {
    fn default() -> Self {
        ReadContext {
            current_namespace: "user".to_string(),
            aliases: HashMap::new(),
        }
    }
}

/// A source-text reader bound to a VM (for allocating values) and a context.
pub struct Reader<'v, 's> {
    vm: &'v mut Vm,
    source: &'s [u8],
    pos: usize,
    context: ReadContext,
}

impl<'v, 's> Reader<'v, 's> {
    pub fn new(vm: &'v mut Vm, source: &'s str, context: ReadContext) -> Self {
        Reader {
            vm,
            source: source.as_bytes(),
            pos: 0,
            context,
        }
    }

    /// Read every form until end of input.
    pub fn read_all(&mut self) -> Result<Vec<Value>> {
        let mut forms = Vec::new();
        while let Some(form) = self.read_one()? {
            forms.push(form);
        }
        Ok(forms)
    }

    /// Read as many complete forms as possible, stopping at end of input or at
    /// the start of an incomplete trailing form (P13: the REPL evaluates by
    /// top-level form). Returns the forms and the byte offset of the unread
    /// remainder.
    pub fn read_prefix(&mut self) -> Result<(Vec<Value>, usize)> {
        let mut forms = Vec::new();
        loop {
            let start = self.pos;
            match self.read_one() {
                Ok(Some(form)) => forms.push(form),
                Ok(None) => return Ok((forms, self.pos)),
                Err(Error::Incomplete) => return Ok((forms, start)),
                Err(err) => return Err(err),
            }
        }
    }

    /// Read exactly one form, rejecting any trailing input.
    pub fn read_exactly_one(&mut self) -> Result<Value> {
        match self.read_one()? {
            Some(value) => {
                self.skip_trivia()?;
                if self.peek().is_some() {
                    return Err(read_error("unexpected trailing input after form"));
                }
                Ok(value)
            }
            None => Err(read_error("unexpected end of input")),
        }
    }

    /// Read one form, or `None` at end of input.
    pub fn read_one(&mut self) -> Result<Option<Value>> {
        self.skip_trivia()?;
        if self.peek().is_none() {
            return Ok(None);
        }
        Ok(Some(self.read_form()?))
    }

    // ------------------------------------------------------------------
    // Cursor
    // ------------------------------------------------------------------

    fn peek(&self) -> Option<u8> {
        self.source.get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<u8> {
        self.source.get(self.pos + offset).copied()
    }

    fn next_byte(&mut self) -> Option<u8> {
        let byte = self.peek();
        if byte.is_some() {
            self.pos += 1;
        }
        byte
    }

    fn slice(&self, start: usize, end: usize) -> &'s str {
        let source: &'s [u8] = self.source;
        std::str::from_utf8(&source[start..end]).expect("reader slices at UTF-8 boundaries")
    }

    fn skip_trivia(&mut self) -> Result<()> {
        loop {
            match self.peek() {
                Some(byte) if byte <= 0x20 => self.pos += 1,
                Some(b';') => {
                    while let Some(byte) = self.next_byte() {
                        if byte == b'\n' {
                            break;
                        }
                    }
                }
                Some(b'#') if self.pos == 0 && self.peek_at(1) == Some(b'!') => {
                    while let Some(byte) = self.next_byte() {
                        if byte == b'\n' {
                            break;
                        }
                    }
                }
                _ => return Ok(()),
            }
        }
    }

    /// Consume a run of non-delimiter bytes and return it.
    fn read_token(&mut self) -> &'s str {
        let start = self.pos;
        while let Some(byte) = self.peek() {
            if is_delimiter(byte) {
                break;
            }
            self.pos += 1;
        }
        self.slice(start, self.pos)
    }

    // ------------------------------------------------------------------
    // Forms
    // ------------------------------------------------------------------

    fn read_form(&mut self) -> Result<Value> {
        let byte = self.peek().expect("read_form called at end of input");
        match byte {
            b'(' => self.read_list(),
            b'[' => self.read_vector(false),
            b'{' => self.read_map(false),
            b'"' => self.read_string_literal(),
            b'\'' => self.read_wrapped("quote"),
            b'`' => self.read_wrapped("quasiquote"),
            b',' => self.read_unquote(),
            b'@' if self.peek_at(1) == Some(b'[') => {
                self.pos += 1;
                self.read_vector(true)
            }
            b'@' if self.peek_at(1) == Some(b'{') => {
                self.pos += 1;
                self.read_map(true)
            }
            b'@' => self.read_wrapped("deref"),
            b'#' if self.peek_at(1) == Some(b'\\') => self.read_char(),
            b':' => self.read_keyword(),
            b')' | b']' | b'}' => Err(read_error(format!("unexpected '{}'", byte as char))),
            _ => self.read_atom(),
        }
    }

    /// Read a form wrapped by a reader macro: `'x` => `(quote x)`.
    fn read_wrapped(&mut self, name: &str) -> Result<Value> {
        self.pos += 1;
        let form = self.read_argument(name)?;
        let symbol = self.vm.alloc_symbol(name);
        Ok(self.list(vec![symbol, form]))
    }

    fn read_unquote(&mut self) -> Result<Value> {
        self.pos += 1;
        let name = if self.peek() == Some(b'@') {
            self.pos += 1;
            "unquote-splicing"
        } else {
            "unquote"
        };
        let form = self.read_argument(name)?;
        let symbol = self.vm.alloc_symbol(name);
        Ok(self.list(vec![symbol, form]))
    }

    fn read_argument(&mut self, name: &str) -> Result<Value> {
        self.skip_trivia()?;
        if self.peek().is_none() {
            return Err(read_error(format!("missing argument to {name}")));
        }
        self.read_form()
    }

    fn read_list(&mut self) -> Result<Value> {
        self.pos += 1; // '('
        let mut items: Vec<Value> = Vec::new();
        let mut tail: Option<Value> = None;
        loop {
            self.skip_trivia()?;
            match self.peek() {
                None => return Err(Error::Incomplete),
                Some(b')') => {
                    self.pos += 1;
                    break;
                }
                Some(b'.') if self.dot_marker_ahead() => {
                    if items.is_empty() {
                        return Err(read_error("dotted list requires an element before '.'"));
                    }
                    if tail.is_some() {
                        return Err(read_error("dotted list may have only one tail form"));
                    }
                    self.pos += 1; // '.'
                    self.skip_trivia()?;
                    if matches!(self.peek(), None | Some(b')')) {
                        return Err(read_error("dotted list requires a tail form after '.'"));
                    }
                    tail = Some(self.read_form()?);
                    self.skip_trivia()?;
                    match self.peek() {
                        Some(b')') => {
                            self.pos += 1;
                            break;
                        }
                        None => return Err(Error::Incomplete),
                        _ => return Err(read_error("dotted list may have only one tail form")),
                    }
                }
                _ => {
                    if tail.is_some() {
                        return Err(read_error("dotted list may have only one tail form"));
                    }
                    items.push(self.read_form()?);
                }
            }
        }
        let mut result = tail.unwrap_or(Value::NIL);
        for item in items.into_iter().rev() {
            result = self.vm.alloc_cons(item, result);
        }
        Ok(result)
    }

    /// Whether the `.` at the cursor is the dotted-list marker (a standalone
    /// `.` followed by a delimiter), rather than the start of a symbol.
    fn dot_marker_ahead(&self) -> bool {
        debug_assert_eq!(self.peek(), Some(b'.'));
        match self.peek_at(1) {
            None => true,
            Some(byte) => is_delimiter(byte),
        }
    }

    fn read_vector(&mut self, mutable: bool) -> Result<Value> {
        self.pos += 1; // '['
        let mut items = Vec::new();
        loop {
            self.skip_trivia()?;
            match self.peek() {
                None => return Err(Error::Incomplete),
                Some(b']') => {
                    self.pos += 1;
                    break;
                }
                _ => items.push(self.read_form()?),
            }
        }
        Ok(if mutable {
            self.vm.alloc_vector(items)
        } else {
            self.vm.alloc_tuple(items)
        })
    }

    fn read_map(&mut self, mutable: bool) -> Result<Value> {
        self.pos += 1; // '{'
        let mut items = Vec::new();
        loop {
            self.skip_trivia()?;
            match self.peek() {
                None => return Err(Error::Incomplete),
                Some(b'}') => {
                    self.pos += 1;
                    break;
                }
                _ => items.push(self.read_form()?),
            }
        }
        if items.len() % 2 != 0 {
            return Err(read_error("map literal with odd number of elements"));
        }
        let mut entries = Vec::with_capacity(items.len() / 2);
        let mut iter = items.into_iter();
        while let (Some(key), Some(value)) = (iter.next(), iter.next()) {
            entries.push((key, value));
        }
        Ok(if mutable {
            self.vm.alloc_map(entries)
        } else {
            self.vm.alloc_struct(entries)
        })
    }

    fn read_string_literal(&mut self) -> Result<Value> {
        self.pos += 1; // '"'
        let mut out = String::new();
        loop {
            match self.next_byte() {
                None => return Err(Error::Incomplete),
                Some(b'"') => break,
                Some(b'\\') => self.read_escape(&mut out)?,
                Some(byte) if byte < 0x80 => out.push(byte as char),
                Some(byte) => {
                    let start = self.pos - 1;
                    let len = utf8_char_len(byte);
                    if start + len > self.source.len() {
                        return Err(Error::Incomplete);
                    }
                    self.pos = start + len;
                    out.push_str(self.slice(start, self.pos));
                }
            }
        }
        Ok(self.vm.alloc_string(out))
    }

    fn read_escape(&mut self, out: &mut String) -> Result<()> {
        let escape = self.next_byte().ok_or(Error::Incomplete)?;
        match escape {
            b'a' => out.push('\u{7}'),
            b'b' => out.push('\u{8}'),
            b'f' => out.push('\u{c}'),
            b'n' => out.push('\n'),
            b'r' => out.push('\r'),
            b't' => out.push('\t'),
            b'v' => out.push('\u{b}'),
            b'"' => out.push('"'),
            b'\\' => out.push('\\'),
            b'x' => {
                let hi = self.next_byte().ok_or(Error::Incomplete)?;
                let lo = self.next_byte().ok_or(Error::Incomplete)?;
                let hi = hex_digit(hi)
                    .ok_or_else(|| read_error("invalid hexadecimal character escape"))?;
                let lo = hex_digit(lo)
                    .ok_or_else(|| read_error("invalid hexadecimal character escape"))?;
                out.push(char::from((hi << 4) | lo));
            }
            b'u' => {
                if self.next_byte() != Some(b'{') {
                    return Err(read_error("invalid unicode escape (expected \\u{...})"));
                }
                let start = self.pos;
                while let Some(byte) = self.peek() {
                    if byte == b'}' {
                        break;
                    }
                    self.pos += 1;
                }
                if self.peek() != Some(b'}') {
                    return Err(Error::Incomplete);
                }
                let hex = self.slice(start, self.pos);
                self.pos += 1; // '}'
                if hex.is_empty() {
                    return Err(read_error("empty unicode escape"));
                }
                let code = u32::from_str_radix(hex, 16)
                    .map_err(|_| read_error("invalid unicode escape"))?;
                let ch = char::from_u32(code).ok_or_else(|| {
                    read_error(format!("invalid unicode scalar value: {code:#x}"))
                })?;
                out.push(ch);
            }
            other => {
                return Err(read_error(format!(
                    "invalid character escape: \\{}",
                    other as char
                )));
            }
        }
        Ok(())
    }

    fn read_char(&mut self) -> Result<Value> {
        self.pos += 2; // '#', '\'
        if self.peek() == Some(b'u') && self.peek_at(1) == Some(b'{') {
            self.pos += 2; // "u{"
            let start = self.pos;
            while let Some(byte) = self.peek() {
                if byte == b'}' {
                    break;
                }
                self.pos += 1;
            }
            if self.peek() != Some(b'}') {
                return Err(Error::Incomplete);
            }
            let hex = self.slice(start, self.pos);
            self.pos += 1; // '}'
            if hex.is_empty() {
                return Err(read_error("empty unicode character literal"));
            }
            let code = u32::from_str_radix(hex, 16).map_err(|_| {
                read_error(format!("invalid unicode character literal: #\\u{{{hex}}}"))
            })?;
            let ch = char::from_u32(code)
                .ok_or_else(|| read_error(format!("invalid unicode scalar value: {code:#x}")))?;
            return Ok(Value::char(ch));
        }

        let token = self.read_token();
        if token.is_empty() {
            // A delimiter immediately follows `#\`; take it as the character.
            return match self.next_byte() {
                Some(byte) if byte < 0x80 => Ok(Value::char(byte as char)),
                Some(_) => Err(read_error("invalid character literal")),
                None => Err(Error::Incomplete),
            };
        }
        match token {
            "newline" => Ok(Value::char('\n')),
            "space" => Ok(Value::char(' ')),
            "tab" => Ok(Value::char('\t')),
            "return" => Ok(Value::char('\r')),
            "backspace" => Ok(Value::char('\u{8}')),
            "formfeed" => Ok(Value::char('\u{c}')),
            "nul" => Ok(Value::char('\0')),
            _ => {
                let mut chars = token.chars();
                match (chars.next(), chars.next()) {
                    (Some(ch), None) => Ok(Value::char(ch)),
                    _ => Err(read_error(format!("invalid character literal: #\\{token}"))),
                }
            }
        }
    }

    fn read_keyword(&mut self) -> Result<Value> {
        self.pos += 1; // first ':'
        let auto = self.peek() == Some(b':');
        if auto {
            self.pos += 1;
        }
        let token = self.read_token();
        if token.is_empty() {
            return Err(read_error("keyword requires a name"));
        }
        if auto {
            let (namespace, name) = self.resolve_auto_keyword(token)?;
            return Ok(self.vm.alloc_keyword_parts(Some(&namespace), name));
        }
        let qualified = parse_qualified(token)
            .map_err(|err| read_error(format!("invalid keyword: {}", err.message())))?;
        Ok(self
            .vm
            .alloc_keyword_parts(qualified.namespace, qualified.name))
    }

    fn resolve_auto_keyword<'t>(&self, token: &'t str) -> Result<(String, &'t str)> {
        let qualified = parse_qualified(token)
            .map_err(|err| read_error(format!("invalid keyword: {}", err.message())))?;
        match qualified.namespace {
            Some(alias) => match self.context.aliases.get(alias) {
                Some(namespace) => Ok((namespace.clone(), qualified.name)),
                None => Err(read_error(format!("unknown namespace alias: {alias}"))),
            },
            None => Ok((self.context.current_namespace.clone(), qualified.name)),
        }
    }

    fn read_atom(&mut self) -> Result<Value> {
        let token = self.read_token();
        if token.is_empty() {
            return Err(read_error("unexpected character"));
        }
        // `nil`, `true`, and `false` are reader literals so that `repr`
        // round-trips (D2). This is a v2 change from the C reader, which
        // treats them as symbols resolved in the root environment.
        match token {
            "nil" => return Ok(Value::NIL),
            "true" => return Ok(Value::bool(true)),
            "false" => return Ok(Value::bool(false)),
            _ => {}
        }
        let bytes = token.as_bytes();
        let starts_number = bytes[0].is_ascii_digit()
            || (bytes[0] == b'-' && bytes.len() > 1 && bytes[1].is_ascii_digit());
        if starts_number {
            parse_number(token)
        } else {
            // Symbols carry structured namespace/name components from the
            // shared qualification grammar. `.` remains an ordinary name
            // character (`foo.bar` is one unqualified symbol); `foo.bar` member
            // syntax is deferred (PLAN.md §4). The C reader's `(a 'b)` /
            // `(cons a 'b)` sugar and the member-call eval rule are not
            // reproduced in v2.
            let qualified = parse_qualified(token)
                .map_err(|err| read_error(format!("invalid symbol: {}", err.message())))?;
            Ok(self
                .vm
                .alloc_symbol_parts(qualified.namespace, qualified.name))
        }
    }

    fn list(&mut self, items: Vec<Value>) -> Value {
        let mut result = Value::NIL;
        for item in items.into_iter().rev() {
            result = self.vm.alloc_cons(item, result);
        }
        result
    }
}

fn read_error(message: impl Into<String>) -> Error {
    Error::exception("read", message)
}

fn is_delimiter(byte: u8) -> bool {
    byte <= 0x20
        || matches!(
            byte,
            b'(' | b')' | b'[' | b']' | b'{' | b'}' | b'"' | b';' | b'\'' | b'`' | b',' | b'@'
        )
}

fn utf8_char_len(lead: u8) -> usize {
    match lead {
        0xC0..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF7 => 4,
        _ => 1,
    }
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

// ----------------------------------------------------------------------
// Number literals (D4)
// ----------------------------------------------------------------------

fn parse_number(token: &str) -> Result<Value> {
    let (negative, body) = match token.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, token),
    };
    let (body, is_uint) = match body.as_bytes().last() {
        Some(b'u') | Some(b'U') => (&body[..body.len() - 1], true),
        _ => (body, false),
    };
    if body.is_empty() {
        return Err(invalid_number(token));
    }

    for (prefix, radix) in [
        ("0x", 16),
        ("0X", 16),
        ("0b", 2),
        ("0B", 2),
        ("0o", 8),
        ("0O", 8),
    ] {
        if let Some(digits) = body.strip_prefix(prefix) {
            if is_uint {
                return parse_radix_uint(digits, radix, negative, token);
            }
            return parse_radix_int(digits, radix, negative, token);
        }
    }

    if is_uint {
        if negative {
            return Err(read_error(format!(
                "unsigned literal cannot be negative: {token}"
            )));
        }
        parse_decimal_uint(body, token)
    } else if body.contains('.') || body.contains('e') || body.contains('E') {
        parse_float(body, negative, token)
    } else {
        parse_decimal_int(body, negative, token)
    }
}

fn parse_decimal_int(digits: &str, negative: bool, token: &str) -> Result<Value> {
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(invalid_number(token));
    }
    let magnitude: u128 = digits.parse().map_err(|_| invalid_number(token))?;
    build_int(magnitude, negative, token)
}

fn parse_decimal_uint(digits: &str, token: &str) -> Result<Value> {
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(invalid_number(token));
    }
    let magnitude: u128 = digits.parse().map_err(|_| invalid_number(token))?;
    build_uint(magnitude, token)
}

fn parse_radix_int(digits: &str, radix: u32, negative: bool, token: &str) -> Result<Value> {
    let magnitude = parse_radix_digits(digits, radix, token)?;
    build_int(magnitude, negative, token)
}

fn parse_radix_uint(digits: &str, radix: u32, negative: bool, token: &str) -> Result<Value> {
    if negative {
        return Err(read_error(format!(
            "unsigned literal cannot be negative: {token}"
        )));
    }
    let magnitude = parse_radix_digits(digits, radix, token)?;
    build_uint(magnitude, token)
}

fn parse_radix_digits(digits: &str, radix: u32, token: &str) -> Result<u128> {
    if digits.is_empty() || !digits.chars().all(|ch| ch.is_digit(radix)) {
        return Err(invalid_number(token));
    }
    u128::from_str_radix(digits, radix).map_err(|_| invalid_number(token))
}

fn build_int(magnitude: u128, negative: bool, token: &str) -> Result<Value> {
    if negative {
        let limit = (i64::MAX as u128) + 1;
        if magnitude > limit {
            return Err(out_of_range(token));
        }
        Ok(Value::int(-(magnitude as i128) as i64))
    } else {
        if magnitude > i64::MAX as u128 {
            return Err(out_of_range(token));
        }
        Ok(Value::int(magnitude as i64))
    }
}

fn build_uint(magnitude: u128, token: &str) -> Result<Value> {
    if magnitude > u64::MAX as u128 {
        return Err(out_of_range(token));
    }
    Ok(Value::uint(magnitude as u64))
}

fn parse_float(body: &str, negative: bool, token: &str) -> Result<Value> {
    let bytes = body.as_bytes();
    let mut index = 0;

    let integer_start = index;
    while index < bytes.len() && bytes[index].is_ascii_digit() {
        index += 1;
    }
    if index == integer_start {
        return Err(invalid_number(token));
    }

    let has_fraction = index < bytes.len() && bytes[index] == b'.';
    if has_fraction {
        index += 1;
        let fraction_start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
        if index == fraction_start {
            return Err(invalid_number(token));
        }
    }

    let has_exponent = index < bytes.len() && (bytes[index] == b'e' || bytes[index] == b'E');
    if has_exponent {
        index += 1;
        if index < bytes.len() && (bytes[index] == b'+' || bytes[index] == b'-') {
            index += 1;
        }
        let exponent_start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
        if index == exponent_start {
            return Err(invalid_number(token));
        }
    }

    if index != bytes.len() || (!has_fraction && !has_exponent) {
        return Err(invalid_number(token));
    }

    let value: f64 = body.parse().map_err(|_| invalid_number(token))?;
    Ok(Value::float(if negative { -value } else { value }))
}

fn invalid_number(token: &str) -> Error {
    read_error(format!("invalid number literal: {token}"))
}

fn out_of_range(token: &str) -> Error {
    read_error(format!("number literal out of range: {token}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(vm: &mut Vm, source: &str) -> Value {
        vm.read_string(source)
            .unwrap_or_else(|err| panic!("failed to read {source:?}: {err}"))
    }

    fn read_err(vm: &mut Vm, source: &str) -> Error {
        vm.read_string(source)
            .err()
            .unwrap_or_else(|| panic!("expected {source:?} to fail"))
    }

    fn repr_read(vm: &mut Vm, source: &str) -> String {
        let value = read(vm, source);
        vm.repr(value)
    }

    fn repr_read_with(vm: &mut Vm, source: &str, context: &ReadContext) -> String {
        let value = vm
            .read_string_with(source, context)
            .unwrap_or_else(|err| panic!("failed to read {source:?}: {err}"));
        vm.repr(value)
    }

    #[test]
    fn scalars() {
        let mut vm = Vm::new();
        assert_eq!(read(&mut vm, "nil"), Value::NIL);
        assert_eq!(read(&mut vm, "true"), Value::bool(true));
        assert_eq!(read(&mut vm, "false"), Value::bool(false));
        assert_eq!(read(&mut vm, "42"), Value::int(42));
        assert_eq!(read(&mut vm, "-7"), Value::int(-7));
        assert_eq!(read(&mut vm, "0"), Value::int(0));
        assert_eq!(read(&mut vm, "3u"), Value::uint(3));
        assert_eq!(read(&mut vm, "0xff"), Value::int(255));
        assert_eq!(read(&mut vm, "0xffu"), Value::uint(255));
        assert_eq!(read(&mut vm, "0b1010"), Value::int(10));
        assert_eq!(read(&mut vm, "0o17"), Value::int(15));
        assert_eq!(read(&mut vm, "1.5"), Value::float(1.5));
        assert_eq!(read(&mut vm, "-1.5"), Value::float(-1.5));
        assert_eq!(read(&mut vm, "1e3"), Value::float(1000.0));
        assert_eq!(read(&mut vm, "1.5e-3"), Value::float(0.0015));
        assert_eq!(read(&mut vm, "#\\a"), Value::char('a'));
        assert_eq!(read(&mut vm, "#\\newline"), Value::char('\n'));
        assert_eq!(read(&mut vm, "#\\space"), Value::char(' '));
        assert_eq!(read(&mut vm, "#\\u{1F600}"), Value::char('\u{1F600}'));
        assert_eq!(read(&mut vm, "#\\("), Value::char('('));
    }

    #[test]
    fn nil_and_boolean_literals() {
        let mut vm = Vm::new();
        assert_eq!(read(&mut vm, "nil"), Value::NIL);
        assert_eq!(read(&mut vm, "true"), Value::bool(true));
        assert_eq!(read(&mut vm, "false"), Value::bool(false));
        // Longer tokens are ordinary symbols.
        assert_eq!(repr_read(&mut vm, "nil?"), "nil?");
        assert_eq!(repr_read(&mut vm, "truey"), "truey");
    }

    #[test]
    fn symbols_are_taken_verbatim() {
        let mut vm = Vm::new();
        assert_eq!(repr_read(&mut vm, "foo"), "foo");
        assert_eq!(repr_read(&mut vm, "-"), "-");
        assert_eq!(repr_read(&mut vm, "+"), "+");
        assert_eq!(repr_read(&mut vm, "..."), "...");
        // `namespace/name` is a namespace-qualified symbol.
        assert_eq!(repr_read(&mut vm, "a/b"), "a/b");
        // `ns//` is a qualified operator spelling whose name is `/`.
        assert_eq!(repr_read(&mut vm, "a//"), "a//");
        // `/` is the unqualified division symbol.
        assert_eq!(repr_read(&mut vm, "/"), "/");
        // `foo.bar` member syntax is deferred, so `.` is an ordinary symbol
        // character (PLAN.md §4).
        assert_eq!(repr_read(&mut vm, "foo.bar"), "foo.bar");
    }

    #[test]
    fn malformed_qualified_symbols_are_rejected() {
        let mut vm = Vm::new();
        for source in ["/foo", "foo/", "//", "a/b/c", "a//b"] {
            let err = read_err(&mut vm, source);
            assert_eq!(err.kind(), "read", "{source:?}");
        }
    }

    #[test]
    fn keywords() {
        let mut vm = Vm::new();
        assert_eq!(repr_read(&mut vm, ":k"), ":k");
        assert_eq!(repr_read(&mut vm, ":ns/name"), ":ns/name");
        assert_eq!(repr_read(&mut vm, ":ns//"), ":ns//");
        assert_eq!(repr_read(&mut vm, ":/"), ":/");
        assert_eq!(repr_read(&mut vm, "::k"), ":user/k");
    }

    #[test]
    fn malformed_qualified_keywords_are_rejected() {
        let mut vm = Vm::new();
        for source in [":/foo", ":foo/", "://", ":a/b/c"] {
            let err = read_err(&mut vm, source);
            assert_eq!(err.kind(), "read", "{source:?}");
        }
    }

    #[test]
    fn auto_keywords_use_context() {
        let mut vm = Vm::new();
        let mut context = ReadContext {
            current_namespace: "app".to_string(),
            ..Default::default()
        };
        context
            .aliases
            .insert("c".to_string(), "collections".to_string());
        assert_eq!(repr_read_with(&mut vm, "::k", &context), ":app/k");
        assert_eq!(
            repr_read_with(&mut vm, "::c/iter", &context),
            ":collections/iter"
        );
        assert!(vm.read_string_with("::nope/x", &context).is_err());
    }

    #[test]
    fn collections_and_sugar() {
        let mut vm = Vm::new();
        assert_eq!(repr_read(&mut vm, "()"), "nil"); // empty list is nil
        assert_eq!(repr_read(&mut vm, "(1 2 3)"), "(1 2 3)");
        assert_eq!(repr_read(&mut vm, "(1 . 2)"), "(1 . 2)");
        assert_eq!(repr_read(&mut vm, "(1 2 . 3)"), "(1 2 . 3)");
        assert_eq!(repr_read(&mut vm, "[1 2 3]"), "[1 2 3]");
        assert_eq!(repr_read(&mut vm, "{:a 1 :b 2}"), "{:a 1 :b 2}");
        assert_eq!(repr_read(&mut vm, "'x"), "(quote x)");
        assert_eq!(repr_read(&mut vm, "`x"), "(quasiquote x)");
        assert_eq!(repr_read(&mut vm, ",x"), "(unquote x)");
        assert_eq!(repr_read(&mut vm, ",@x"), "(unquote-splicing x)");
        assert_eq!(repr_read(&mut vm, "@x"), "(deref x)");
    }

    #[test]
    fn strings_and_escapes() {
        let mut vm = Vm::new();
        assert_eq!(repr_read(&mut vm, "\"hello\""), "\"hello\"");
        assert_eq!(repr_read(&mut vm, "\"a\\nb\""), "\"a\\nb\"");
        assert_eq!(repr_read(&mut vm, "\"\\x41\""), "\"A\"");
        assert_eq!(repr_read(&mut vm, "\"\\u{263A}\""), "\"\u{263A}\"");
        assert_eq!(repr_read(&mut vm, "\"héllo\""), "\"héllo\"");
    }

    #[test]
    fn comments_and_shebang() {
        let mut vm = Vm::new();
        assert_eq!(repr_read(&mut vm, "; comment\n42"), "42");
        assert_eq!(repr_read(&mut vm, "#!/usr/bin/langsam\n42"), "42");
        assert_eq!(vm.read_all("; only a comment\n").unwrap().len(), 0);
    }

    #[test]
    fn read_errors_have_kind_read() {
        let mut vm = Vm::new();
        for source in [
            "\"unterminated",
            "(1 2",
            "[1 2",
            "{:a 1",
            "{:a}",
            "\"\\q\"",
            "0x",
            "1.2.3",
            "1abc",
            "123456789012345678901234567890",
            "'",
            ")",
        ] {
            let err = read_err(&mut vm, source);
            assert_eq!(err.kind(), "read", "source {source:?} gave {err:?}");
        }
    }

    #[test]
    fn trailing_input_is_rejected() {
        let mut vm = Vm::new();
        let err = read_err(&mut vm, "1 2");
        assert_eq!(err.kind(), "read");
        assert!(err.to_string().contains("trailing"));
    }

    #[test]
    fn map_repr_is_deterministic() {
        let mut vm = Vm::new();
        let first = repr_read(&mut vm, "{:a 1 :b 2 :c 3}");
        for _ in 0..10 {
            let again = repr_read(&mut vm, "{:a 1 :b 2 :c 3}");
            assert_eq!(first, again);
        }
    }

    // ------------------------------------------------------------------
    // Round-trip property test
    // ------------------------------------------------------------------

    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            self.0 = x;
            x
        }

        fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }
    }

    const SYMBOL_HEAD: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ_+*!?<>=&";
    const SYMBOL_TAIL: &[u8] =
        b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-+*!?<>=&";

    fn gen_symbol(rng: &mut Rng) -> String {
        let len = 1 + rng.below(6) as usize;
        let mut name = String::new();
        name.push(SYMBOL_HEAD[rng.below(SYMBOL_HEAD.len() as u64) as usize] as char);
        for _ in 1..len {
            name.push(SYMBOL_TAIL[rng.below(SYMBOL_TAIL.len() as u64) as usize] as char);
        }
        name
    }

    fn gen_string(rng: &mut Rng) -> String {
        let len = rng.below(8) as usize;
        let pool = ['a', 'Z', ' ', '"', '\\', '\n', '\t', 'é', '☺', '中'];
        let mut out = String::new();
        for _ in 0..len {
            out.push(pool[rng.below(pool.len() as u64) as usize]);
        }
        out
    }

    fn gen_value(vm: &mut Vm, rng: &mut Rng, depth: usize) -> Value {
        let max = if depth >= 3 { 8 } else { 11 };
        match rng.below(max) {
            0 => Value::NIL,
            1 => Value::bool(rng.below(2) == 0),
            2 => Value::int((rng.next() as i64) >> 1),
            3 => Value::uint(rng.next()),
            4 => Value::float((rng.next() as i64 as f64) / 1024.0),
            5 => Value::char(gen_char(rng)),
            6 => {
                let text = gen_string(rng);
                vm.alloc_string(text)
            }
            7 => {
                let name = gen_symbol(rng);
                vm.alloc_symbol(&name)
            }
            8 => {
                let name = gen_symbol(rng);
                vm.alloc_keyword(&name)
            }
            9 => {
                let len = rng.below(4) as usize;
                let items = (0..len).map(|_| gen_value(vm, rng, depth + 1)).collect();
                vm.alloc_vector(items)
            }
            10 => {
                if rng.below(2) == 0 {
                    gen_list(vm, rng, depth)
                } else {
                    gen_map(vm, rng, depth)
                }
            }
            _ => {
                let name = gen_symbol(rng);
                vm.alloc_symbol(&name)
            }
        }
    }

    fn gen_list(vm: &mut Vm, rng: &mut Rng, depth: usize) -> Value {
        let len = rng.below(4) as usize;
        let items: Vec<Value> = (0..len).map(|_| gen_value(vm, rng, depth + 1)).collect();
        let dotted = rng.below(4) == 0;
        let mut tail = if dotted {
            gen_value(vm, rng, depth + 1)
        } else {
            Value::NIL
        };
        for item in items.into_iter().rev() {
            tail = vm.alloc_cons(item, tail);
        }
        tail
    }

    fn gen_map(vm: &mut Vm, rng: &mut Rng, depth: usize) -> Value {
        let len = rng.below(4) as usize;
        let mut entries = Vec::with_capacity(len);
        for _ in 0..len {
            let key = gen_key(vm, rng);
            let value = gen_value(vm, rng, depth + 1);
            entries.push((key, value));
        }
        vm.alloc_map(entries)
    }

    fn gen_key(vm: &mut Vm, rng: &mut Rng) -> Value {
        match rng.below(4) {
            0 => Value::int((rng.next() as i64) >> 1),
            1 => Value::bool(rng.below(2) == 0),
            2 => {
                let name = gen_symbol(rng);
                vm.alloc_keyword(&name)
            }
            _ => {
                let text = gen_string(rng);
                vm.alloc_string(text)
            }
        }
    }

    fn gen_char(rng: &mut Rng) -> char {
        const POOL: &[char] = &[
            'a', 'Z', '0', ' ', '\n', '\t', '\r', '\0', '"', '\\', '#', '(', ')', 'é', '☺', '中',
        ];
        POOL[rng.below(POOL.len() as u64) as usize]
    }

    #[test]
    fn repr_round_trips_through_read_string() {
        for seed in 1..500u64 {
            let mut rng = Rng(seed);
            let mut vm = Vm::new();
            let value = gen_value(&mut vm, &mut rng, 0);
            let text = vm.repr(value);
            let mut reader_vm = Vm::new();
            let read = reader_vm
                .read_string(&text)
                .unwrap_or_else(|err| panic!("seed {seed}: failed to read {text:?}: {err}"));
            let text2 = reader_vm.repr(read);
            assert_eq!(text, text2, "seed {seed}: round-trip mismatch");
        }
    }
}
