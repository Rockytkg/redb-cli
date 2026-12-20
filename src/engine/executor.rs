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
                Self::print_help_static();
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

    pub fn print_help_static() {
        println!(
            r#"
redb-cli — 类 SQL 语法的 redb 嵌入式数据库命令行工具 (redb 4.x)

数据库命令:
  .open <路径>            打开（自动创建）redb 数据库文件
  .info                   显示数据库统计信息
  .tables                 列出所有表（等同 SHOW TABLES）
  .compact                压缩数据库（事务外）
  .help                   显示本帮助

表管理 (DDL):
  SHOW TABLES;                    列出所有表
  DESCRIBE <表名>;                 查看表结构（键/值类型、行数）
  DESC <表名>;                     同上（简写）
  CREATE TABLE <表名> (<键类型>, <值类型>);
  DROP TABLE <表名>;               删除表

数据查询 (DML):
  SELECT * FROM <表名> [LIMIT <n>] [OFFSET <n>];
  SELECT COUNT(*) FROM <表名>;
  SELECT * FROM <表名>\G                  使用纵向输出（MariaDB/MySQL 风格）
  SELECT * FROM <表名> WHERE key = <值>;
  SELECT * FROM <表名> WHERE key BETWEEN <v1> AND <v2>;
  SELECT * FROM <表名> ORDER BY key [ASC|DESC];

数据写入 (DML):
  INSERT INTO <表名> VALUES (<键>, <值>);
  DELETE FROM <表名> WHERE key = <值>;

支持的数据类型 (redb 4.x):
  ┌─ 键类型（均可作为 Key）─────────────────┐
  │ I32, I64, U32, U64, I16, U16, I8, U8  │
  │ I128, U128, BOOL, STRING, CHAR, UNIT  │
  │ STR_KEY(&str), BYTES_KEY(&[u8])       │
  ├─ 仅值类型（不能作为键）─────────────────┤
  │ F32, F64(FLOAT)                       │
  └────────────────────────────────────────┘

事务命令:
  BEGIN;           开始写事务
  COMMIT;          提交事务
  ROLLBACK;        回滚事务

工具命令:
  HELP;            显示本帮助
  CLEAR;           清屏
  EXIT; / QUIT;    退出程序
"#
        );
    }
}
