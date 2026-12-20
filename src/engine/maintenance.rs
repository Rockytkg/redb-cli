use std::{fs::File, io, path::Path};

use redb::Database;
use tempfile::NamedTempFile;

use crate::error::{CliError, CliResult};

/// Lock the exact file descriptor being copied, even if the source path is replaced.
fn copy_locked(path: &Path, target: &mut File) -> CliResult<u64> {
    let mut source = File::open(path)?;
    source.try_lock_shared().map_err(io::Error::from)?;
    let metadata = source.metadata()?;
    if !metadata.is_file() || metadata.len() == 0 {
        return Err(CliError::Engine(
            crate::lang::tr("需要非空的数据库文件", "Expected a non-empty database file").into(),
        ));
    }
    let size = io::copy(&mut source, target)?;
    if size != metadata.len() {
        return Err(CliError::Engine(
            crate::lang::tr("复制期间文件大小发生变化", "File size changed during copy").into(),
        ));
    }
    Ok(size)
}

/// Stage beside the destination so publication stays on the same filesystem.
pub fn write_new<T>(
    dest: &Path,
    write: impl FnOnce(&mut NamedTempFile) -> CliResult<T>,
) -> CliResult<T> {
    if dest.try_exists()? {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            crate::lang::tr("目标已存在，拒绝覆盖", "Destination already exists"),
        )
        .into());
    }
    let parent = dest.parent().unwrap_or(Path::new("."));
    let mut copy = NamedTempFile::new_in(parent)?;
    let result = write(&mut copy)?;
    copy.as_file().sync_all()?;
    // The destination may have appeared after try_exists().
    copy.persist_noclobber(dest).map_err(|err| err.error)?;
    #[cfg(unix)]
    File::open(if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    })?
    .sync_all()?;
    Ok(result)
}

pub fn backup(path: &Path, dest: &Path) -> CliResult<()> {
    let size = write_new(dest, |target| {
        let size = copy_locked(path, target.as_file_mut())?;
        // Validate the copied bytes using a read-only redb backend.
        drop(Database::builder().open_read_only(target.path())?);
        Ok(size)
    })?;
    eprintln!(
        "{}",
        local!("备份完成，{size} B", "Backup complete, {size} B")
    );
    Ok(())
}

pub fn check(path: &Path) -> CliResult<()> {
    // redb can write during open and integrity checks, even for a clean database.
    let mut copy = tempfile::tempfile()?;
    copy_locked(path, &mut copy)?;
    let mut db = Database::builder()
        .set_repair_callback(|session| session.abort())
        .create_file(copy)?;
    if !db.check_integrity()? {
        return Err(CliError::Engine(
            crate::lang::tr(
                "完整性校验失败，源文件未修改",
                "Integrity check failed. Source unchanged.",
            )
            .into(),
        ));
    }
    eprintln!(
        "{}",
        crate::lang::tr("完整性校验通过", "Integrity check passed")
    );
    Ok(())
}
