//! The frontmatter of a note, read by hand: the subset of YAML that task notes use, with the place of every value, so
//! that an edit touches nothing else.

use std::ops::Range;

pub(super) struct Frontmatter {
    entries: Vec<Entry>,
    /// The start of the closing `---`, where a new key goes.
    pub end: usize,
    /// The line ending of the opening `---`.
    pub newline: &'static str,
}

pub(super) struct Entry {
    key: String,
    /// Right after the colon.
    pub colon: usize,
    pub value: Value,
}

pub(super) enum Value {
    Empty,
    Scalar(Token),
    /// `[a, b]`, on one line or on several. `open` is right after the bracket.
    Flow { open: usize, items: Vec<Token> },
    /// One `- item` per line.
    Block(Vec<Token>),
    /// Valid as far as the board can tell, and nothing it has to understand: a map, a block of text, a nested list.
    Other,
}

pub(super) struct Token {
    /// Without quotes. Empty for a null.
    pub text: String,
    /// As written, with its quotes.
    pub span: Range<usize>,
}

impl Frontmatter {
    /// `None` when the note has no frontmatter or a broken one.
    pub fn parse(text: &str) -> Option<Self> {
        let start = if text.starts_with('\u{feff}') { '\u{feff}'.len_utf8() } else { 0 };
        let mut lines = lines(text, start..text.len());
        let opening = lines.next().filter(|line| is_fence(&text[line.clone()]))?;
        let newline = if text[opening].ends_with("\r\n") { "\r\n" } else { "\n" };
        // The key of each entry and where its value starts. The value goes on to the next entry.
        let mut keys: Vec<(String, Range<usize>)> = Vec::new();
        for line in lines {
            let content = &text[line.clone()];
            if is_fence(content) {
                let ends: Vec<usize> = keys.iter().skip(1).map(|(_, place)| place.start).chain([line.start]).collect();
                let mut entries: Vec<Entry> = Vec::new();
                for ((key, place), end) in keys.into_iter().zip(ends) {
                    if entries.iter().any(|entry| entry.key == key) {
                        return None;
                    }
                    entries.push(Entry { key, colon: place.end, value: value(text, place.end..end)? });
                }
                return Some(Self { entries, end: line.start, newline });
            }
            if content.trim().is_empty() || content.starts_with('#') {
                continue;
            }
            if content.starts_with([' ', '\t', ']', '}']) || is_item(content) {
                // Part of the value above, which takes it or is broken.
                keys.last()?;
                continue;
            }
            let (key, length) = key(content)?;
            keys.push((key, line.start..line.start + length));
        }
        None
    }

    pub fn entry(&self, key: &str) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.key == key)
    }

    /// The scalar of `key`, `None` when it is absent, empty or something else.
    pub fn scalar(&self, key: &str) -> Option<&str> {
        match &self.entry(key)?.value {
            Value::Scalar(token) if !token.text.is_empty() => Some(&token.text),
            _ => None,
        }
    }
}

/// The ranges of the lines in `range`, each with its line ending.
fn lines(text: &str, range: Range<usize>) -> impl Iterator<Item = Range<usize>> + '_ {
    let mut start = range.start;
    text[range].split_inclusive('\n').map(move |line| {
        let from = start;
        start += line.len();
        from..start
    })
}

fn is_fence(line: &str) -> bool {
    line.trim_end() == "---"
}

fn is_item(line: &str) -> bool {
    line.strip_prefix('-').is_some_and(|rest| rest.is_empty() || rest.starts_with(is_space))
}

fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\r' | '\n')
}

/// The key that starts `line`, and the length of the line up to and with its colon.
fn key(line: &str) -> Option<(String, usize)> {
    // `--- text` starts another document.
    if line.strip_prefix("---").is_some_and(|rest| rest.starts_with(is_space)) {
        return None;
    }
    let ends_key = |colon: usize| line[colon + 1..].chars().next().is_none_or(is_space);
    if line.starts_with(['"', '\'']) {
        let (key, end) = quoted(line, 0..line.len())?;
        let colon = end + line[end..].find(|c| !is_space(c))?;
        return (line[colon..].starts_with(':') && ends_key(colon)).then_some((key, colon + 1));
    }
    let colon = line.match_indices(':').map(|(at, _)| at).find(|&at| ends_key(at))?;
    let key = line[..colon].trim_end();
    let plain = !key.is_empty() && !key.starts_with(|c| "[]{},&*!|>%@`".contains(c)) && !key.contains(" #");
    plain.then(|| (key.to_string(), colon + 1))
}

/// The first byte in `range` that is neither white space nor in a comment.
fn skip(text: &str, range: Range<usize>) -> usize {
    let mut at = range.start;
    loop {
        at += text[at..range.end].len() - text[at..range.end].trim_start_matches(is_space).len();
        if !text[at..range.end].starts_with('#') || !text[..at].ends_with(is_space) {
            return at;
        }
        at = text[at..range.end].find('\n').map_or(range.end, |newline| at + newline);
    }
}

/// The value written in `range`, from after the colon to the next key. `None` when it is broken.
fn value(text: &str, range: Range<usize>) -> Option<Value> {
    let end = range.end;
    let at = skip(text, range.clone());
    let Some(first) = text[at..end].chars().next() else { return Some(Value::Empty) };
    let beside_key = !text[range.start..at].contains('\n');
    let is_last = |after: usize| skip(text, after..end) == end;
    match first {
        '[' => {
            if let Some(link) = link(&text[at..end]).filter(|link| beside_key && is_last(at + link.len())) {
                return Some(Value::Scalar(Token { text: link.into(), span: at..at + link.len() }));
            }
            let (list, after) = flow(text, at..end)?;
            (matches!(list, Value::Other) || is_last(after)).then_some(list)
        }
        '{' | '|' | '>' | '&' | '*' | '!' => Some(Value::Other),
        '}' | ']' | ',' | '%' | '@' | '`' => None,
        _ if is_item(&text[at..end]) => (!beside_key).then(|| block(text, at..end)),
        // A map, or text that starts under its key.
        _ if !beside_key => Some(Value::Other),
        '"' | '\'' => {
            let (value, after) = quoted(text, at..end)?;
            if !is_last(after) {
                return None;
            }
            // Quoted text on several lines folds: the board has no use for it.
            Some(if text[at..after].contains('\n') { Value::Other } else { Value::Scalar(Token { text: value, span: at..after }) })
        }
        _ => {
            let token = plain(text, at..end, &[]);
            if is_map(&text[token.span.clone()]) {
                return None;
            }
            let next = skip(text, token.span.end..end);
            if next == end {
                return Some(Value::Scalar(token));
            }
            // More text under the key folds into the value. YAML wants it indented.
            text[..next].ends_with([' ', '\t']).then_some(Value::Other)
        }
    }
}

/// `[[Name]]` without quotes, a list in a list for YAML and a link for a note app.
fn link(text: &str) -> Option<&str> {
    let name = text.strip_prefix("[[")?;
    let length = name.find(['[', ']', '\n'])?;
    name[length..].starts_with("]]").then(|| &text[..length + 4])
}

fn is_map(plain: &str) -> bool {
    plain.ends_with(':') || plain.contains(": ")
}

/// The text at the start of `range` up to a comment, the end of the line or one of `stops`.
fn plain(text: &str, range: Range<usize>, stops: &[char]) -> Token {
    let rest = &text[range.clone()];
    let mut before = ' ';
    let length = rest
        .find(|c: char| {
            let ends = c == '\n' || stops.contains(&c) || (c == '#' && is_space(before));
            before = c;
            ends
        })
        .unwrap_or(rest.len());
    let written = rest[..length].trim_end_matches(is_space);
    let null = matches!(written, "~" | "null" | "Null" | "NULL");
    Token { text: if null { String::new() } else { written.into() }, span: range.start..range.start + written.len() }
}

/// The quoted text at the start of `range`, and where it ends. `None` when it does not end or has an unknown escape.
fn quoted(text: &str, range: Range<usize>) -> Option<(String, usize)> {
    let quote = text[range.clone()].chars().next()?;
    let mut chars = text[range.clone()].char_indices().skip(1);
    let mut value = String::new();
    while let Some((at, c)) = chars.next() {
        if c == quote {
            let after = range.start + at + 1;
            if quote == '\'' && text[after..range.end].starts_with('\'') {
                chars.next();
                value.push(quote);
                continue;
            }
            return Some((value, after));
        }
        if c != '\\' || quote == '\'' {
            value.push(c);
            continue;
        }
        let digits = match chars.next()?.1 {
            'n' => {
                value.push('\n');
                continue;
            }
            't' => {
                value.push('\t');
                continue;
            }
            c @ ('"' | '\\' | '/') => {
                value.push(c);
                continue;
            }
            'x' => 2,
            'u' => 4,
            'U' => 8,
            _ => return None,
        };
        let mut code = 0;
        for _ in 0..digits {
            code = code * 16 + chars.next()?.1.to_digit(16)?;
        }
        value.push(char::from_u32(code)?);
    }
    None
}

/// The `[…]` at the start of `range`, and where it ends.
fn flow(text: &str, range: Range<usize>) -> Option<(Value, usize)> {
    let open = range.start + 1;
    let mut items = Vec::new();
    let mut at = open;
    loop {
        at = skip(text, at..range.end);
        let token = match text[at..range.end].chars().next()? {
            ']' => return Some((Value::Flow { open, items }, at + 1)),
            ',' | '}' | '|' | '>' | '%' | '@' | '`' => return None,
            '-' if is_item(&text[at..range.end]) => return None,
            '[' | '{' | '&' | '*' | '!' => return Some((Value::Other, range.end)),
            '"' | '\'' => {
                let (value, after) = quoted(text, at..range.end)?;
                Token { text: value, span: at..after }
            }
            _ => plain(text, at..range.end, &[',', ']']),
        };
        let written = &text[token.span.clone()];
        if written.contains('\n') || (!written.starts_with(['"', '\'']) && is_map(written)) {
            return Some((Value::Other, range.end));
        }
        at = skip(text, token.span.end..range.end);
        items.push(token);
        match text[at..range.end].chars().next()? {
            ',' => at += 1,
            ']' => {}
            _ => return Some((Value::Other, range.end)),
        }
    }
}

/// The `- item` lines from the first dash, which starts `range`.
fn block(text: &str, range: Range<usize>) -> Value {
    let first_line = text[..range.start].rfind('\n').map_or(0, |newline| newline + 1);
    let indent = &text[first_line..range.start];
    let mut items = Vec::new();
    for line in lines(text, first_line..range.end) {
        if skip(text, line.clone()) == line.end {
            continue;
        }
        let Some(item) = text[line.clone()].strip_prefix(indent).filter(|item| is_item(item)) else { return Value::Other };
        let dash = line.end - item.len();
        let at = skip(text, dash + 1..line.end);
        let token = match text[at..line.end].chars().next() {
            None => Token { text: String::new(), span: dash + 1..dash + 1 },
            Some('"' | '\'') => match quoted(text, at..line.end) {
                Some((value, after)) if skip(text, after..line.end) == line.end => Token { text: value, span: at..after },
                _ => return Value::Other,
            },
            Some('[' | '{' | '|' | '>' | '&' | '*' | '!') => return Value::Other,
            Some(_) => plain(text, at..line.end, &[]),
        };
        if is_item(&text[at..line.end]) || (!text[token.span.clone()].starts_with(['"', '\'']) && is_map(&text[token.span.clone()])) {
            return Value::Other;
        }
        items.push(token);
    }
    Value::Block(items)
}
