use crate::lang::tr;
use crate::parser::{
    ast::DataType,
    lexer::{
        Lexer,
        Token::{self, *},
    },
};

const COMMANDS: &[(&str,&str,&str)] = &[
    (".open <path>", "打开或创建数据库", "Open or create a database"),
    (".close", "关闭数据库（先结束事务）", "Disconnect after ending the transaction"),
    (".info", "数据库统计", "Database statistics"),
    (".tables", "列出所有表", "List tables"),
    (".compact", "压缩数据库", "Compact database"),
    (".lang zh|en", "切换语言", "Switch language"),
    (".help [command]", "查看命令帮助", "Show command help"),
    ("SHOW TABLES", "列出所有表", "List tables"),
    ("DESCRIBE <table>", "查看表结构和统计", "Show schema and statistics"),
    ("DESC <table>", "查看表结构和统计", "Describe table"),
    ("SELECT *|COUNT(*) FROM <table> [WHERE key ...] [ORDER BY key [ASC|DESC]] [LIMIT n] [OFFSET n]", "查询或计数", "Read or count rows"),
    ("INSERT INTO <table> VALUES (<key>, <value>)", "写入或覆盖", "Insert or replace"),
    ("DELETE FROM <table> WHERE key = <key>", "按键删除", "Delete by key"),
    ("CREATE TABLE <name> (<key_type>, <value_type>)", "创建表", "Create table"),
    ("DROP TABLE <table>", "删除表", "Drop table"),
    ("BEGIN", "开始写事务", "Begin write transaction"),
    ("COMMIT", "提交事务", "Commit transaction"),
    ("ROLLBACK", "回滚事务", "Roll back transaction"),
    ("HELP", "帮助", "Show help"),
    ("CLEAR", "清屏", "Clear screen"),
    ("EXIT", "退出，回滚未提交事务", "Exit and roll back pending writes"),
    ("QUIT", "退出", "Exit"),
];

fn starts(text: &str, prefix: &str) -> bool {
    text.get(..prefix.len())
        .is_some_and(|part| part.eq_ignore_ascii_case(prefix))
}

pub fn help(prefix: &str) {
    let mut found = false;
    for &(syntax, zh, en) in COMMANDS {
        if starts(syntax, prefix) {
            println!("  {syntax:<34}  {}", tr(zh, en));
            found = true;
        }
    }
    if !found {
        println!("{}", tr("没有匹配命令", "No matching command"));
    }
    if prefix.is_empty() || starts("SELECT", prefix) {
        println!("  WHERE key = | != | < | <= | > | >= <value>  /  WHERE key BETWEEN <a> AND <b>");
        println!(
            "{}",
            tr(
                "  Tab 补全，? 查看下一步，\\G 纵向显示，Ctrl+C 取消输入",
                "  Tab completes, ? lists choices, \\G prints vertically, Ctrl+C cancels input"
            )
        );
    }
    if prefix.is_empty() || starts("CREATE", prefix) {
        println!("  {}", DataType::ALIASES.join(" "));
    }
}

// Return the start of an unclosed quote or a comment. SQL doubles delimiters
// and also allows backslash escapes.
pub fn protected(line: &str) -> Option<(usize, char)> {
    let mut it = line.char_indices().peekable();
    let mut quote = None;
    while let Some((i, ch)) = it.next() {
        match quote {
            Some((_, '-')) => {
                if ch == '\n' {
                    quote = None
                }
            }
            Some(_) if ch == '\\' => {
                it.next();
            }
            Some((_, q)) if q == ch => {
                if it.next_if(|(_, c)| *c == ch).is_none() {
                    quote = None
                }
            }
            None if matches!(ch, '\'' | '"' | '`') => quote = Some((i, ch)),
            None if ch == '-' && it.next_if(|(_, c)| *c == '-').is_some() => quote = Some((i, ch)),
            _ => {}
        }
    }
    quote
}

pub fn open_path(line: &str) -> Option<&str> {
    let (cmd, path) = line.trim_start().split_once(char::is_whitespace)?;
    cmd.eq_ignore_ascii_case(".open").then(|| path.trim_start())
}

pub fn wants_help(before: &str) -> bool {
    if let Some(path) = open_path(before) {
        return path.is_empty();
    }
    protected(before).is_none()
}

pub fn identifier(name: &str) -> String {
    let mut tokens = Lexer::new(name);
    if matches!(tokens.next(),Some(Ok(Ident(ref s))) if s==name) {
        name.to_owned()
    } else {
        format!("`{}`", name.replace('\\', "\\\\").replace('`', "``"))
    }
}

#[derive(Default)]
pub struct Guide {
    pub tables: Vec<(String, bool)>,
}

pub struct Choices<'a> {
    pub start: usize,
    pub words: Vec<&'a str>,
    pub label: Option<&'static str>,
    pub ready: bool,
}

impl Guide {
    pub fn choices(&self, line: &str) -> Choices<'_> {
        let mut result = Choices {
            start: line.len(),
            words: vec![],
            label: None,
            ready: false,
        };
        let start = match protected(line) {
            Some((i, '`')) => i,
            Some(_) => return result,
            None => line
                .trim_end_matches(|c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | '\\'))
                .len(),
        };
        result.start = start;
        let prefix = &line[start..];
        let head = &line[..start];
        let command = head.trim();
        if let Some(path) = open_path(line) {
            result.label = Some(tr("<文件路径>", "<path>"));
            result.ready = !path.is_empty();
            result.start = line.len();
            return result;
        }
        if command.eq_ignore_ascii_case(".lang") {
            result.words = vec!["zh", "en"];
        } else if command.eq_ignore_ascii_case(".help") {
            result.words = commands();
            result.ready = true;
        } else if head.trim_start().starts_with('.') {
            result.ready = matches!(
                command.to_ascii_lowercase().as_str(),
                ".lang zh" | ".lang en" | ".close" | ".tables" | ".info" | ".compact"
            ) && prefix.is_empty();
        } else {
            let mut tokens = vec![];
            for token in Lexer::new(head) {
                match token {
                    Ok(Semicolon | VerticalTerminator) => tokens.clear(),
                    Ok(t) => tokens.push(t),
                    Err(_) => return result,
                }
            }
            self.sql(&tokens, &mut result);
        }
        result.words.retain(|w| {
            starts(w, prefix) || w.strip_prefix('`').is_some_and(|s| starts(s, prefix))
        });
        result
    }

    fn sql<'a>(&'a self, t: &[Token], out: &mut Choices<'a>) {
        let finish = |out: &mut Choices<'a>, options: &[&'static str]| {
            out.ready = true;
            out.words.extend_from_slice(options);
            out.words.push("\\G");
        };
        match t {
            [] => out.words = commands(),
            [Select] => out.words = vec!["*", "COUNT(*)"],
            [Select, Star] | [Select, Count, LParen, Star, RParen] => out.words.push("FROM"),
            [Insert] => out.words.push("INTO"),
            [Delete] => out.words.push("FROM"),
            [Create | Drop] => out.words.push("TABLE"),
            [Show] => out.words.push("TABLES"),
            [Describe | Desc]
            | [Drop, Table]
            | [Insert, Into]
            | [Delete, From]
            | [Select, .., From] => {
                let write = matches!(t.first(), Some(Insert | Delete));
                out.words.extend(
                    self.tables
                        .iter()
                        .filter(|(_, multi)| !write || !*multi)
                        .map(|(s, _)| s.as_str()),
                );
                out.label = Some(tr("<表名>", "<table>"));
            }
            [Insert, Into, Ident(_)] => out.words.push("VALUES"),
            [Create, Table] => out.label = Some(tr("<新表名>", "<new table>")),
            [Create, Table, Ident(_)] | [Insert, .., Values] => out.words.push("("),
            [Create, .., LParen] | [Create, .., Comma] => {
                let key = matches!(t.last(), Some(LParen));
                out.words
                    .extend(DataType::ALIASES.iter().copied().filter(|s| {
                        !key || !matches!(
                            DataType::from_str(s),
                            Some(DataType::F32 | DataType::F64)
                        )
                    }));
            }
            [Create | Insert, .., LParen, _] => out.words.push(","),
            [Create | Insert, .., Comma, _] => out.words.push(")"),
            [Delete, From, Ident(_)] => out.words.push("WHERE"),
            [Select | Delete, .., Where] | [Select, .., Order, By] => out.words.push("key"),
            [Delete, .., Where, Ident(_)] => out.words.push("="),
            [Select, .., Where, Ident(_)] => {
                out.words = vec!["=", "!=", "<", "<=", ">", ">=", "BETWEEN"]
            }
            [Select, .., Between, _] => out.words.push("AND"),
            [Select | Delete, .., Eq | Neq | Lt | Le | Gt | Ge | Between | And]
            | [Insert, .., Comma | LParen] => out.label = Some(tr("<值>", "<value>")),
            [Select, .., Order] => out.words.push("BY"),
            [Select, .., Order, By, Ident(_)] => finish(out, &["ASC", "DESC", "LIMIT", "OFFSET"]),
            [Select, .., Asc | Desc] => finish(out, &["LIMIT", "OFFSET"]),
            [Select, .., Limit | Offset] => {
                out.label = Some(tr("<非负整数>", "<non-negative integer>"))
            }
            [Select, .., Limit, IntLit(_)] => finish(out, &["OFFSET"]),
            [Select, .., From, Ident(_)] => finish(out, &["WHERE", "ORDER BY", "LIMIT", "OFFSET"]),
            [Select, .., Eq | Neq | Lt | Le | Gt | Ge | And, _] => {
                finish(out, &["ORDER BY", "LIMIT", "OFFSET"])
            }
            [Show, Tables]
            | [Describe | Desc, Ident(_)]
            | [Drop, Table, Ident(_)]
            | [Create | Insert, .., RParen]
            | [Delete, .., Eq, _]
            | [Select, .., Offset, IntLit(_)]
            | [Compact] => finish(out, &[]),
            [Begin | Commit | Rollback | Help | Clear | Exit | Quit] => out.ready = true,
            _ => {}
        }
    }

    pub fn explain(&self, line: &str) {
        let options = self.choices(line);
        if line[..options.start].trim().is_empty() {
            return help(&line[options.start..]);
        }
        if let Some(label) = options.label {
            println!("  {label}");
        }
        for word in options.words.iter().take(50) {
            let detail = match *word {
                "WHERE" => tr("按键筛选", "Filter by key"),
                "ORDER BY" => tr("按键排序", "Sort by key"),
                "LIMIT" => tr("限制行数", "Limit rows"),
                "OFFSET" => tr("跳过行数", "Skip rows"),
                "ASC" => tr("升序", "Ascending"),
                "DESC" => tr("降序", "Descending"),
                "BETWEEN" => tr("闭区间", "Inclusive range"),
                "\\G" => tr("纵向显示", "Vertical output"),
                "COUNT(*)" => tr("统计行数", "Count rows"),
                "*" => tr("显示键和值", "Show keys and values"),
                _ => "",
            };
            println!("  {word:<14} {detail}");
        }
        if options.words.len() > 50 {
            println!("  … (+{})", options.words.len() - 50);
        }
        if options.ready && options.start == line.len() {
            println!("  <cr>  {}", tr("执行命令", "Execute command"));
        } else if options.words.is_empty() && options.label.is_none() {
            println!(
                "{}",
                tr(
                    "没有匹配项，输入 .help 查看语法",
                    "No match. See .help for syntax"
                )
            );
        }
    }
}

fn commands() -> Vec<&'static str> {
    COMMANDS
        .iter()
        .map(|(s, _, _)| s.split_ascii_whitespace().next().unwrap())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contextual_syntax_and_types() {
        let guide = Guide::default();
        let choices = |s: &str| guide.choices(s).words;
        assert_eq!(choices("se"), ["SELECT"]);
        assert_eq!(choices("SHOW TABLES; select count(*) "), ["FROM"]);
        assert_eq!(
            choices("select * from users where key between 'a;b' "),
            ["AND"]
        );
        assert_eq!(choices("SELECT * FROM users ORDER BY "), ["key"]);
        assert_eq!(choices("DELETE FROM users WHERE key "), ["="]);
        assert!(!choices("CREATE TABLE t (").contains(&"F32"));
        assert!(choices("CREATE TABLE t (I64, ").contains(&"F32"));
        assert_eq!(choices(".lang e"), ["en"]);
        assert!(guide.choices("SELECT * FROM t LIMIT 2 ").ready);
        assert!(!guide.choices("SELECT * FROM t WHERE ").ready);
    }

    #[test]
    fn preserve_names_and_exclude_read_only_tables_from_mutations() {
        let guide = Guide {
            tables: vec![(identifier("中文 表"), false), (identifier("SELECT"), true)],
        };
        assert_eq!(guide.choices("select * from 中").words, ["`中文 表`"]);
        assert_eq!(guide.choices("describe `SEL").words, ["`SELECT`"]);
        assert_eq!(guide.choices("insert into ").words, ["`中文 表`"]);
        for name in ["a`b", "x\\name", "SELECT", "中 文", "normal"] {
            assert_eq!(
                crate::parser::lexer::tokenize(&identifier(name)).unwrap(),
                vec![Ident(name.into())]
            );
        }
    }

    #[test]
    fn question_mark_respects_quoted_input() {
        for prefix in [
            "INSERT INTO t VALUES (1,'abc''d",
            "SELECT * FROM `中",
            "-- comment",
            "SELECT \"a",
            " .open tmp/test",
        ] {
            assert!(!wants_help(prefix), "{prefix}");
        }
        for prefix in [
            "SELECT ",
            " .open ",
            "SELECT * FROM `a` ",
            "-- ignored\nSHOW ",
        ] {
            assert!(wants_help(prefix));
        }
    }
}
