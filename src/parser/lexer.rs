/// Token types produced by the lexer.
#[derive(Debug, Clone, PartialEq)]
pub enum Token {
    // Keywords
    Select,
    From,
    Where,
    Insert,
    Into,
    Values,
    Delete,
    Create,
    Drop,
    Table,
    Show,
    Tables,
    Describe,
    Desc,
    And,
    Or,
    Order,
    By,
    Asc,
    Limit,
    Offset,
    Between,
    Count,
    Not,
    Null,
    Set,
    Help,
    Clear,
    Exit,
    Quit,
    Begin,
    Commit,
    Rollback,
    Compact,

    // Dot commands
    DotOpen,
    DotInfo,
    DotCompact,
    DotHelp,

    // Symbols
    Semicolon,
    Comma,
    LParen,
    RParen,
    Star,
    Eq,
    Neq,
    Lt,
    Le,
    Gt,
    Ge,
    Dot,
    VerticalTerminator,

    // Literals
    Ident(String),
    StringLit(String),
    IntLit(i64),
    FloatLit(f64),
    Eof,
}

/// Lexer: converts a SQL string into a stream of tokens.
pub struct Lexer<'a> {
    input: &'a str,
    pos: usize,
}

impl<'a> Lexer<'a> {
    pub fn new(input: &'a str) -> Self {
        Lexer { input, pos: 0 }
    }

    fn current(&self) -> Option<char> {
        self.input[self.pos..].chars().next()
    }
    fn advance(&mut self) {
        if let Some(ch) = self.current() {
            self.pos += ch.len_utf8();
        }
    }
    fn peek(&self) -> Option<char> {
        self.input[self.pos..].chars().nth(1)
    }

    fn skip_whitespace(&mut self) {
        while let Some(ch) = self.current() {
            if ch.is_whitespace() {
                self.advance();
            } else if ch == '-' && self.peek() == Some('-') {
                self.advance();
                self.advance();
                while let Some(c) = self.current() {
                    if c == '\n' {
                        break;
                    }
                    self.advance();
                }
            } else {
                break;
            }
        }
    }

    fn read_ident_or_keyword(&mut self) -> Token {
        let start = self.pos;
        while let Some(ch) = self.current() {
            if ch.is_alphanumeric() || ch == '_' {
                self.advance();
            } else {
                break;
            }
        }
        let word = &self.input[start..self.pos];
        Self::match_keyword(word)
    }

    fn match_keyword(word: &str) -> Token {
        match word.to_ascii_uppercase().as_str() {
            "SELECT" => Token::Select,
            "FROM" => Token::From,
            "WHERE" => Token::Where,
            "INSERT" => Token::Insert,
            "INTO" => Token::Into,
            "VALUES" => Token::Values,
            "DELETE" => Token::Delete,
            "CREATE" => Token::Create,
            "DROP" => Token::Drop,
            "TABLE" => Token::Table,
            "SHOW" => Token::Show,
            "TABLES" => Token::Tables,
            "DESCRIBE" => Token::Describe,
            "DESC" => Token::Desc,
            "AND" => Token::And,
            "OR" => Token::Or,
            "ORDER" => Token::Order,
            "BY" => Token::By,
            "ASC" => Token::Asc,
            "LIMIT" => Token::Limit,
            "OFFSET" => Token::Offset,
            "BETWEEN" => Token::Between,
            "COUNT" => Token::Count,
            "NOT" => Token::Not,
            "NULL" => Token::Null,
            "SET" => Token::Set,
            "HELP" => Token::Help,
            "CLEAR" => Token::Clear,
            "EXIT" => Token::Exit,
            "QUIT" => Token::Quit,
            "BEGIN" => Token::Begin,
            "COMMIT" => Token::Commit,
            "ROLLBACK" => Token::Rollback,
            "COMPACT" => Token::Compact,
            "TRUE" => Token::IntLit(1),
            "FALSE" => Token::IntLit(0),
            _ => Token::Ident(word.to_string()),
        }
    }

    fn read_string(&mut self) -> Result<Token, String> {
        let quote = self.current().unwrap();
        self.advance();
        let mut s = String::new();
        while let Some(ch) = self.current() {
            if ch == quote {
                self.advance();
                if self.current() == Some(quote) {
                    s.push(quote);
                    self.advance();
                    continue;
                }
                return Ok(Token::StringLit(s));
            }
            if ch == '\\' {
                self.advance();
                if let Some(esc) = self.current() {
                    let ch = match esc {
                        'n' => '\n',
                        't' => '\t',
                        'r' => '\r',
                        '\\' => '\\',
                        '\'' => '\'',
                        '"' => '"',
                        c => {
                            s.push('\\');
                            c
                        }
                    };
                    s.push(ch);
                    self.advance();
                    continue;
                }
            }
            s.push(ch);
            self.advance();
        }
        Err(crate::lang::tr("字符串未闭合", "Unterminated string literal").to_string())
    }

    fn read_number(&mut self) -> Result<Token, String> {
        let start = self.pos;
        let mut is_float = false;
        if self.current() == Some('-') {
            self.advance();
        }
        while let Some(ch) = self.current() {
            if ch.is_ascii_digit() {
                self.advance();
            } else if ch == '.' && !is_float {
                is_float = true;
                self.advance();
            } else {
                break;
            }
        }
        let num = &self.input[start..self.pos];
        if is_float {
            num.parse::<f64>()
                .ok()
                .filter(|n| n.is_finite())
                .map(Token::FloatLit)
                .ok_or_else(|| local!("无效浮点数 {num}", "Invalid float {num}"))
        } else {
            match num.parse::<i64>() {
                Ok(value) => Ok(Token::IntLit(value)),
                Err(_) if num.parse::<i128>().is_ok() || num.parse::<u128>().is_ok() => {
                    Ok(Token::StringLit(num.to_owned()))
                }
                Err(_) => Err(local!("无效整数 {num}", "Invalid integer {num}")),
            }
        }
    }

    fn read_dot_command(&mut self) -> Token {
        self.advance();
        let start = self.pos;
        while let Some(ch) = self.current() {
            if ch.is_alphanumeric() || ch == '_' {
                self.advance();
            } else {
                break;
            }
        }
        let cmd = &self.input[start..self.pos];
        match cmd.to_lowercase().as_str() {
            "open" => Token::DotOpen,
            "info" => Token::DotInfo,
            "compact" => Token::DotCompact,
            "help" => Token::DotHelp,
            _ => Token::Ident(format!(".{}", cmd)),
        }
    }

    fn next_token_internal(&mut self) -> Result<Token, String> {
        self.skip_whitespace();
        let ch = match self.current() {
            Some(c) => c,
            None => return Ok(Token::Eof),
        };

        if ch == '.' && self.peek().is_some_and(|c| c.is_alphabetic()) {
            return Ok(self.read_dot_command());
        }

        match ch {
            ';' => {
                self.advance();
                Ok(Token::Semicolon)
            }
            ',' => {
                self.advance();
                Ok(Token::Comma)
            }
            '(' => {
                self.advance();
                Ok(Token::LParen)
            }
            ')' => {
                self.advance();
                Ok(Token::RParen)
            }
            '*' => {
                self.advance();
                Ok(Token::Star)
            }
            '=' => {
                self.advance();
                Ok(Token::Eq)
            }
            '!' => {
                self.advance();
                if self.current() == Some('=') {
                    self.advance();
                    Ok(Token::Neq)
                } else {
                    Err(crate::lang::tr("意外的字符 !", "Unexpected character '!'").to_string())
                }
            }
            '<' => {
                self.advance();
                if self.current() == Some('=') {
                    self.advance();
                    Ok(Token::Le)
                } else if self.current() == Some('>') {
                    self.advance();
                    Ok(Token::Neq)
                } else {
                    Ok(Token::Lt)
                }
            }
            '>' => {
                self.advance();
                if self.current() == Some('=') {
                    self.advance();
                    Ok(Token::Ge)
                } else {
                    Ok(Token::Gt)
                }
            }
            '.' => {
                self.advance();
                Ok(Token::Dot)
            }
            '\\' => {
                self.advance();
                if self.current() == Some('G') || self.current() == Some('g') {
                    self.advance();
                    Ok(Token::VerticalTerminator)
                } else {
                    Err(crate::lang::tr(
                        "未知反斜杠命令，请使用 \\G",
                        "Unexpected backslash command. Did you mean \\G?",
                    )
                    .to_string())
                }
            }
            '\'' | '"' => self.read_string(),
            '`' => match self.read_string()? {
                Token::StringLit(name) if !name.is_empty() => Ok(Token::Ident(name)),
                _ => Err(crate::lang::tr("表名不能为空", "Table name cannot be empty").into()),
            },
            c if c.is_alphabetic() || c == '_' => Ok(self.read_ident_or_keyword()),
            c if c.is_ascii_digit() || c == '-' => self.read_number(),
            _ => Err(local!("意外的字符 {}", "Unexpected character: '{}'", ch)),
        }
    }
}

impl Iterator for Lexer<'_> {
    type Item = Result<Token, String>;
    fn next(&mut self) -> Option<Self::Item> {
        match self.next_token_internal() {
            Ok(Token::Eof) => None,
            Ok(tok) => Some(Ok(tok)),
            Err(e) => Some(Err(e)),
        }
    }
}

#[cfg(test)]
pub fn tokenize(input: &str) -> Result<Vec<Token>, String> {
    Lexer::new(input).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn borrowed_utf8_and_checked_numbers() {
        assert_eq!(
            tokenize("`订单.详情` '中''文'").unwrap(),
            [
                Token::Ident("订单.详情".into()),
                Token::StringLit("中'文".into())
            ]
        );
        assert!(tokenize("-").is_err());
        assert!(tokenize(&format!("{}0", u128::MAX)).is_err());
        assert_eq!(
            tokenize(&u128::MAX.to_string()).unwrap(),
            [Token::StringLit(u128::MAX.to_string())]
        );
    }

    #[test]
    fn test_basic_tokens() {
        let tokens = tokenize("SELECT * FROM my_table").unwrap();
        assert_eq!(tokens.len(), 4);
        assert_eq!(tokens[0], Token::Select);
        assert_eq!(tokens[1], Token::Star);
        assert_eq!(tokens[2], Token::From);
    }

    #[test]
    fn test_string_literal() {
        let tokens = tokenize("'hello world'").unwrap();
        assert_eq!(tokens.len(), 1);
    }

    #[test]
    fn test_keywords_case_insensitive() {
        let tokens = tokenize("select * from tbl").unwrap();
        assert_eq!(tokens.len(), 4);
    }
}
