use crate::engine::ddl;
use crate::engine::display::render_result;
use crate::engine::meta;
use crate::engine::mutate;
use crate::engine::query::{self, Snapshot};
use crate::engine::session::Session;
use crate::error::CliResult;
use crate::parser::ast::Statement;

pub struct Executor;

impl Executor {
    pub fn execute(session: &mut Session, stmt: &Statement) -> CliResult<()> {
        let snapshot = || Snapshot::new(session.db()?, session.active_write());
        let (result, mode) = match stmt {
            Statement::DotOpen(path) => return session.open(path),
            Statement::DotInfo { output_mode } => (
                meta::execute_info(session.db()?, session.active_write())?,
                output_mode,
            ),
            Statement::DotCompact { output_mode } => {
                (meta::execute_compact(session.db_mut()?)?, output_mode)
            }
            Statement::ShowTables { output_mode } => {
                (meta::execute_show_tables(&snapshot()?)?, output_mode)
            }
            Statement::Describe { table, output_mode } => {
                (query::execute_describe(&snapshot()?, table)?, output_mode)
            }
            Statement::CreateTable {
                name,
                key_type,
                value_type,
                output_mode,
            } => (
                session.write(|txn| ddl::create_table(txn, name, key_type, value_type))?,
                output_mode,
            ),
            Statement::DropTable { name, output_mode } => (
                session.write(|txn| ddl::drop_table(txn, name))?,
                output_mode,
            ),
            Statement::Select {
                table,
                condition,
                order_by,
                limit,
                offset,
                count_only,
                output_mode,
            } => (
                query::select(
                    &snapshot()?,
                    table,
                    condition.as_ref(),
                    order_by.as_ref(),
                    *limit,
                    *offset,
                    *count_only,
                )?,
                output_mode,
            ),
            Statement::Insert {
                table,
                key,
                value,
                output_mode,
            } => (
                session.write(|txn| mutate::insert(txn, table, key, value))?,
                output_mode,
            ),
            Statement::Delete {
                table,
                condition,
                output_mode,
            } => (
                session.write(|txn| mutate::delete(txn, table, condition))?,
                output_mode,
            ),
            Statement::Begin => return session.begin_write(),
            Statement::Commit => return session.commit(),
            Statement::Rollback => return session.rollback(),
            Statement::Help | Statement::DotHelp => {
                crate::cli::guide::help("");
                return Ok(());
            }
            Statement::Clear => {
                print!("\x1b[2J\x1b[1;1H");
                return Ok(());
            }
            Statement::Exit => return Ok(()),
        };
        println!("{}", render_result(&result, *mode));
        Ok(())
    }
}
