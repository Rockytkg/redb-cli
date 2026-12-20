use redb::{MultimapTableDefinition, TableDefinition, TableError, WriteTransaction};

use super::query::QueryResult;
use super::types::{RawKey, RawValue, Schema};
use crate::error::{CliError, CliResult};
use crate::parser::ast::DataType;

pub fn create_table(
    txn: &WriteTransaction,
    name: &str,
    key: &DataType,
    value: &DataType,
) -> CliResult<QueryResult> {
    ensure_name(name)?;
    let schema = Schema::new(key.type_name(), value.type_name());
    if !schema.key.is_key() {
        return Err(CliError::UnsupportedType(local!(
            "{} 不能作为 redb 键",
            "{} cannot be a redb key",
            schema.key.name()
        )));
    }
    schema.scoped(|| {
        txn.open_table(TableDefinition::<RawKey, RawValue>::new(name))
            .map(drop)
    })?;
    Ok(QueryResult::with_message(local!(
        "表 '{name}' 已创建（键 {}，值 {}）。",
        "Created table '{name}' (key {}, value {}).",
        schema.key.name(),
        schema.value.name()
    )))
}

pub fn drop_table(txn: &WriteTransaction, name: &str) -> CliResult<QueryResult> {
    ensure_name(name)?;
    let removed = match txn.delete_table(TableDefinition::<(), ()>::new(name)) {
        Ok(true) => true,
        Ok(false) | Err(TableError::TableIsMultimap(_)) => {
            txn.delete_multimap_table(MultimapTableDefinition::<(), ()>::new(name))?
        }
        Err(error) => return Err(error.into()),
    };
    if !removed {
        return Err(CliError::TableNotFound(name.into()));
    }
    Ok(QueryResult::with_message(local!(
        "表 '{name}' 已删除。",
        "Dropped table '{name}'."
    )))
}

pub fn ensure_name(name: &str) -> CliResult<()> {
    if name.is_empty() {
        Err(CliError::Engine(
            crate::lang::tr("表名不能为空。", "Table name cannot be empty.").into(),
        ))
    } else {
        Ok(())
    }
}
