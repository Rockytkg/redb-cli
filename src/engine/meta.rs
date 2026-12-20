use std::io::Write;
use std::path::Path;

use redb::{Database, ReadableDatabase, WriteTransaction};

use super::query::{QueryResult, Snapshot};
use crate::error::CliResult;

pub fn execute_show_tables(snapshot: &Snapshot<'_>) -> CliResult<QueryResult> {
    let mut names = snapshot.table_names()?;
    names.sort_unstable();
    Ok(QueryResult {
        columns: vec![
            crate::lang::tr("表名", "table").into(),
            crate::lang::tr("类型", "kind").into(),
        ],
        rows: names
            .into_iter()
            .map(|(name, multi)| {
                vec![
                    super::display::cell(name),
                    if multi { "MULTIMAP" } else { "TABLE" }.into(),
                ]
            })
            .collect(),
        message: None,
    })
}

pub fn execute_info(db: &Database, active: Option<&WriteTransaction>) -> CliResult<QueryResult> {
    let owned;
    let txn = if let Some(txn) = active {
        txn
    } else {
        owned = db.begin_write()?;
        &owned
    };
    let normal = txn.list_tables()?.count();
    let multi = txn.list_multimap_tables()?.count();
    let stats = txn.stats()?;
    Ok(QueryResult::with_message(local!("普通表 {normal}，Multimap 表 {multi}，共 {} 张表\n树高度 {}，已分配页 {}，页大小 {} B\n数据 {} B，元数据 {} B，碎片 {} B", "Tables {normal}, multimap {multi}, total {}\nHeight {}, allocated pages {}, page size {} B\nData {} B, metadata {} B, fragmented {} B",
        normal + multi, stats.tree_height(), stats.allocated_pages(), stats.page_size(),
        stats.stored_bytes(), stats.metadata_bytes(), stats.fragmented_bytes()
    )))
}

pub fn execute_compact(db: &mut Database) -> CliResult<QueryResult> {
    Ok(QueryResult::with_message(if db.compact()? {
        crate::lang::tr("数据库压缩完成，已回收碎片空间。", "Database compacted.").into()
    } else {
        crate::lang::tr("数据库无需进一步压缩。", "No further compaction needed.").into()
    }))
}

#[derive(serde::Serialize)]
#[serde(tag = "event", rename_all = "lowercase")]
enum Event<'a> {
    Database {
        file_bytes: u64,
        tables: usize,
        selected: usize,
    },
    Table(super::query::TableReport<'a>),
    Row {
        table: &'a str,
        key: &'a str,
        value: &'a str,
    },
}

impl Event<'_> {
    fn write(&self, out: &mut impl Write) -> CliResult<()> {
        serde_json::to_writer(&mut *out, self).map_err(std::io::Error::from)?;
        writeln!(out)?;
        Ok(())
    }
}

/// Validate the complete filter before emitting any output.
pub fn inspect(
    path: &Path,
    tables: &[String],
    dump: bool,
    raw: bool,
    jsonl: bool,
    out: &mut impl Write,
) -> CliResult<()> {
    let db = Database::builder().open_read_only(path)?;
    let snapshot = Snapshot::Read(db.begin_read()?);
    let mut names = snapshot.table_names()?;
    let total = names.len();
    if !tables.is_empty() {
        let mut wanted: std::collections::BTreeSet<_> = tables.iter().map(String::as_str).collect();
        names.retain(|(name, _)| wanted.remove(name.as_str()));
        if let Some(missing) = wanted.first() {
            return Err(crate::error::CliError::TableNotFound(super::display::cell(
                (*missing).into(),
            )));
        }
    }
    names.sort_unstable();
    let file_bytes = path.metadata()?.len();
    if jsonl {
        Event::Database {
            file_bytes,
            tables: total,
            selected: names.len(),
        }
        .write(out)?;
    } else {
        writeln!(
            out,
            "{}",
            local!(
                "文件大小 {file_bytes} B，用户表 {total}",
                "File size {file_bytes} B, user tables {total}"
            )
        )?;
    }
    for (name, _) in names {
        let report = super::query::table_report(&snapshot, &name)?;
        if jsonl {
            Event::Table(report).write(out)?;
        } else {
            writeln!(out, "{}", report.text())?;
        }
        if dump {
            let writer = std::cell::RefCell::new(&mut *out);
            snapshot.dump(&name, raw, |key, value| {
                let out = &mut **writer.borrow_mut();
                if jsonl {
                    Event::Row {
                        table: &name,
                        key,
                        value: &value,
                    }
                    .write(out)
                } else {
                    writeln!(out, "{key:?}\t{value:?}")?;
                    Ok(())
                }
            })?;
        }
    }
    out.flush()?;
    Ok(())
}
