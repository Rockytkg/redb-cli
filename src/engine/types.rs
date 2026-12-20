//! Adapts redb's typed API to a schema discovered at runtime.
//!
//! The adapter is scoped to synchronous callbacks. Tables, guards and iterators
//! must be dropped before the scope ends. The distinct slots also cover multimaps,
//! where both the key and the value implement redb::Key.

mod composite;
use composite::Layout;
use std::borrow::Cow;
use std::cell::RefCell;
use std::cmp::Ordering;
use std::sync::{Arc, LazyLock};

use redb::{Key, TableError, TypeName, Value};

use crate::error::{CliError, CliResult};
use crate::parser::ast::{Condition, Literal};

type Comparator = fn(&[u8], &[u8]) -> Ordering;

struct Codec {
    name: fn() -> TypeName,
    width: fn() -> Option<usize>,
    encode: for<'a> fn(&'a Literal) -> Option<Cow<'a, [u8]>>,
    format: fn(&[u8]) -> String,
    compare: Option<Comparator>,
}

macro_rules! codec_registry {
    ($($key:ty => $key_encode:expr, $key_format:expr;)* @
     $($value:ty => $value_encode:expr, $value_format:expr;)*) => {
        static CODECS: &[Codec] = &[
            $(Codec { name: <$key>::type_name, width: <$key>::fixed_width,
                encode: $key_encode, format: $key_format, compare: Some(<$key>::compare) },)*
            $(Codec { name: <$value>::type_name, width: <$value>::fixed_width,
                encode: $value_encode, format: $value_format, compare: None },)*
        ];
    };
}

fn literal_text(literal: &Literal) -> Cow<'_, str> {
    match literal {
        Literal::String(s) => Cow::Borrowed(s),
        Literal::Int(i) => Cow::Owned(i.to_string()),
        Literal::Float(f) => Cow::Owned(f.to_string()),
        Literal::Null => Cow::Borrowed(""),
    }
}

fn number<T>(literal: &Literal) -> Option<Cow<'_, [u8]>>
where
    T: Value,
    for<'a> T: Value<SelfType<'a> = T> + 'a,
    T: std::str::FromStr,
{
    let value = literal_text(literal).parse::<T>().ok()?;
    let serialized = T::as_bytes(&value);
    Some(Cow::Owned(serialized.as_ref().to_vec()))
}

fn display<T: Value + 'static>(bytes: &[u8]) -> String
where
    for<'a> T::SelfType<'a>: std::fmt::Display,
{
    T::from_bytes(bytes).to_string()
}

fn text(literal: &Literal) -> Option<Cow<'_, [u8]>> {
    Some(match literal_text(literal) {
        Cow::Borrowed(s) => Cow::Borrowed(s.as_bytes()),
        Cow::Owned(s) => Cow::Owned(s.into_bytes()),
    })
}

fn bytes(literal: &Literal) -> Option<Cow<'_, [u8]>> {
    if let Literal::String(s) = literal {
        if let Some(hex) = s.strip_prefix("0x") {
            if hex.len() % 2 != 0 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            return (0..hex.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&hex[i..i + 2], 16))
                .collect::<Result<Vec<_>, _>>()
                .ok()
                .map(Cow::Owned);
        }
    }
    text(literal)
}

fn boolean(literal: &Literal) -> Option<Cow<'_, [u8]>> {
    let text = literal_text(literal);
    let value = match text.to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" => true,
        "false" | "0" | "no" => false,
        _ => return None,
    };
    Some(Cow::Owned(bool::as_bytes(&value).to_vec()))
}

fn unit(literal: &Literal) -> Option<Cow<'_, [u8]>> {
    matches!(literal, Literal::Null).then_some(Cow::Borrowed(&[]))
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8] = b"0123456789abcdef";
    let mut result = String::with_capacity(2 + bytes.len().saturating_mul(2));
    result.push_str("0x");
    for &byte in bytes {
        result.push(DIGITS[(byte >> 4) as usize] as char);
        result.push(DIGITS[(byte & 15) as usize] as char);
    }
    result
}

codec_registry! {
    i8 => number::<i8>, display::<i8>;
    i16 => number::<i16>, display::<i16>;
    i32 => number::<i32>, display::<i32>;
    i64 => number::<i64>, display::<i64>;
    i128 => number::<i128>, display::<i128>;
    u8 => number::<u8>, display::<u8>;
    u16 => number::<u16>, display::<u16>;
    u32 => number::<u32>, display::<u32>;
    u64 => number::<u64>, display::<u64>;
    u128 => number::<u128>, display::<u128>;
    bool => boolean, display::<bool>;
    char => number::<char>, display::<char>;
    () => unit, |_| "()".into();
    &str => text, display::<&str>;
    String => text, display::<&str>;
    &[u8] => bytes, hex;
    @
    f32 => number::<f32>, display::<f32>;
    f64 => number::<f64>, display::<f64>;
}

#[derive(Clone)]
pub struct Column {
    name: TypeName,
    width: Option<usize>,
    codec: Option<&'static Codec>,
    layout: Option<Arc<Layout>>,
}

impl Column {
    pub fn new(name: TypeName) -> Self {
        static NAMED: LazyLock<Vec<(TypeName, &Codec)>> =
            LazyLock::new(|| CODECS.iter().map(|codec| ((codec.name)(), codec)).collect());
        let codec = NAMED
            .iter()
            .find_map(|(known, codec)| (*known == name).then_some(*codec));
        let layout = if codec.is_none() && name != TypeName::new(name.name()) {
            Layout::parse(name.name(), 0).map(Arc::new)
        } else {
            None
        };
        Self {
            name,
            width: codec.and_then(|codec| (codec.width)()),
            codec,
            layout,
        }
    }

    pub fn name(&self) -> &str {
        self.name.name()
    }

    pub fn width(&self) -> Option<usize> {
        self.width
    }

    pub fn is_key(&self) -> bool {
        self.codec.and_then(|codec| codec.compare).is_some()
    }

    pub fn encode<'a>(&self, literal: &'a Literal) -> CliResult<Cow<'a, [u8]>> {
        let codec = self
            .codec
            .ok_or_else(|| CliError::UnsupportedType(self.name().into()))?;
        (codec.encode)(literal).ok_or_else(|| {
            CliError::InvalidValue(local!(
                "{literal} 无法转换为 {}",
                "Cannot convert {literal} to {}",
                self.name()
            ))
        })
    }

    pub fn format(&self, bytes: &[u8], raw: bool) -> String {
        if raw {
            return hex(bytes);
        }
        if let Some(codec) = self.codec {
            return (codec.format)(bytes);
        }
        self.layout
            .as_ref()
            .and_then(|layout| layout.format(bytes))
            .unwrap_or_else(|| hex(bytes))
    }
}

#[derive(Clone)]
pub struct Schema {
    pub key: Column,
    pub value: Column,
}

impl Schema {
    pub fn new(key: TypeName, value: TypeName) -> Self {
        Self {
            key: Column::new(key),
            value: Column::new(value),
        }
    }

    pub fn probe() -> Self {
        Self::new(<()>::type_name(), <()>::type_name())
    }

    // A type mismatch carries the real TypeNames. For an opaque type, redb
    // additionally reports the on-disk width when our initial width differs.
    pub fn access<T>(&self, mut operation: impl FnMut(&Self) -> CliResult<T>) -> CliResult<T> {
        let mut schema = self.clone();
        for _ in 0..3 {
            match schema.scoped(|| operation(&schema)) {
                Err(CliError::Table(TableError::TypeDefinitionChanged {
                    name,
                    width,
                    alignment,
                })) => {
                    let mut changed = false;
                    for column in [&mut schema.key, &mut schema.value] {
                        if column.codec.is_none() && column.name == name && column.width != width {
                            column.width = width;
                            changed = true;
                        }
                    }
                    if !changed {
                        return Err(TableError::TypeDefinitionChanged {
                            name,
                            width,
                            alignment,
                        }
                        .into());
                    }
                }
                result => return result,
            }
        }
        Err(CliError::Engine(
            crate::lang::tr("无法确定表的定长编码。", "Cannot determine fixed width.").into(),
        ))
    }

    pub fn scoped<T>(&self, f: impl FnOnce() -> T) -> T {
        SCHEMA.with(|slot| {
            let previous = slot.replace(Some(self.clone()));
            struct Restore<'a>(&'a RefCell<Option<Schema>>, Option<Schema>);
            impl Drop for Restore<'_> {
                fn drop(&mut self) {
                    self.0.replace(self.1.take());
                }
            }
            let _restore = Restore(slot, previous);
            f()
        })
    }
}

thread_local! {
    static SCHEMA: RefCell<Option<Schema>> = const { RefCell::new(None) };
}

pub fn discovered_schema<T>(probe: Result<T, TableError>) -> CliResult<Schema> {
    match probe {
        Err(TableError::TableTypeMismatch { key, value, .. }) => Ok(Schema::new(key, value)),
        Err(TableError::TableDoesNotExist(name)) => Err(CliError::TableNotFound(name)),
        Err(error) => Err(error.into()),
        Ok(_) => Ok(Schema::probe()),
    }
}

#[derive(Debug)]
pub struct Raw<const IS_KEY: bool>;
pub type RawKey = Raw<true>;
pub type RawValue = Raw<false>;

impl<const IS_KEY: bool> Raw<IS_KEY> {
    fn column<T>(f: impl FnOnce(&Column) -> T) -> T {
        SCHEMA.with(|slot| {
            let schema = slot.borrow();
            let schema = schema.as_ref().expect("redb codec scope");
            f(if IS_KEY { &schema.key } else { &schema.value })
        })
    }
}

impl<const IS_KEY: bool> Value for Raw<IS_KEY> {
    type SelfType<'a> = &'a [u8];
    type AsBytes<'a> = &'a [u8];

    fn fixed_width() -> Option<usize> {
        Self::column(Column::width)
    }

    fn from_bytes<'a>(data: &'a [u8]) -> &'a [u8]
    where
        Self: 'a,
    {
        data
    }

    fn as_bytes<'a, 'b: 'a>(value: &'a &'b [u8]) -> &'a [u8]
    where
        Self: 'b,
    {
        value
    }

    fn type_name() -> TypeName {
        Self::column(|column| column.name.clone())
    }
}

impl<const IS_KEY: bool> Key for Raw<IS_KEY> {
    fn compare(a: &[u8], b: &[u8]) -> Ordering {
        Self::column(|column| {
            let compare = column
                .codec
                .and_then(|codec| codec.compare)
                .expect("only known key types may use bounded traversal or mutation");
            compare(a, b)
        })
    }
}

pub fn ensure_key(column: &str) -> CliResult<()> {
    if column.eq_ignore_ascii_case("key") || column == "键" {
        Ok(())
    } else {
        Err(CliError::Engine(local!(
            "仅支持键列，收到 '{column}'。",
            "Expected key, got '{column}'."
        )))
    }
}

pub fn condition_column(condition: &Condition) -> &str {
    match condition {
        Condition::Equals(c, _)
        | Condition::NotEquals(c, _)
        | Condition::GreaterThan(c, _)
        | Condition::GreaterEquals(c, _)
        | Condition::LessThan(c, _)
        | Condition::LessEquals(c, _)
        | Condition::Between(c, _, _) => c,
    }
}
