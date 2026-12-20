use super::{completer::Question, guide};
use crate::engine::query::Snapshot;
use crate::lang::{tr, Language};
use rustyline::error::ReadlineError;
use rustyline::history::DefaultHistory;
use rustyline::{CompletionType, Config, Editor, EventHandler, KeyEvent};

use crate::cli::completer::ReplHelper;
use crate::engine::executor::Executor;
use crate::engine::session::Session;
use crate::parser::ast::Statement;
use crate::parser::sql::parse_sql;

pub struct Repl {
    session: Session,
    editor: Editor<ReplHelper, DefaultHistory>,
    running: bool,
    question: Question,
    dirty: bool,
}

impl Repl {
    pub fn new() -> Self {
        let config = Config::builder()
            .completion_type(CompletionType::List)
            .build();
        let mut editor =
            Editor::with_config(config).expect(tr("无法创建行编辑器", "Cannot create editor"));
        let question = Question::default();
        editor.bind_sequence(
            KeyEvent::from('?'),
            EventHandler::Conditional(Box::new(question.clone())),
        );
        editor.set_helper(Some(ReplHelper::default()));
        Repl {
            session: Session::new(),
            editor,
            running: true,
            question,
            dirty: true,
        }
    }

    pub fn open_on_start(&mut self, path: &str) -> bool {
        match self.session.open(path) {
            Ok(()) => true,
            Err(error) => {
                eprintln!("{path}: {error}");
                false
            }
        }
    }

    fn refresh_tables(&mut self) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        let mut tables = self
            .session
            .db()
            .and_then(|db| Snapshot::new(db, self.session.active_write())?.table_names())
            .unwrap_or_default();
        tables.retain(|(name, _)| !name.chars().any(char::is_control));
        tables.sort_unstable();
        self.editor.helper_mut().unwrap().guide.tables = tables
            .into_iter()
            .map(|(n, m)| (guide::identifier(&n), m))
            .collect();
    }

    pub fn run(&mut self) {
        println!("redb-cli v{} (redb 4.x)", env!("CARGO_PKG_VERSION"));
        println!(
            "{}",
            tr(
                "Tab 补全 · ? 上下文帮助 · .help 命令列表 · .lang en English · EXIT 退出",
                "Tab complete · ? context help · .help commands · .lang zh 中文 · EXIT quit"
            )
        );
        let mut resume: Option<(String, usize)> = None;
        while self.running {
            self.refresh_tables();
            let base = self.session.prompt_name();
            let current_prompt = if self.session.has_active_write() {
                format!("{}(txn)# ", base)
            } else {
                format!("{}> ", base)
            };

            let input = match resume.take() {
                Some((line, pos)) => self
                    .editor
                    .readline_with_initial(&current_prompt, line.split_at(pos)),
                None => self.editor.readline(&current_prompt),
            };
            match input {
                Ok(line) => {
                    let line = line.trim();
                    if line.is_empty() {
                        continue;
                    }
                    self.editor.add_history_entry(line).ok();
                    self.process_line(line);
                }
                Err(ReadlineError::Interrupted) => {
                    if let Some((line, pos)) = self.question.0.lock().unwrap().take() {
                        self.editor.helper().unwrap().guide.explain(&line[..pos]);
                        resume = Some((line, pos));
                    } else {
                        println!("^C");
                    }
                    continue;
                }
                Err(ReadlineError::Eof) => {
                    println!("\n{}", tr("再见！", "Bye!"));
                    break;
                }
                Err(err) => {
                    eprintln!("Readline: {err}");
                    break;
                }
            }
        }
        let _ = self.session.close();
    }

    fn process_line(&mut self, line: &str) {
        if let Some(prefix) = line.strip_suffix('?') {
            if guide::wants_help(prefix) {
                self.editor.helper().unwrap().guide.explain(prefix);
                return;
            }
        }
        if line.starts_with('.') {
            self.process_dot_command(line);
            return;
        }

        let statements = match parse_sql(line) {
            Ok(stmts) => stmts,
            Err(e) => {
                eprintln!("{}: {}", tr("解析错误", "Parse error"), e);
                return;
            }
        };

        for stmt in &statements {
            if let Statement::Exit = stmt {
                println!("{}", tr("再见！", "Bye!"));
                self.running = false;
                return;
            }
            self.dirty |= matches!(
                stmt,
                Statement::CreateTable { .. }
                    | Statement::DropTable { .. }
                    | Statement::Rollback
                    | Statement::Commit
                    | Statement::DotOpen(_)
            );
            match Executor::execute(&mut self.session, stmt) {
                Ok(()) => {}
                Err(e) => {
                    eprintln!("{e}");
                }
            }
        }
    }

    fn process_dot_command(&mut self, line: &str) {
        let (cmd, arg) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let arg = arg.trim();
        let output_mode = crate::parser::ast::OutputMode::Table;
        let stmt = match cmd.to_ascii_lowercase().as_str() {
            ".help" => return guide::help(arg),
            ".lang" => {
                match arg.to_ascii_lowercase().as_str() {
                    "zh" => Language::Zh.activate(),
                    "en" => Language::En.activate(),
                    _ => return eprintln!(".lang zh | en"),
                }
                return println!("{}", tr("已切换到中文", "Language set to English"));
            }
            ".open" if !arg.is_empty() => {
                self.dirty = true;
                Statement::DotOpen(arg.into())
            }
            ".open" => return eprintln!(".open <path>"),
            ".close" if arg.is_empty() => {
                if self.session.has_active_write() {
                    return eprintln!(
                        "{}",
                        tr("请先 COMMIT 或 ROLLBACK。", "Run COMMIT or ROLLBACK first.")
                    );
                }
                self.dirty = true;
                return match self.session.close() {
                    Ok(()) => println!("{}", tr("连接已关闭", "Disconnected")),
                    Err(e) => eprintln!("{e}"),
                };
            }
            ".tables" if arg.is_empty() => Statement::ShowTables { output_mode },
            ".info" if arg.is_empty() => Statement::DotInfo { output_mode },
            ".compact" if arg.is_empty() => Statement::DotCompact { output_mode },
            _ => {
                return eprintln!(
                    "{} {cmd} · .help",
                    tr("未知命令或无效参数", "Unknown command or invalid arguments")
                )
            }
        };
        if let Err(error) = Executor::execute(&mut self.session, &stmt) {
            eprintln!("{error}");
        }
    }
}
