use super::guide::{open_path, protected, wants_help, Guide};
use rustyline::{
    completion::{Completer, Pair},
    highlight::{CmdKind, Highlighter, MatchingBracketHighlighter},
    hint::{Hint, Hinter, HistoryHinter},
    validate::{ValidationContext, ValidationResult, Validator},
    Cmd, ConditionalEventHandler, Context, Event, EventContext, Helper, RepeatCount, Result,
};
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
pub struct Question(pub Arc<Mutex<Option<(String, usize)>>>);

impl ConditionalEventHandler for Question {
    fn handle(&self, _: &Event, _: RepeatCount, _: bool, ctx: &EventContext) -> Option<Cmd> {
        let before = &ctx.line()[..ctx.pos()];
        if !wants_help(before) {
            return None;
        }
        *self.0.lock().unwrap() = Some((ctx.line().into(), ctx.pos()));
        // End only the editor cycle. The REPL restores both halves of the buffer.
        Some(Cmd::Interrupt)
    }
}

#[derive(Default)]
pub struct ReplHelper {
    pub guide: Guide,
    brackets: MatchingBracketHighlighter,
}

impl Completer for ReplHelper {
    type Candidate = Pair;
    fn complete(&self, line: &str, pos: usize, _: &Context<'_>) -> Result<(usize, Vec<Pair>)> {
        let Some(before) = line.get(..pos) else {
            return Ok((0, vec![]));
        };
        if let Some(path) = open_path(before) {
            return Ok(path_candidates(path, pos));
        }
        let choices = self.guide.choices(before);
        let mut words = choices.words;
        if choices.ready && before.len() == choices.start {
            words.retain(|s| *s != "\\G");
        }
        let unique = words.len() == 1;
        Ok((
            choices.start,
            words
                .into_iter()
                .map(|word| {
                    let mut replacement = word.to_owned();
                    if unique && pos == line.len() && !matches!(word, "(" | "\\G") {
                        replacement.push(' ');
                    }
                    Pair {
                        display: word.into(),
                        replacement,
                    }
                })
                .collect(),
        ))
    }
}

pub enum Suggestion {
    Insert(String),
    Guide(String),
}

impl Hint for Suggestion {
    fn display(&self) -> &str {
        match self {
            Self::Insert(text) | Self::Guide(text) => text,
        }
    }
    fn completion(&self) -> Option<&str> {
        match self {
            Self::Insert(text) => Some(text),
            Self::Guide(_) => None,
        }
    }
}

impl Hinter for ReplHelper {
    type Hint = Suggestion;
    fn hint(&self, line: &str, pos: usize, ctx: &Context<'_>) -> Option<Suggestion> {
        if pos != line.len() || line.trim().is_empty() || protected(line).is_some() {
            return None;
        }
        let choices = self.guide.choices(line);
        let prefix = &line[choices.start..];
        if let [word] = choices.words.as_slice() {
            // Right-arrow only appends. Case-sensitive table names may need
            // a full replacement, which is handled by Tab.
            if *word != "\\G"
                && word.len() > prefix.len()
                && (choices.label.is_none() || word.starts_with(prefix))
            {
                let gap = if prefix.is_empty() && line.ends_with(['*', ')', '`']) && *word != ")" {
                    " "
                } else {
                    ""
                };
                return Some(Suggestion::Insert(format!(
                    "{gap}{}",
                    &word[prefix.len()..]
                )));
            }
        }
        if let Some(text) = HistoryHinter::new().hint(line, pos, ctx) {
            return Some(Suggestion::Insert(text));
        }
        if !prefix.is_empty() || open_path(line).is_some_and(|path| !path.is_empty()) {
            return None;
        }
        if let Some(label) = choices.label {
            return Some(Suggestion::Guide(format!(" {label}")));
        }
        if choices.words.len() > 1 {
            let count = choices.words.len().min(4);
            let more = if count < choices.words.len() {
                " …"
            } else {
                ""
            };
            return Some(Suggestion::Guide(format!(
                " [{}{more}]",
                choices.words[..count].join(" | ")
            )));
        }
        None
    }
}
impl Highlighter for ReplHelper {
    fn highlight<'l>(&self, line: &'l str, pos: usize) -> std::borrow::Cow<'l, str> {
        self.brackets.highlight(line, pos)
    }
    fn highlight_char(&self, line: &str, pos: usize, forced: CmdKind) -> bool {
        self.brackets.highlight_char(line, pos, forced)
    }
    fn highlight_hint<'h>(&self, hint: &'h str) -> std::borrow::Cow<'h, str> {
        format!("\x1b[2m{hint}\x1b[0m").into()
    }
}
impl Validator for ReplHelper {
    fn validate(&self, ctx: &mut ValidationContext<'_>) -> Result<ValidationResult> {
        use crate::parser::lexer::{Lexer, Token};
        let mut depth = 0;
        if !ctx.input().trim_start().starts_with('.') {
            for token in Lexer::new(ctx.input()) {
                match token {
                    Ok(Token::LParen) => depth += 1,
                    Ok(Token::RParen) => depth -= 1,
                    Err(_) => break,
                    _ => {}
                }
            }
        }
        Ok(if depth > 0 {
            ValidationResult::Incomplete
        } else {
            ValidationResult::Valid(None)
        })
    }
}
impl Helper for ReplHelper {}

// .open consumes the whole argument verbatim, including spaces. Shell-style
// escaping from FilenameCompleter would change the actual file name.
fn path_candidates(path: &str, pos: usize) -> (usize, Vec<Pair>) {
    let (dir, partial) = path.split_at(path.rfind(std::path::is_separator).map_or(0, |i| i + 1));
    let mut matches = Vec::new();
    if let Ok(entries) = std::fs::read_dir(if dir.is_empty() { "." } else { dir }) {
        for entry in entries.flatten() {
            let Ok(mut name) = entry.file_name().into_string() else {
                continue;
            };
            if !name.starts_with(partial)
                || name.chars().any(char::is_control)
                || name.starts_with('.') && !partial.starts_with('.')
            {
                continue;
            }
            if entry.path().is_dir() {
                name.push(std::path::MAIN_SEPARATOR);
            }
            matches.push(Pair {
                display: name.clone(),
                replacement: name,
            });
        }
    }
    matches.sort_unstable_by(|a, b| a.display.cmp(&b.display));
    (pos - partial.len(), matches)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustyline::history::DefaultHistory;

    #[test]
    fn completion_uses_cursor_and_safe_unicode_boundaries() {
        let helper = ReplHelper::default();
        let history = DefaultHistory::new();
        let ctx = Context::new(&history);
        let (_, results) = helper.complete("sel * FROM t", 3, &ctx).unwrap();
        assert_eq!(results[0].replacement, "SELECT");
        assert!(helper.complete("中文", 1, &ctx).unwrap().1.is_empty());
        assert_eq!(
            helper.hint("SEL", 3, &ctx).unwrap().completion(),
            Some("ECT")
        );
        assert!(helper.hint("SEL", 2, &ctx).is_none());
        let hint = helper.hint("SELECT ", 7, &ctx).unwrap();
        assert!(hint.display().contains("COUNT(*)"));
        assert_eq!(hint.completion(), None);
    }

    #[test]
    fn path_completion_preserves_spaces() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::File::create(dir.path().join("data 订单.redb")).unwrap();
        let path = dir.path().join("data 订");
        let path = path.to_str().unwrap();
        let (start, results) = path_candidates(path, path.len());
        assert_eq!(&path[start..], "data 订");
        assert_eq!(results[0].replacement, "data 订单.redb");
    }
}
