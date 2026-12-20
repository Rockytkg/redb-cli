use redb::{TypeName, Value};

macro_rules! data_types {
    ($($variant:ident: $ty:ty => $($alias:literal)|+),+ $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum DataType { $($variant),+ }

        impl DataType {
            pub const ALIASES: &'static [&'static str] = &[$($($alias,)+)+];
            pub fn from_str(s: &str) -> Option<Self> {
                match s.to_ascii_uppercase().as_str() {
                    $($($alias)|+ => Some(Self::$variant),)+
                    _ => None,
                }
            }

            pub fn type_name(self) -> TypeName {
                match self {
                    $(Self::$variant => <$ty as Value>::type_name(),)+
                }
            }
        }
    };
}

data_types! {
    I8: i8 => "I8",
    I16: i16 => "I16",
    I32: i32 => "I32" | "INT32",
    I64: i64 => "I64" | "INT" | "INTEGER" | "INT64",
    I128: i128 => "I128",
    U8: u8 => "U8",
    U16: u16 => "U16",
    U32: u32 => "U32" | "UINT32",
    U64: u64 => "U64" | "UINT" | "UINT64",
    U128: u128 => "U128",
    F32: f32 => "F32" | "FLOAT32",
    F64: f64 => "F64" | "FLOAT" | "FLOAT64" | "REAL",
    Bool: bool => "BOOL" | "BOOLEAN",
    Char: char => "CHAR",
    Unit: () => "UNIT",
    String_: String => "STRING" | "TEXT" | "STR",
    Str: &str => "STR_KEY" | "STRKEY",
    Bytes: &[u8] => "BYTES" | "BLOB" | "BINARY" | "BYTES_KEY" | "BYTESKEY" | "BLOB_KEY",
}

/// 字面量
#[derive(Debug, Clone, PartialEq)]
pub enum Literal {
    Int(i64),
    Float(f64),
    String(String),
    Null,
}

impl std::fmt::Display for Literal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Literal::Int(i) => write!(f, "{}", i),
            Literal::Float(v) => write!(f, "{}", v),
            Literal::String(s) => write!(f, "'{}'", s),
            Literal::Null => write!(f, "NULL"),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Condition {
    Equals(String, Literal),
    NotEquals(String, Literal),
    GreaterThan(String, Literal),
    GreaterEquals(String, Literal),
    LessThan(String, Literal),
    LessEquals(String, Literal),
    Between(String, Literal, Literal),
}

#[derive(Debug, Clone, PartialEq)]
pub enum OrderDirection {
    Asc,
    Desc,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OrderBy {
    pub column: String,
    pub direction: OrderDirection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputMode {
    Table,
    Vertical,
}

/// SQL 语句 AST
#[derive(Debug, Clone, PartialEq)]
pub enum Statement {
    DotOpen(String),
    DotInfo {
        output_mode: OutputMode,
    },
    DotCompact {
        output_mode: OutputMode,
    },
    DotHelp,
    ShowTables {
        output_mode: OutputMode,
    },
    Describe {
        table: String,
        output_mode: OutputMode,
    },
    CreateTable {
        name: String,
        key_type: DataType,
        value_type: DataType,
        output_mode: OutputMode,
    },
    DropTable {
        name: String,
        output_mode: OutputMode,
    },
    Select {
        table: String,
        condition: Option<Condition>,
        order_by: Option<OrderBy>,
        limit: Option<u64>,
        offset: Option<u64>,
        count_only: bool,
        output_mode: OutputMode,
    },
    Insert {
        table: String,
        key: Literal,
        value: Literal,
        output_mode: OutputMode,
    },
    Delete {
        table: String,
        condition: Condition,
        output_mode: OutputMode,
    },
    Begin,
    Commit,
    Rollback,
    Help,
    Clear,
    Exit,
}
