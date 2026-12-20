use thiserror::Error;

/// 统一错误类型
#[derive(Error, Debug)]
pub enum CliError {
    #[error("{label}: {0}", label=crate::lang::tr("I/O 错误","I/O error"))]
    Io(#[from] std::io::Error),

    #[error("{label}: {0}", label=crate::lang::tr("redb 事务错误","Transaction error"))]
    Transaction(#[from] redb::TransactionError),

    #[error("{label}: {0}", label=crate::lang::tr("redb 表错误","Table error"))]
    Table(#[from] redb::TableError),

    #[error("{label}: {0}", label=crate::lang::tr("redb 存储错误","Storage error"))]
    Storage(#[from] redb::StorageError),

    #[error("{label}: {0}", label=crate::lang::tr("redb 数据库错误","Database error"))]
    Database(#[from] redb::DatabaseError),

    #[error("{label}: {0}", label=crate::lang::tr("redb 提交错误","Commit error"))]
    Commit(#[from] redb::CommitError),

    #[error("{label}: {0}", label=crate::lang::tr("redb 压缩错误","Compaction error"))]
    Compaction(#[from] redb::CompactionError),

    #[error("{label}: {0}", label=crate::lang::tr("引擎错误","Engine error"))]
    Engine(String),

    #[error("{}", crate::lang::tr("未打开数据库", "No database open"))]
    NoDatabase,

    #[error("{label}: {0}", label=crate::lang::tr("表不存在","Table not found"))]
    TableNotFound(String),

    #[error("{label}: {0}", label=crate::lang::tr("不支持的类型","Unsupported type"))]
    UnsupportedType(String),

    #[error("{label}: {0}", label=crate::lang::tr("无效的值","Invalid value"))]
    InvalidValue(String),
}

pub type CliResult<T> = Result<T, CliError>;
