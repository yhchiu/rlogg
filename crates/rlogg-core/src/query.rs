//! Compiled searches: one pattern, or a boolean combination of several.

use crate::lines::BitSet;
use grep_matcher::{LineMatchKind, Matcher};
use grep_regex::{ErrorKind, RegexMatcher, RegexMatcherBuilder};
use memchr::{memchr, memchr_iter, memrchr};
use std::fmt;
use std::ops::Range;

/// Upper bound for highlighted spans in one line, to keep drawing fast.
const MAX_SPANS: usize = 10_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueryOptions {
    pub case_sensitive: bool,
    /// Treat patterns as regular expressions rather than plain text.
    pub regex: bool,
    /// Parse `"a" and not ("b" or "c")` instead of using the text as one pattern.
    pub boolean: bool,
    /// Match the lines that the query would otherwise leave out.
    pub inverse: bool,
}

impl Default for QueryOptions {
    fn default() -> Self {
        QueryOptions {
            case_sensitive: false,
            regex: true,
            boolean: false,
            inverse: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueryError(String);

impl fmt::Display for QueryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for QueryError {}

fn error<T>(message: impl Into<String>) -> Result<T, QueryError> {
    Err(QueryError(message.into()))
}

#[derive(Debug)]
enum Pattern {
    /// Runs over a whole block at once and skips to lines that may match.
    Fast(RegexMatcher),
    /// Look-around and back-references, tested line by line.
    Fancy(fancy_regex::Regex),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Expr {
    /// Index into `Query::patterns`.
    Pattern(usize),
    Not(Box<Expr>),
    And(Box<Expr>, Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
}

#[derive(Debug)]
pub struct Query {
    patterns: Vec<Pattern>,
    expr: Expr,
    /// Patterns whose occurrences explain a match, so they are worth showing.
    shown: Vec<usize>,
}

impl Query {
    pub fn new(text: &str, options: QueryOptions) -> Result<Self, QueryError> {
        if text.is_empty() {
            return error("the pattern is empty");
        }
        let (texts, mut expr) = if options.boolean {
            parse_boolean(text)?
        } else {
            (vec![text.to_owned()], Expr::Pattern(0))
        };
        let patterns = texts
            .iter()
            .map(|t| Pattern::new(t, options))
            .collect::<Result<_, _>>()?;
        if options.inverse {
            expr = Expr::Not(Box::new(expr));
        }
        let mut shown = Vec::new();
        collect_shown(&expr, true, &mut shown);
        Ok(Query {
            patterns,
            expr,
            shown,
        })
    }

    /// Finds the matching lines of `text`, which holds whole UTF-8 lines.
    /// Returned numbers are relative to the first line of `text`.
    pub fn matching_lines(&self, text: &[u8]) -> BitSet {
        self.eval(&self.expr, text)
    }

    fn eval(&self, expr: &Expr, text: &[u8]) -> BitSet {
        match expr {
            Expr::Pattern(i) => self.patterns[*i].matching_lines(text),
            Expr::Not(a) => self.eval(a, text).complement(count_lines(text)),
            Expr::And(a, b) => {
                let a = self.eval(a, text);
                if a.is_empty() {
                    return a;
                }
                a.intersection(&self.eval(b, text))
            }
            Expr::Or(a, b) => self.eval(a, text).union(&self.eval(b, text)),
        }
    }

    pub fn is_match(&self, line: &str) -> bool {
        self.is_line_match(&self.expr, line)
    }

    fn is_line_match(&self, expr: &Expr, line: &str) -> bool {
        match expr {
            Expr::Pattern(i) => self.patterns[*i].is_match(line),
            Expr::Not(a) => !self.is_line_match(a, line),
            Expr::And(a, b) => self.is_line_match(a, line) && self.is_line_match(b, line),
            Expr::Or(a, b) => self.is_line_match(a, line) || self.is_line_match(b, line),
        }
    }

    /// Byte ranges of the occurrences in `line`, sorted and without overlaps.
    /// Patterns that are only negated have none.
    pub fn spans(&self, line: &str) -> Vec<Range<usize>> {
        let mut spans = Vec::new();
        for &i in &self.shown {
            self.patterns[i].spans(line, &mut spans);
        }
        spans.sort_unstable_by_key(|s| (s.start, s.end));
        spans.dedup_by(|next, kept| {
            let overlaps = next.start < kept.end;
            if overlaps {
                kept.end = kept.end.max(next.end);
            }
            overlaps
        });
        spans
    }
}

fn collect_shown(expr: &Expr, positive: bool, shown: &mut Vec<usize>) {
    match expr {
        Expr::Pattern(i) if positive => shown.push(*i),
        Expr::Pattern(_) => {}
        Expr::Not(a) => collect_shown(a, !positive, shown),
        Expr::And(a, b) | Expr::Or(a, b) => {
            collect_shown(a, positive, shown);
            collect_shown(b, positive, shown);
        }
    }
}

fn count_lines(text: &[u8]) -> usize {
    let partial = !text.is_empty() && !text.ends_with(b"\n");
    memchr_iter(b'\n', text).count() + usize::from(partial)
}

fn trim_cr(line: &[u8]) -> &[u8] {
    line.strip_suffix(b"\r").unwrap_or(line)
}

impl Pattern {
    fn new(text: &str, options: QueryOptions) -> Result<Self, QueryError> {
        let fast = RegexMatcherBuilder::new()
            .case_insensitive(!options.case_sensitive)
            .fixed_strings(!options.regex)
            .multi_line(true)
            .crlf(true)
            // Bounds the memory that each search thread uses for its automaton.
            .dfa_size_limit(8 << 20)
            .build(text);
        let fast_error = match fast {
            Ok(matcher) => return Ok(Pattern::Fast(matcher)),
            Err(e) => e,
        };
        if matches!(fast_error.kind(), ErrorKind::Regex(_)) && options.regex {
            let fancy = fancy_regex::RegexBuilder::new(text)
                .case_insensitive(!options.case_sensitive)
                .build();
            if let Ok(regex) = fancy {
                return Ok(Pattern::Fancy(regex));
            }
        }
        error(fast_error.to_string())
    }

    fn matching_lines(&self, text: &[u8]) -> BitSet {
        let mut found = BitSet::default();
        let (mut pos, mut line) = (0, 0);
        match self {
            Pattern::Fast(matcher) => {
                while pos < text.len() {
                    let (at, confirmed) = match matcher.find_candidate_line(&text[pos..]) {
                        Ok(Some(LineMatchKind::Confirmed(i))) => (pos + i, true),
                        Ok(Some(LineMatchKind::Candidate(i))) => (pos + i, false),
                        Ok(None) => break,
                        Err(never) => unreachable!("{never}"),
                    };
                    if at == text.len() && text.ends_with(b"\n") {
                        // An empty match after the last line ending is not in any line.
                        break;
                    }
                    let start = memrchr(b'\n', &text[pos..at]).map_or(pos, |i| pos + i + 1);
                    let end = memchr(b'\n', &text[at..]).map_or(text.len(), |i| at + i);
                    line += memchr_iter(b'\n', &text[pos..start]).count();
                    if confirmed || matcher.is_match(&text[start..end]) == Ok(true) {
                        found.insert(line);
                    }
                    line += 1;
                    pos = end + 1;
                }
            }
            Pattern::Fancy(_) => {
                while pos < text.len() {
                    let end = memchr(b'\n', &text[pos..]).map_or(text.len(), |i| pos + i);
                    let content = String::from_utf8_lossy(trim_cr(&text[pos..end]));
                    if self.is_match(&content) {
                        found.insert(line);
                    }
                    line += 1;
                    pos = end + 1;
                }
            }
        }
        found
    }

    fn is_match(&self, line: &str) -> bool {
        match self {
            Pattern::Fast(matcher) => matcher.is_match(line.as_bytes()) == Ok(true),
            // Running into the backtracking limit counts as no match.
            Pattern::Fancy(regex) => regex.is_match(line).unwrap_or(false),
        }
    }

    fn spans(&self, line: &str, spans: &mut Vec<Range<usize>>) {
        let limit = spans.len() + MAX_SPANS;
        match self {
            Pattern::Fast(matcher) => {
                let result = matcher.find_iter(line.as_bytes(), |m| {
                    if !m.is_empty() {
                        spans.push(m.start()..m.end());
                    }
                    spans.len() < limit
                });
                debug_assert!(result.is_ok());
            }
            Pattern::Fancy(regex) => spans.extend(
                regex
                    .find_iter(line)
                    .map_while(Result::ok)
                    .map(|m| m.range())
                    .filter(|r| !r.is_empty())
                    .take(MAX_SPANS),
            ),
        }
    }
}

/// Parses quoted patterns joined with `and`, `or`, `not` and parentheses.
/// `not` binds tightest, then `and`, then `or`.
fn parse_boolean(text: &str) -> Result<(Vec<String>, Expr), QueryError> {
    let tokens = tokenize(text)?;
    let mut parser = Parser {
        tokens: tokens.into_iter().peekable(),
        patterns: Vec::new(),
    };
    let expr = parser.or()?;
    match parser.tokens.next() {
        None => Ok((parser.patterns, expr)),
        Some(token) => error(format!("expected \"and\" or \"or\" before {token}")),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Token {
    Pattern(String),
    And,
    Or,
    Not,
    Open,
    Close,
}

impl fmt::Display for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Token::Pattern(p) => write!(f, "\"{p}\""),
            Token::And => f.write_str("\"and\""),
            Token::Or => f.write_str("\"or\""),
            Token::Not => f.write_str("\"not\""),
            Token::Open => f.write_str("\"(\""),
            Token::Close => f.write_str("\")\""),
        }
    }
}

fn tokenize(text: &str) -> Result<Vec<Token>, QueryError> {
    let mut tokens = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            c if c.is_whitespace() => {}
            '(' => tokens.push(Token::Open),
            ')' => tokens.push(Token::Close),
            '!' => tokens.push(Token::Not),
            '"' => {
                let mut pattern = String::new();
                loop {
                    match chars.next() {
                        None => return error("a closing quote is missing"),
                        Some('"') => break,
                        // Only \" is special here. Other escapes belong to the pattern.
                        Some('\\') if chars.peek() == Some(&'"') => {
                            pattern.push('"');
                            chars.next();
                        }
                        Some('\\') => {
                            pattern.push('\\');
                            pattern.extend(chars.next());
                        }
                        Some(c) => pattern.push(c),
                    }
                }
                if pattern.is_empty() {
                    return error("the pattern is empty");
                }
                tokens.push(Token::Pattern(pattern));
            }
            _ => {
                let mut word = String::from(c);
                while let Some(c) = chars.next_if(|c| !c.is_whitespace() && !"()!\"".contains(*c)) {
                    word.push(c);
                }
                tokens.push(match word.to_ascii_lowercase().as_str() {
                    "and" | "&&" | "&" => Token::And,
                    "or" | "||" | "|" => Token::Or,
                    "not" => Token::Not,
                    _ => return error(format!("put patterns in quotes: \"{word}\"")),
                });
            }
        }
    }
    Ok(tokens)
}

struct Parser {
    tokens: std::iter::Peekable<std::vec::IntoIter<Token>>,
    patterns: Vec<String>,
}

impl Parser {
    fn or(&mut self) -> Result<Expr, QueryError> {
        let mut left = self.and()?;
        while self.tokens.next_if_eq(&Token::Or).is_some() {
            left = Expr::Or(Box::new(left), Box::new(self.and()?));
        }
        Ok(left)
    }

    fn and(&mut self) -> Result<Expr, QueryError> {
        let mut left = self.not()?;
        while self.tokens.next_if_eq(&Token::And).is_some() {
            left = Expr::And(Box::new(left), Box::new(self.not()?));
        }
        Ok(left)
    }

    fn not(&mut self) -> Result<Expr, QueryError> {
        let mut negate = false;
        while self.tokens.next_if_eq(&Token::Not).is_some() {
            negate = !negate;
        }
        let expr = match self.tokens.next() {
            Some(Token::Pattern(pattern)) => {
                self.patterns.push(pattern);
                Expr::Pattern(self.patterns.len() - 1)
            }
            Some(Token::Open) => {
                let expr = self.or()?;
                if self.tokens.next_if_eq(&Token::Close).is_none() {
                    return error("a closing parenthesis is missing");
                }
                expr
            }
            Some(token) => return error(format!("expected a pattern before {token}")),
            None => return error("a pattern is missing at the end"),
        };
        Ok(if negate {
            Expr::Not(Box::new(expr))
        } else {
            expr
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "open eth1\r\nclose eth0\n\nERROR open\nlast (x)";

    fn lines(query: &str, options: QueryOptions) -> Vec<usize> {
        let query = Query::new(query, options).unwrap();
        let found: Vec<usize> = query.matching_lines(TEXT.as_bytes()).iter().collect();
        // Testing single lines must agree with scanning a block.
        let single: Vec<usize> = (TEXT.lines().enumerate())
            .filter(|(_, line)| query.is_match(line))
            .map(|(i, _)| i)
            .collect();
        assert_eq!(found, single);
        found
    }

    fn boolean() -> QueryOptions {
        QueryOptions {
            boolean: true,
            ..Default::default()
        }
    }

    #[test]
    fn regex_and_plain_text() {
        let regex = QueryOptions::default();
        let plain = QueryOptions {
            regex: false,
            ..regex
        };
        assert_eq!(lines("eth[01]$", regex), [0, 1]);
        assert_eq!(lines("^$", regex), [2]);
        assert_eq!(lines("error", regex), [3]);
        assert_eq!(lines("x*", regex), [0, 1, 2, 3, 4]);
        assert_eq!(lines("(x)", plain), [4]);
        let exact = QueryOptions {
            case_sensitive: true,
            ..regex
        };
        assert_eq!(lines("error", exact), [] as [usize; 0]);
    }

    #[test]
    fn a_match_never_spans_two_lines() {
        assert_eq!(
            lines(r"eth1\s+close", QueryOptions::default()),
            [] as [usize; 0]
        );
        assert_eq!(lines(r"open[^z]*", QueryOptions::default()), [0, 3]);
    }

    #[test]
    fn look_around_and_back_references_work() {
        assert_eq!(lines(r"open(?! eth)", QueryOptions::default()), [3]);
        assert_eq!(lines(r"(r)\1or", QueryOptions::default()), [3]);
        assert_eq!(lines(r"(?<=close )eth0$", QueryOptions::default()), [1]);
    }

    #[test]
    fn inverse_matches_the_other_lines() {
        let inverse = QueryOptions {
            inverse: true,
            ..Default::default()
        };
        assert_eq!(lines("open", inverse), [1, 2, 4]);
    }

    #[test]
    fn boolean_operators() {
        assert_eq!(lines(r#""open" and "eth""#, boolean()), [0]);
        assert_eq!(lines(r#""open" or "close""#, boolean()), [0, 1, 3]);
        assert_eq!(lines(r#"not "o""#, boolean()), [2, 4]);
        assert_eq!(lines(r#""open" AND NOT "eth""#, boolean()), [3]);
        // "and" binds tighter than "or".
        assert_eq!(lines(r#""last" or "open" and "ERROR""#, boolean()), [3, 4]);
        assert_eq!(
            lines(r#"("last" or "open") and !"ERROR""#, boolean()),
            [0, 4]
        );
        assert_eq!(lines(r#""\(x\)""#, boolean()), [4]);
    }

    #[test]
    fn escaped_quotes_belong_to_the_pattern() {
        let (patterns, _) = parse_boolean(r#""say \"hi\" \\d" or "b""#).unwrap();
        assert_eq!(patterns, [r#"say "hi" \\d"#, "b"]);
    }

    #[test]
    fn errors_are_explained() {
        let message = |text: &str, options| Query::new(text, options).unwrap_err().to_string();
        assert!(message("(", QueryOptions::default()).contains("unclosed group"));
        assert!(message(r"a\nb", QueryOptions::default()).contains(r"\n"));
        assert_eq!(
            message("open", boolean()),
            "put patterns in quotes: \"open\""
        );
        assert_eq!(
            message(r#""a" "b""#, boolean()),
            "expected \"and\" or \"or\" before \"b\""
        );
        assert_eq!(
            message(r#""a" and"#, boolean()),
            "a pattern is missing at the end"
        );
        assert_eq!(
            message(r#"("a""#, boolean()),
            "a closing parenthesis is missing"
        );
        assert_eq!(message(r#""a"#, boolean()), "a closing quote is missing");
    }

    #[test]
    fn spans_show_only_positive_patterns() {
        let query = Query::new(r#""ab" or "bc" and not "x""#, boolean()).unwrap();
        assert_eq!(query.spans("abc x ab"), [0..3, 6..8]);
        let inverse = QueryOptions {
            inverse: true,
            ..Default::default()
        };
        assert!(Query::new("a", inverse).unwrap().spans("aaa").is_empty());
        assert!(Query::new("b*", QueryOptions::default())
            .unwrap()
            .spans("aaa")
            .is_empty());
    }
}
