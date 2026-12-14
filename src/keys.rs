//! The small text files with `Key=Value` lines that records are kept in. Written like a menu
//! entry, so a value can't run on into the next line.

use std::fs;
use std::path::Path;

pub struct Keys(Vec<(String, String)>);

impl Keys {
    pub fn read(file: &Path) -> Option<Self> {
        let text = fs::read_to_string(file).ok()?;
        let lines = text.lines().filter_map(|l| l.split_once('='));
        Some(Self(lines.map(|(k, v)| (k.to_owned(), plain(v))).collect()))
    }

    pub fn get(&self, key: &str) -> Option<String> {
        let found = self.0.iter().find(|(k, _)| k == key);
        found.map(|(_, v)| v.clone())
    }
}

pub fn text(group: &str, values: &[(&str, &str)]) -> String {
    let mut out = format!("[{group}]\n");
    for (key, value) in values {
        out += &format!("{key}={}\n", escaped(value));
    }
    out
}

fn escaped(value: &str) -> String {
    let value = value.replace('\\', "\\\\").replace('\n', "\\n");
    let value = value.replace('\t', "\\t").replace('\r', "\\r");
    // A space at the start would be lost.
    match value.strip_prefix(' ') {
        Some(rest) => format!("\\s{rest}"),
        None => value,
    }
}

fn plain(value: &str) -> String {
    let mut out = String::new();
    let mut letters = value.chars();
    while let Some(letter) = letters.next() {
        out.push(match letter {
            '\\' => match letters.next() {
                Some('s') => ' ',
                Some('n') => '\n',
                Some('t') => '\t',
                Some('r') => '\r',
                Some(other) => other,
                None => break,
            },
            other => other,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn keeps_values_as_they_are() {
        for value in [" a\\nb", "two\nlines\tand \\", "", "a=b"] {
            assert_eq!(super::plain(&super::escaped(value)), value);
            assert!(!super::escaped(value).contains('\n'));
        }
    }
}
