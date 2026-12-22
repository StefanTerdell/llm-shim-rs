use serde_json::Value;

use crate::traits::estimate_tokens::media;

#[derive(Default)]
pub(super) struct TextCounter {
    tokens: f64,
    prev: Option<char>,
}

const LETTER: f64 = 0.3;
const CASE_CHANGE: f64 = 1.1;
const DIGIT: f64 = 1.0;
const REPEATED_SPACE: f64 = 0.08;
const LINE_BREAK: f64 = 0.8;
const PUNCTUATION: f64 = 0.65;
const ACCENTED_LATIN: f64 = 1.5;
const CYRILLIC: f64 = 0.4;
const OTHER_ALPHABET: f64 = 0.47;
const INDIC: f64 = 0.7;
const CJK: f64 = 0.95;
const SYMBOL: f64 = 2.2;

impl TextCounter {
    pub(super) fn tokens(self) -> f64 {
        self.tokens
    }

    pub(super) fn push(&mut self, text: &str) {
        for c in text.chars() {
            self.tokens += weight(self.prev, c);
            self.prev = Some(c);
        }
    }

    pub(super) fn push_json(&mut self, value: &Value) {
        match value {
            Value::Null => self.push("null"),
            Value::Bool(true) => self.push("true"),
            Value::Bool(false) => self.push("false"),
            Value::Number(number) => self.push(&number.to_string()),
            Value::String(text) => match media::data_uri(text) {
                Some(tokens) => self.tokens += tokens,
                None => self.push_quoted(text),
            },
            Value::Array(items) => {
                self.push("[");
                for item in items {
                    self.push_json(item);
                    self.push(",");
                }
                self.push("]");
            }
            Value::Object(fields) => {
                self.push("{");
                for (key, value) in fields {
                    self.push_quoted(key);
                    self.push(":");
                    self.push_json(value);
                    self.push(",");
                }
                self.push("}");
            }
        }
    }

    fn push_quoted(&mut self, text: &str) {
        self.push("\"");
        self.push(text);
        self.push("\"");
    }
}

fn weight(prev: Option<char>, c: char) -> f64 {
    match c {
        'a'..='z' | 'A'..='Z' => match prev {
            Some('0'..='9') => LETTER + CASE_CHANGE,
            Some('a'..='z') if c.is_ascii_uppercase() => LETTER + CASE_CHANGE,
            _ => LETTER,
        },
        '0'..='9' => DIGIT,
        ' ' if prev == Some(' ') => REPEATED_SPACE,
        ' ' => 0.0,
        '\t' | '\n' | '\r' => LINE_BREAK,
        '\0'..='\u{7f}' => PUNCTUATION,
        '\u{80}'..='\u{36f}' | '\u{1e00}'..='\u{1eff}' => ACCENTED_LATIN,
        '\u{400}'..='\u{52f}' => CYRILLIC,
        '\u{370}'..='\u{8ff}' | '\u{fb50}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}' => OTHER_ALPHABET,
        '\u{900}'..='\u{10ff}' => INDIC,
        '\u{1100}'..='\u{11ff}'
        | '\u{2e80}'..='\u{faff}'
        | '\u{ff00}'..='\u{ffef}'
        | '\u{20000}'..='\u{3ffff}' => CJK,
        _ => SYMBOL,
    }
}
