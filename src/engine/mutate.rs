use redb::{TableDefinition, TableHandle, WriteTransaction};

use super::ddl::ensure_name;
use super::query::QueryResult;
use super::types::{discovered_schema, ensure_key, RawKey, RawValue, Schema};
use crate::error::{CliError, CliResult};
use crate::parser::ast::{Condition, Literal};

pub fn insert(
    txn: &WriteTransaction,
    table: &str,
    key: &Literal,
    value: &Literal,
) -> CliResult<QueryResult> {
    mutate(txn, table, key, Some(value))
}

pub fn delete(
    txn: &WriteTransaction,
    table: &str,
    condition: &Condition,
) -> CliResult<QueryResult> {
    let Condition::Equals(column, key) = condition else {
        return Err(CliError::Engine(
            crate::lang::tr(
                "DELETE 仅支持 WHERE key = <值>。",
                "DELETE requires WHERE key = <value>.",
            )
            .into(),
        ));
    };
    ensure_key(column)?;
    mutate(txn, table, key, None)
}

fn mutate(
    txn: &WriteTransaction,
    name: &str,
    key: &Literal,
    value: Option<&Literal>,
) -> CliResult<QueryResult> {
    ensure_name(name)?;
    // WriteTransaction::open_table creates missing tables. Confirm existence
    // inside the same transaction before issuing the schema probe.
    if !txn.list_tables()?.any(|table| table.name() == name) {
        use redb::MultimapTableHandle;
        if txn
            .list_multimap_tables()?
            .any(|table| table.name() == name)
        {
            return Err(CliError::UnsupportedType(
                crate::lang::tr(
                    "Multimap 表目前仅支持读取和删表",
                    "Multimap supports reads and DROP TABLE only.",
                )
                .into(),
            ));
        }
        return Err(CliError::TableNotFound(name.into()));
    }
    let definition = TableDefinition::<RawKey, RawValue>::new(name);
    let schema = Schema::probe().scoped(|| discovered_schema(txn.open_table(definition)))?;
    let key = schema.key.encode(key)?;
    let value = value.map(|v| schema.value.encode(v)).transpose()?;
    schema.access(|_| {
        let mut table = txn.open_table(definition)?;
        let message = if let Some(value) = value.as_deref() {
            table.insert(key.as_ref(), value)?;
            local!("已写入表 '{name}'。", "Wrote to '{name}'.")
        } else if table.remove(key.as_ref())?.is_some() {
            local!(
                "已从 '{name}' 删除 1 行。",
                "Deleted one row from '{name}'."
            )
        } else {
            local!(
                "在 '{name}' 中未找到匹配的行。",
                "No matching row in '{name}'."
            )
        };
        Ok(QueryResult::with_message(message))
    })
}
