use redb::{Database, WriteTransaction};
use std::path::PathBuf;

use crate::error::{CliError, CliResult};

/// 数据库会话管理
pub struct Session {
    db: Option<Database>,
    path: Option<PathBuf>,
    write_txn: Option<WriteTransaction>,
}

impl Session {
    pub fn new() -> Self {
        Session {
            db: None,
            path: None,
            write_txn: None,
        }
    }

    pub fn open(&mut self, path: &str) -> CliResult<()> {
        self.ensure_idle()?;
        if self.path.as_deref() != Some(std::path::Path::new(path)) {
            let db = Database::create(path)?;
            self.path = Some(PathBuf::from(path));
            self.db = Some(db);
        }
        println!(
            "{}",
            local!(
                "已连接到 {}",
                "Connected to {}",
                super::display::cell(self.filename().into())
            )
        );
        Ok(())
    }

    fn ensure_idle(&self) -> CliResult<()> {
        if self.has_active_write() {
            return Err(CliError::Engine(
                crate::lang::tr("请先 COMMIT 或 ROLLBACK。", "Run COMMIT or ROLLBACK first.")
                    .into(),
            ));
        }
        Ok(())
    }

    pub fn db(&self) -> CliResult<&Database> {
        self.db.as_ref().ok_or(CliError::NoDatabase)
    }

    pub fn db_mut(&mut self) -> CliResult<&mut Database> {
        self.ensure_idle()?;
        self.db.as_mut().ok_or(CliError::NoDatabase)
    }

    /// 返回仅文件名的提示符字符串
    pub fn prompt_name(&self) -> String {
        self.path
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .map(|n| format!("redb({})", super::display::cell(n.into())))
            .unwrap_or_else(|| "redb(no db)".to_string())
    }

    fn filename(&self) -> &str {
        self.path
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("unknown")
    }

    /// 开始写事务 (由 BEGIN 触发)
    pub fn begin_write(&mut self) -> CliResult<()> {
        if self.write_txn.is_some() {
            return Err(CliError::Engine(
                crate::lang::tr(
                    "已存在活动事务，请先 COMMIT 或 ROLLBACK。",
                    "Transaction already active. Run COMMIT or ROLLBACK first.",
                )
                .to_string(),
            ));
        }
        let db = self.db()?;
        let txn = db.begin_write()?;
        self.write_txn = Some(txn);
        println!(
            "{}",
            crate::lang::tr("写事务已开始。", "Write transaction started.")
        );
        Ok(())
    }

    pub fn write<T>(
        &self,
        operation: impl FnOnce(&WriteTransaction) -> CliResult<T>,
    ) -> CliResult<T> {
        if let Some(txn) = self.active_write() {
            return operation(txn);
        }
        let txn = self.db()?.begin_write()?;
        let result = operation(&txn)?;
        txn.commit()?;
        Ok(result)
    }

    pub fn commit(&mut self) -> CliResult<()> {
        match self.write_txn.take() {
            Some(txn) => {
                txn.commit()?;
                println!("{}", crate::lang::tr("事务已提交。", "Committed."));
                Ok(())
            }
            None => Err(CliError::Engine(
                crate::lang::tr("没有活动的事务可以提交。", "No transaction to commit.")
                    .to_string(),
            )),
        }
    }

    pub fn rollback(&mut self) -> CliResult<()> {
        match self.write_txn.take() {
            Some(txn) => {
                txn.abort()?;
                println!("{}", crate::lang::tr("事务已回滚。", "Rolled back."));
                Ok(())
            }
            None => Err(CliError::Engine(
                crate::lang::tr("没有活动的事务可以回滚。", "No transaction to roll back.")
                    .to_string(),
            )),
        }
    }

    pub fn has_active_write(&self) -> bool {
        self.write_txn.is_some()
    }

    pub fn active_write(&self) -> Option<&WriteTransaction> {
        self.write_txn.as_ref()
    }

    pub fn close(&mut self) -> CliResult<()> {
        if let Some(txn) = self.write_txn.take() {
            txn.abort()?;
        }
        self.db = None;
        self.path = None;
        Ok(())
    }
}
