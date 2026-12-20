use rustyline::error::ReadlineError;
use rustyline::history::DefaultHistory;
use rustyline::Editor;

use crate::cli::completer::ReplHelper;
use crate::engine::executor::Executor;
use crate::engine::session::Session;
use crate::parser::ast::Statement;
use crate::parser::sql::parse_sql;

pub struct Repl {
    session: Session,
    editor: Editor<ReplHelper, DefaultHistory>,
    running: bool,
}

impl Repl {
    pub fn new() -> Self {
        let mut editor = Editor::new().expect("无法创建行编辑器");
        editor.set_helper(Some(ReplHelper::new()));
        Repl {
            session: Session::new(),
            editor,
            running: true,
        }
    }

    pub fn open_on_start(&mut self, path: &str) -> bool {
        match self.session.open(path) {
            Ok(()) => true,
            Err(error) => {
                eprintln!("打开文件错误 '{path}'，{error}");
                false
            }
        }
    }

    pub fn run(&mut self) {
        println!("redb-cli v0.1.0 (redb 4.x)");
        println!("输入 .help 或 HELP; 查看帮助。");
        println!("输入 EXIT; 或 QUIT; 退出。\n");

        while self.running {
            let base = self.session.prompt_name();
            let current_prompt = if self.session.has_active_write() {
                format!("{}(txn)> ", base)
            } else {
                format!("{}> ", base)
            };

            match self.editor.readline(&current_prompt) {
                Ok(line) => {
                    let line = line.trim();
                    if line.is_empty() {
                        continue;
                    }
                    self.editor.add_history_entry(line).ok();
                    self.process_line(line);
                }
                Err(ReadlineError::Interrupted) => {
                    println!("^C");
                    continue;
                }
                Err(ReadlineError::Eof) => {
                    println!("\n再见！");
                    break;
                }
                Err(err) => {
                    eprintln!("Readline 错误: {:?}", err);
                    break;
                }
            }
        }
        let _ = self.session.close();
    }

    fn process_line(&mut self, line: &str) {
        if line.starts_with('.') {
            self.process_dot_command(line);
            return;
        }

        let statements = match parse_sql(line) {
            Ok(stmts) => stmts,
            Err(e) => {
                eprintln!("解析错误: {}", e);
                return;
            }
        };

        for stmt in &statements {
            if let Statement::Exit = stmt {
                println!("再见！");
                self.running = false;
                return;
            }
            match Executor::execute(&mut self.session, stmt) {
                Ok(()) => {}
                Err(e) => {
                    eprintln!("错误: {}", e);
                }
            }
        }
    }

    fn process_dot_command(&mut self, line: &str) {
        let (cmd, arg) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let output_mode = crate::parser::ast::OutputMode::Table;
        let stmt = match cmd.to_ascii_lowercase().as_str() {
            ".open" if !arg.trim().is_empty() => Statement::DotOpen(arg.trim().into()),
            ".open" => return eprintln!("用法 .open <文件路径>"),
            ".tables" => Statement::ShowTables { output_mode },
            ".info" => Statement::DotInfo { output_mode },
            ".compact" => Statement::DotCompact { output_mode },
            ".help" => Statement::DotHelp,
            _ => return eprintln!("未知命令 {cmd}。输入 .help 查看可用命令。"),
        };
        if let Err(error) = Executor::execute(&mut self.session, &stmt) {
            eprintln!("错误 {error}");
        }
    }
}
