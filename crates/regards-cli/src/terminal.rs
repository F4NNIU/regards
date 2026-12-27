//! What came by mail, made safe to print in a terminal.
//!
//! A subject, a name or a message's text can hold control characters, which a
//! terminal obeys: they move the cursor, rewrite what is on screen, name a
//! link something else or fill the clipboard. Text for people has them
//! replaced; JSON has them escaped, so that it still holds the exact text.

use serde_json::Value;

/// Control characters, and those that reorder the text around them.
fn is_unsafe(c: char) -> bool {
    c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Text of several lines: line breaks and tabs stay.
pub(crate) fn text(text: &str) -> String {
    text.replace("\r\n", "\n")
        .chars()
        .map(|c| match c {
            '\n' | '\t' => c,
            c if is_unsafe(c) => char::REPLACEMENT_CHARACTER,
            c => c,
        })
        .collect()
}

/// The fields that hold text of several lines. Anywhere else a line break
/// would let a subject pass for a line of its own.
const LINES: [&str; 3] = ["text", "body", "message"];

/// A tool's result with every text in it safe to print.
pub(crate) fn result(value: &Value) -> Value {
    clean("", value)
}

fn clean(field: &str, value: &Value) -> Value {
    match value {
        Value::String(raw) if LINES.contains(&field) => Value::String(text(raw)),
        Value::String(raw) => Value::String(text(raw).replace(['\n', '\t'], " ")),
        Value::Array(items) => items.iter().map(|item| clean(field, item)).collect(),
        Value::Object(fields) => fields
            .iter()
            .map(|(name, value)| (name.clone(), clean(name, value)))
            .collect::<serde_json::Map<_, _>>()
            .into(),
        other => other.clone(),
    }
}

/// JSON on one line. serde_json escapes the first 32 control characters; the
/// others are escaped here. They can only be inside its strings.
pub(crate) fn json(value: &Value) -> String {
    value.to_string().chars().fold(String::new(), |mut out, c| {
        if is_unsafe(c) {
            out.push_str(&format!("\\u{:04x}", u32::from(c)));
        } else {
            out.push(c);
        }
        out
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn what_a_terminal_would_obey_is_not_printed() {
        assert_eq!(
            text("a\u{1b}]52;c;eA==\u{7}b\u{9b}31m"),
            "a\u{fffd}]52;c;eA==\u{fffd}b\u{fffd}31m"
        );
        assert_eq!(text("one\r\ntwo\tthree\rfour"), "one\ntwo\tthree\u{fffd}four");
        assert_eq!(text("pay\u{202e}lap"), "pay\u{fffd}lap");
        assert_eq!(text("Zoé 👩‍👩‍👧 שלום"), "Zoé 👩‍👩‍👧 שלום", "other text stays");
    }

    #[test]
    fn only_a_messages_text_has_lines() {
        let read = json!({ "message": { "id": 4, "subject": "Hi\nFrom: bank" }, "text": "a\nb", "names": ["x\ny"] });
        assert_eq!(
            result(&read),
            json!({ "message": { "id": 4, "subject": "Hi From: bank" }, "text": "a\nb", "names": ["x y"] })
        );
    }

    #[test]
    fn json_keeps_the_exact_text_escaped() {
        let value = json!({ "subject": "a\u{1b}[2J\u{9b}1m\u{7f}\u{202e}é\n" });
        let line = json(&value);
        assert!(!line.chars().any(is_unsafe), "{line}");
        assert_eq!(serde_json::from_str::<Value>(&line).unwrap(), value);
    }
}
