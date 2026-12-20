use std::cmp::Ordering;
use std::ops::Bound::{self, Excluded, Included, Unbounded};

use redb::{
    Key, MultimapTableDefinition, MultimapTableHandle, ReadTransaction, ReadableDatabase,
    ReadableMultimapTable, ReadableTable, ReadableTableMetadata, TableDefinition, TableError,
    TableHandle, WriteTransaction,
};

use super::ddl::ensure_name;
use super::display::cell;
use super::types::{condition_column, discovered_schema, ensure_key, RawKey, RawValue, Schema};
use crate::error::{CliError, CliResult};
use crate::parser::ast::{Condition, OrderBy, OrderDirection};

#[derive(Debug)]
pub struct QueryResult {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub message: Option<String>,
}

impl QueryResult {
    pub fn from_rows(rows: Vec<Vec<String>>) -> Self {
        Self {
            columns: vec![
                crate::lang::tr("键", "key").into(),
                crate::lang::tr("值", "value").into(),
            ],
            rows,
            message: None,
        }
    }
    pub fn with_message(msg: String) -> Self {
        Self {
            columns: vec![],
            rows: vec![],
            message: Some(msg),
        }
    }
    pub fn count_only(count: u64) -> Self {
        Self {
            columns: vec![crate::lang::tr("行数", "rows").into()],
            rows: vec![vec![count.to_string()]],
            message: None,
        }
    }
}

type Bounds<'a> = (Bound<&'a [u8]>, Bound<&'a [u8]>);

trait NormalScan: ReadableTableMetadata {
    fn scan(&self, bounds: Bounds<'_>) -> redb::Result<redb::Range<'_, RawKey, RawValue>>;
}

impl<T: ReadableTable<RawKey, RawValue>> NormalScan for T {
    fn scan(&self, bounds: Bounds<'_>) -> redb::Result<redb::Range<'_, RawKey, RawValue>> {
        self.range::<&[u8]>(bounds)
    }
}

trait MultimapScan: ReadableTableMetadata {
    fn scan(&self, bounds: Bounds<'_>) -> redb::Result<redb::MultimapRange<'_, RawKey, RawValue>>;
}

impl<T: ReadableMultimapTable<RawKey, RawValue>> MultimapScan for T {
    fn scan(&self, bounds: Bounds<'_>) -> redb::Result<redb::MultimapRange<'_, RawKey, RawValue>> {
        self.range::<&[u8]>(bounds)
    }
}

pub enum Snapshot<'a> {
    Read(ReadTransaction),
    Write(&'a WriteTransaction),
}

impl<'a> Snapshot<'a> {
    pub fn new(db: &impl ReadableDatabase, write: Option<&'a WriteTransaction>) -> CliResult<Self> {
        Ok(match write {
            Some(txn) => Self::Write(txn),
            None => Self::Read(db.begin_read()?),
        })
    }

    pub fn table_names(&self) -> CliResult<Vec<(String, bool)>> {
        let mut names = Vec::new();
        macro_rules! list {
            ($txn:expr) => {{
                names.extend($txn.list_tables()?.map(|h| (h.name().to_owned(), false)));
                names.extend(
                    $txn.list_multimap_tables()?
                        .map(|h| (h.name().to_owned(), true)),
                );
            }};
        }
        match self {
            Self::Read(txn) => list!(txn),
            Self::Write(txn) => list!(txn),
        }
        Ok(names)
    }

    pub fn dump(
        &self,
        name: &str,
        raw: bool,
        emit: impl Fn(&str, String) -> CliResult<()>,
    ) -> CliResult<()> {
        self.visit(
            name,
            |schema, table| {
                for item in table.scan((Unbounded, Unbounded))? {
                    let (key, value) = item?;
                    emit(
                        &schema.key.format(key.value(), raw),
                        schema.value.format(value.value(), raw),
                    )?;
                }
                Ok(())
            },
            |schema, table| {
                for item in table.scan((Unbounded, Unbounded))? {
                    let (key, values) = item?;
                    let key = schema.key.format(key.value(), raw);
                    for value in values {
                        emit(&key, schema.value.format(value?.value(), raw))?;
                    }
                }
                Ok(())
            },
        )
    }

    fn visit<T>(
        &self,
        name: &str,
        mut normal: impl FnMut(&Schema, &dyn NormalScan) -> CliResult<T>,
        mut multi: impl FnMut(&Schema, &dyn MultimapScan) -> CliResult<T>,
    ) -> CliResult<T> {
        ensure_name(name)?;
        // Write-side opens create tables, so catalog membership must be checked first.
        let write_kind = match self {
            Self::Write(txn) if txn.list_tables()?.any(|h| h.name() == name) => Some(false),
            Self::Write(txn) if txn.list_multimap_tables()?.any(|h| h.name() == name) => Some(true),
            Self::Write(_) => return Err(CliError::TableNotFound(name.into())),
            Self::Read(_) => None,
        };

        macro_rules! access {
            ($txn:expr, $open:ident, $def:ident, $visitor:ident) => {{
                let definition = $def::<RawKey, RawValue>::new(name);
                let schema = Schema::probe().scoped(|| discovered_schema($txn.$open(definition)));
                schema.and_then(|schema| {
                    schema.access(|schema| $visitor(schema, &$txn.$open(definition)?))
                })
            }};
        }
        match self {
            Self::Read(txn) => match access!(txn, open_table, TableDefinition, normal) {
                Err(CliError::Table(TableError::TableIsMultimap(_))) => {
                    access!(txn, open_multimap_table, MultimapTableDefinition, multi)
                }
                result => result,
            },
            Self::Write(txn) if write_kind == Some(true) => {
                access!(txn, open_multimap_table, MultimapTableDefinition, multi)
            }
            Self::Write(txn) => access!(txn, open_table, TableDefinition, normal),
        }
    }
}

#[cfg(test)]
pub fn execute_select(
    db: &redb::Database,
    name: &str,
    condition: Option<&Condition>,
    order: Option<&OrderBy>,
    limit: Option<u64>,
    offset: Option<u64>,
    count: bool,
) -> CliResult<QueryResult> {
    select(
        &Snapshot::new(db, None)?,
        name,
        condition,
        order,
        limit,
        offset,
        count,
    )
}

pub fn select(
    snapshot: &Snapshot<'_>,
    name: &str,
    condition: Option<&Condition>,
    order: Option<&OrderBy>,
    limit: Option<u64>,
    offset: Option<u64>,
    count: bool,
) -> CliResult<QueryResult> {
    if let Some(condition) = condition {
        ensure_key(condition_column(condition))?;
    }
    if let Some(order) = order {
        ensure_key(&order.column)?;
    }
    let descending = !count && order.is_some_and(|o| o.direction == OrderDirection::Desc);
    let collect = || Selection {
        count,
        offset: offset.unwrap_or(0),
        limit,
        rows: Vec::new(),
        matched: 0,
    };
    snapshot.visit(
        name,
        |schema, table| {
            if count && condition.is_none() {
                return Ok(QueryResult::count_only(table.len()?));
            }
            let mut selection = collect();
            let plan = KeyRange::new(condition, schema)?;
            if !plan.empty && !selection.done() {
                let mut rows = table.scan(plan.bounds())?;
                while let Some(row) = if descending {
                    rows.next_back()
                } else {
                    rows.next()
                } {
                    let (key, value) = row?;
                    if plan.matches(key.value()) {
                        selection.push(schema, key.value(), || value.value());
                        if selection.done() {
                            break;
                        }
                    }
                }
            }
            Ok(selection.finish())
        },
        |schema, table| {
            if count && condition.is_none() {
                return Ok(QueryResult::count_only(table.len()?));
            }
            let mut selection = collect();
            let plan = KeyRange::new(condition, schema)?;
            if !plan.empty && !selection.done() {
                let mut keys = table.scan(plan.bounds())?;
                while let Some(entry) = if descending {
                    keys.next_back()
                } else {
                    keys.next()
                } {
                    let (key, mut values) = entry?;
                    if plan.matches(key.value()) {
                        if count {
                            selection.matched += values.len();
                            continue;
                        }
                        if selection.offset >= values.len() {
                            selection.offset -= values.len();
                            continue;
                        }
                        while let Some(value) = if descending {
                            values.next_back()
                        } else {
                            values.next()
                        } {
                            let value = value?;
                            selection.push(schema, key.value(), || value.value());
                            if selection.done() {
                                return Ok(selection.finish());
                            }
                        }
                    }
                }
            }
            Ok(selection.finish())
        },
    )
}

struct Selection {
    count: bool,
    offset: u64,
    limit: Option<u64>,
    rows: Vec<Vec<String>>,
    matched: u64,
}

impl Selection {
    fn done(&self) -> bool {
        !self.count
            && self
                .limit
                .is_some_and(|limit| self.rows.len() as u64 >= limit)
    }

    fn push<'a>(&mut self, schema: &Schema, key: &[u8], value: impl FnOnce() -> &'a [u8]) {
        if self.count {
            self.matched += 1;
        } else if self.offset > 0 {
            self.offset -= 1;
        } else {
            self.rows.push(vec![
                cell(schema.key.format(key, false)),
                cell(schema.value.format(value(), false)),
            ]);
        }
    }

    fn finish(self) -> QueryResult {
        if self.count {
            QueryResult::count_only(self.matched)
        } else {
            QueryResult::from_rows(self.rows)
        }
    }
}

type Bytes<'a> = std::borrow::Cow<'a, [u8]>;
#[derive(Default)]
struct KeyRange<'a> {
    lower: Option<(Bytes<'a>, bool)>,
    upper: Option<(Bytes<'a>, bool)>,
    exclude: Option<Bytes<'a>>,
    empty: bool,
}

impl<'a> KeyRange<'a> {
    fn new(condition: Option<&'a Condition>, schema: &Schema) -> CliResult<Self> {
        let mut plan = Self::default();
        let Some(condition) = condition else {
            return Ok(plan);
        };
        let encode = |literal: &'a crate::parser::ast::Literal| schema.key.encode(literal);
        match condition {
            Condition::Equals(_, value) => {
                let value = encode(value)?;
                plan.lower = Some((value.clone(), true));
                plan.upper = Some((value, true));
            }
            Condition::NotEquals(_, value) => plan.exclude = Some(encode(value)?),
            Condition::GreaterThan(_, value) => plan.lower = Some((encode(value)?, false)),
            Condition::GreaterEquals(_, value) => plan.lower = Some((encode(value)?, true)),
            Condition::LessThan(_, value) => plan.upper = Some((encode(value)?, false)),
            Condition::LessEquals(_, value) => plan.upper = Some((encode(value)?, true)),
            Condition::Between(_, start, end) => {
                let start = encode(start)?;
                let end = encode(end)?;
                plan.empty = RawKey::compare(&start, &end) == Ordering::Greater;
                plan.lower = Some((start, true));
                plan.upper = Some((end, true));
            }
        }
        Ok(plan)
    }

    fn bounds(&self) -> (Bound<&[u8]>, Bound<&[u8]>) {
        fn bound<'a>(item: &'a Option<(Bytes<'_>, bool)>) -> Bound<&'a [u8]> {
            match item {
                Some((bytes, true)) => Included(bytes.as_ref()),
                Some((bytes, false)) => Excluded(bytes.as_ref()),
                None => Unbounded,
            }
        }
        (bound(&self.lower), bound(&self.upper))
    }

    fn matches(&self, key: &[u8]) -> bool {
        self.exclude
            .as_deref()
            .is_none_or(|exclude| RawKey::compare(key, exclude) != Ordering::Equal)
    }
}

#[derive(serde::Serialize)]
pub struct TableReport<'a> {
    pub table: &'a str,
    kind: &'static str,
    key_type: String,
    key_width: Option<usize>,
    value_type: String,
    value_width: Option<usize>,
    rows: u64,
    tree_height: u32,
    leaf_pages: u64,
    branch_pages: u64,
    stored_bytes: u64,
    metadata_bytes: u64,
    fragmented_bytes: u64,
}

impl TableReport<'_> {
    pub fn text(self) -> String {
        let width = |width: Option<usize>| {
            width.map_or_else(
                || crate::lang::tr("变长", "variable").into(),
                |n| format!("{n} B"),
            )
        };
        local!("表 {}\n  类型 {}\n  键类型 {}（{}）\n  值类型 {}（{}）\n  行数 {}\n  树高度 {}\n  叶页 {}，分支页 {}\n  数据 {} B，元数据 {} B，碎片 {} B", "Table {}\n  Kind {}\n  Key {} ({})\n  Value {} ({})\n  Rows {}\n  Height {}\n  Leaf pages {}, branch pages {}\n  Data {} B, metadata {} B, fragmented {} B",
            cell(self.table.into()), self.kind, cell(self.key_type), width(self.key_width), cell(self.value_type), width(self.value_width), self.rows,
            self.tree_height, self.leaf_pages, self.branch_pages, self.stored_bytes, self.metadata_bytes, self.fragmented_bytes
        )
    }
}

pub fn table_report<'a>(snapshot: &Snapshot<'_>, name: &'a str) -> CliResult<TableReport<'a>> {
    let describe = |schema: &Schema, table: &dyn ReadableTableMetadata, kind| {
        let stats = table.stats()?;
        Ok(TableReport {
            table: name,
            kind,
            key_type: schema.key.name().into(),
            key_width: schema.key.width(),
            value_type: schema.value.name().into(),
            value_width: schema.value.width(),
            rows: table.len()?,
            tree_height: stats.tree_height(),
            leaf_pages: stats.leaf_pages(),
            branch_pages: stats.branch_pages(),
            stored_bytes: stats.stored_bytes(),
            metadata_bytes: stats.metadata_bytes(),
            fragmented_bytes: stats.fragmented_bytes(),
        })
    };
    snapshot.visit(
        name,
        |schema, table| describe(schema, table, "TABLE"),
        |schema, table| describe(schema, table, "MULTIMAP"),
    )
}

pub fn execute_describe(snapshot: &Snapshot<'_>, name: &str) -> CliResult<QueryResult> {
    Ok(QueryResult::with_message(
        table_report(snapshot, name)?.text(),
    ))
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{ddl, mutate};
    use crate::parser::ast::{DataType, Literal};
    use redb::Database;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_DB_ID: AtomicU64 = AtomicU64::new(1);

    fn temp_db_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "redb_cli_{}_{}_{}.redb",
            name,
            std::process::id(),
            NEXT_DB_ID.fetch_add(1, Ordering::Relaxed)
        ))
    }

    fn setup_users(path: &PathBuf) -> Database {
        let _ = fs::remove_file(path);
        let db = Database::create(path).unwrap();
        let txn = db.begin_write().unwrap();
        ddl::create_table(&txn, "users", &DataType::I64, &DataType::String_).unwrap();
        for (key, value) in [(1, "Alice"), (2, "Bob"), (3, "Charlie")] {
            mutate::insert(
                &txn,
                "users",
                &Literal::Int(key),
                &Literal::String(value.into()),
            )
            .unwrap();
        }
        txn.commit().unwrap();
        db
    }

    #[test]
    fn select_applies_where_order_limit_and_count() {
        let path = temp_db_path("query");
        let db = setup_users(&path);
        let condition = Condition::GreaterEquals("key".into(), Literal::Int(2));
        let order_by = OrderBy {
            column: "key".into(),
            direction: OrderDirection::Desc,
        };

        let rows = execute_select(
            &db,
            "users",
            Some(&condition),
            Some(&order_by),
            Some(1),
            None,
            false,
        )
        .unwrap();
        assert_eq!(
            rows.columns,
            vec![crate::lang::tr("键", "key"), crate::lang::tr("值", "value")]
        );
        assert_eq!(
            rows.rows,
            vec![vec!["3".to_string(), "Charlie".to_string()]]
        );

        let count = execute_select(&db, "users", Some(&condition), None, None, None, true).unwrap();
        assert_eq!(count.columns, vec![crate::lang::tr("行数", "rows")]);
        assert_eq!(count.rows, vec![vec!["2".to_string()]]);

        drop(db);
        let _ = fs::remove_file(path);
    }

    #[test]
    fn insert_can_participate_in_explicit_write_transaction() {
        let path = temp_db_path("txn");
        let _ = fs::remove_file(&path);
        let db = Database::create(&path).unwrap();
        let txn = db.begin_write().unwrap();
        ddl::create_table(&txn, "users", &DataType::I64, &DataType::String_).unwrap();
        mutate::insert(
            &txn,
            "users",
            &Literal::Int(1),
            &Literal::String("Alice".into()),
        )
        .unwrap();
        txn.commit().unwrap();

        let rows = execute_select(&db, "users", None, None, None, None, false).unwrap();
        assert_eq!(rows.rows, vec![vec!["1".to_string(), "Alice".to_string()]]);

        drop(db);
        let _ = fs::remove_file(path);
    }
    #[test]
    fn native_multimap_counts_pairs_and_pages_across_keys() {
        let path = temp_db_path("multi");
        let db = Database::create(&path).unwrap();
        let def = MultimapTableDefinition::<i16, u32>::new("tags");
        let txn = db.begin_write().unwrap();
        {
            let mut table = txn.open_multimap_table(def).unwrap();
            for i in 0..1500 {
                table.insert(-2, i).unwrap();
            }
            table.insert(8, 9).unwrap();
        }
        txn.commit().unwrap();
        let descending = OrderBy {
            column: "key".into(),
            direction: OrderDirection::Desc,
        };
        let result = execute_select(
            &db,
            "tags",
            None,
            Some(&descending),
            Some(2),
            Some(1),
            false,
        )
        .unwrap();
        assert_eq!(result.rows, [["-2", "1499"], ["-2", "1498"]]);
        let filter = Condition::Equals("key".into(), Literal::Int(-2));
        let count = execute_select(&db, "tags", Some(&filter), None, None, None, true).unwrap();
        assert_eq!(count.rows, [["1500"]]);
        let count = execute_select(&db, "tags", None, None, None, None, true).unwrap();
        assert_eq!(count.rows, [["1501"]]);
        let desc = execute_describe(&Snapshot::new(&db, None).unwrap(), "tags").unwrap();
        assert!(desc.message.unwrap().contains("MULTIMAP"));
        let txn = db.begin_write().unwrap();
        ddl::drop_table(&txn, "tags").unwrap();
        txn.commit().unwrap();
        drop(db);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn opaque_fixed_and_variable_columns_dump_without_writes() {
        let path = temp_db_path("opaque");
        let db = Database::create(&path).unwrap();
        let txn = db.begin_write().unwrap();
        {
            let mut table = txn
                .open_table(TableDefinition::<(u32, u32), [u8; 3]>::new("a.b"))
                .unwrap();
            for i in 0..1000 {
                table.insert((i, i), [1, 2, 255]).unwrap();
            }
            let mut multi = txn
                .open_multimap_table(MultimapTableDefinition::<&str, (u8, u8)>::new("multi"))
                .unwrap();
            multi.insert("x", (7, 9)).unwrap();
            let mut vars = txn
                .open_table(TableDefinition::<u32, Option<&str>>::new("vars"))
                .unwrap();
            vars.insert(1, Some("test")).unwrap();
        }
        txn.commit().unwrap();
        let condition = Condition::Equals("key".into(), Literal::Int(1));
        assert!(execute_select(&db, "a.b", Some(&condition), None, None, None, false).is_err());
        drop(db);
        let before = fs::read(&path).unwrap();
        let mut out = Vec::new();
        crate::engine::meta::inspect(&path, &[], true, false, false, &mut out).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert_eq!(text.matches("0x0102ff").count(), 1000);
        assert!(text.contains("(7, 9)"));
        assert!(text.contains("Option<&str>"));
        assert_eq!(before, fs::read(&path).unwrap());
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn write_snapshot_and_checked_conversions() {
        let path = temp_db_path("write");
        let db = Database::create(&path).unwrap();
        let txn = db.begin_write().unwrap();
        let key = Literal::Int(7);
        let bad = Literal::Int(256);
        assert!(mutate::insert(&txn, "missing", &key, &bad).is_err());
        assert_eq!(txn.list_tables().unwrap().count(), 0);
        ddl::create_table(&txn, "new", &DataType::I16, &DataType::U8).unwrap();
        assert!(mutate::insert(&txn, "new", &key, &bad).is_err());
        mutate::insert(&txn, "new", &key, &Literal::Int(255)).unwrap();
        let snapshot = Snapshot::Write(&txn);
        let rows = select(&snapshot, "new", None, None, None, None, false)
            .unwrap()
            .rows;
        assert_eq!(rows, [["7", "255"]]);
        let invalid = Condition::Equals("value".into(), key);
        assert!(mutate::delete(&txn, "new", &invalid).is_err());
        assert!(crate::engine::meta::execute_info(&db, Some(&txn)).is_ok());
        txn.abort().unwrap();
        assert_eq!(db.begin_read().unwrap().list_tables().unwrap().count(), 0);
        drop(db);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn native_readback_binary_and_wide_integers() {
        let path = temp_db_path("binary");
        let db = Database::create(&path).unwrap();
        let txn = db.begin_write().unwrap();
        ddl::create_table(&txn, "data", &DataType::U128, &DataType::Bytes).unwrap();
        let key = Literal::String(u128::MAX.to_string());
        mutate::insert(&txn, "data", &key, &Literal::String("0x00ff".into())).unwrap();
        txn.commit().unwrap();
        {
            let txn = db.begin_read().unwrap();
            let table = txn
                .open_table(TableDefinition::<u128, &[u8]>::new("data"))
                .unwrap();
            assert_eq!(table.get(u128::MAX).unwrap().unwrap().value(), &[0, 255]);
        }
        let filter = Condition::Equals("key".into(), key);
        let txn = db.begin_write().unwrap();
        mutate::delete(&txn, "data", &filter).unwrap();
        txn.commit().unwrap();
        assert!(execute_select(&db, "data", None, None, None, None, false)
            .unwrap()
            .rows
            .is_empty());
        drop(db);
        fs::remove_file(path).unwrap();
    }
    #[test]
    #[ignore = "manual release benchmark"]
    fn benchmark_indexed_queries() {
        use std::time::Instant;
        let path = temp_db_path("benchmark");
        let db = Database::create(&path).unwrap();
        let txn = db.begin_write().unwrap();
        let def = TableDefinition::<i64, i64>::new("bench");
        {
            let mut table = txn.open_table(def).unwrap();
            for i in 0..100_000 {
                table.insert(i, i).unwrap();
            }
        }
        txn.commit().unwrap();

        let condition = Condition::Equals("key".into(), Literal::Int(99_999));
        let desc = OrderBy {
            column: "key".into(),
            direction: OrderDirection::Desc,
        };
        let start = Instant::now();
        for _ in 0..1000 {
            let result =
                execute_select(&db, "bench", Some(&condition), None, None, None, false).unwrap();
            assert_eq!(result.rows, [["99999", "99999"]]);
        }
        eprintln!("1000 indexed lookups {:?}", start.elapsed());
        let start = Instant::now();
        for _ in 0..1000 {
            let result =
                execute_select(&db, "bench", None, Some(&desc), Some(10), None, false).unwrap();
            assert_eq!(result.rows.len(), 10);
            assert_eq!(result.rows[9][0], "99990");
        }
        eprintln!("1000 descending pages of 10 {:?}", start.elapsed());
        let start = Instant::now();
        for _ in 0..10 {
            let txn = db.begin_read().unwrap();
            let table = txn.open_table(def).unwrap();
            let mut matched = 0;
            for row in table.iter().unwrap() {
                let (key, _) = row.unwrap();
                if key.value() == 99_999 {
                    matched += 1;
                }
            }
            assert_eq!(matched, 1);
        }
        eprintln!(
            "10 native full scans for the same key {:?}",
            start.elapsed()
        );
        drop(db);
        fs::remove_file(path).unwrap();
    }
}
