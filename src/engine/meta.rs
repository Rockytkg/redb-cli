use std::io::Write;
use std::path::Path;

use redb::{Database, ReadableDatabase, WriteTransaction};

use super::query::{QueryResult, Snapshot};
use crate::error::CliResult;

pub fn execute_show_tables(snapshot: &Snapshot<'_>) -> CliResult<QueryResult> {
    let mut names = snapshot.table_names()?;
    names.sort_unstable();
    Ok(QueryResult {
        columns: vec!["表名".into(), "类型".into()],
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
    Ok(QueryResult::with_message(format!(
        "普通表 {normal}，Multimap 表 {multi}，共 {} 张表\n树高度 {}，已分配页 {}，页大小 {} B\n数据 {} B，元数据 {} B，碎片 {} B",
        normal + multi, stats.tree_height(), stats.allocated_pages(), stats.page_size(),
        stats.stored_bytes(), stats.metadata_bytes(), stats.fragmented_bytes()
    )))
}

pub fn execute_compact(db: &mut Database) -> CliResult<QueryResult> {
    Ok(QueryResult::with_message(if db.compact()? {
        "数据库压缩完成，已回收碎片空间。".into()
    } else {
        "数据库无需进一步压缩。".into()
    }))
}

/// Inspect an existing file without creating it or initiating recovery.
pub fn inspect(path: &Path, dump: bool, raw: bool, out: &mut impl Write) -> CliResult<()> {
    let db = Database::builder().open_read_only(path)?;
    let snapshot = Snapshot::Read(db.begin_read()?);
    let mut names = snapshot.table_names()?;
    names.sort_unstable();
    writeln!(
        out,
        "文件大小 {} B，用户表 {}",
        path.metadata()?.len(),
        names.len()
    )?;
    for (name, _) in names {
        let description = super::query::execute_describe(&snapshot, &name)?;
        writeln!(out, "{}", description.message.unwrap_or_default())?;
        if dump {
            snapshot.dump(&name, raw, out)?;
        }
    }
    out.flush()?;
    Ok(())
}
