//! Finds addresses in what programs wrote.

const SCHEMES: [&str; 6] = ["https://", "http://", "ftp://", "sftp://", "file://", "mailto:"];

/// Where addresses are, as positions of characters: from, and up to.
pub fn find(text: &[char]) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let mut i = 0;
    while i < text.len() {
        let begins = |s: &str| s.chars().enumerate().all(|(n, c)| text.get(i + n).is_some_and(|t| t.to_ascii_lowercase() == c));
        // not in the middle of a word
        let fresh = i == 0 || !text[i - 1].is_alphanumeric();
        let Some(scheme) = SCHEMES.iter().find(|s| fresh && begins(s)) else {
            i += 1;
            continue;
        };
        let (from, body) = (i, i + scheme.len());
        let mut to = body;
        while text.get(to).is_some_and(|c| !c.is_whitespace() && !c.is_control() && !matches!(c, '"' | '<' | '>' | '`' | '\\' | '^' | '{' | '}' | '|' | '\u{2500}'..='\u{259f}')) {
            to += 1;
        }
        // the sentence around it, and brackets that were not opened in it
        while to > body {
            let last = text[to - 1];
            let part = &text[from..to];
            let unmatched = |open, close| last == close && part.iter().filter(|c| **c == close).count() > part.iter().filter(|c| **c == open).count();
            if matches!(last, '.' | ',' | ':' | ';' | '!' | '?' | '\'') || unmatched('(', ')') || unmatched('[', ']') {
                to -= 1;
            } else {
                break;
            }
        }
        if to > body {
            found.push((from, to));
        }
        i = to.max(from + 1);
    }
    found
}

/// Whether a click may open it: programs can put any address under a text.
pub fn opens(uri: &str) -> bool {
    uri.get(..uri.find(':').map_or(0, |i| i + 1)).is_some_and(|scheme| SCHEMES.iter().any(|s| s.starts_with(&scheme.to_ascii_lowercase()) && !scheme.is_empty()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(text: &str) -> Vec<String> {
        let chars: Vec<char> = text.chars().collect();
        find(&chars).into_iter().map(|(a, b)| chars[a..b].iter().collect()).collect()
    }

    #[test]
    fn addresses_in_sentences() {
        assert_eq!(all("See https://a.example/x?y=1&z=2, or (http://b.example/)."), ["https://a.example/x?y=1&z=2", "http://b.example/"]);
        assert_eq!(all("<https://a.example/q_(r)>"), ["https://a.example/q_(r)"]);
        assert_eq!(all("[docs](https://a.example/é)!"), ["https://a.example/é"]);
        assert_eq!(all("HTTPS://A.example 'file:///tmp/a' mailto:me@a.example"), ["HTTPS://A.example", "file:///tmp/a", "mailto:me@a.example"]);
        assert!(all("xhttp://no https:// http://... nothing").is_empty());
        assert_eq!(all("│http://a.example│"), ["http://a.example"]);
    }

    #[test]
    fn what_may_be_opened() {
        assert!(opens("https://a.example") && opens("mailto:me@a.example") && opens("FILE:///x"));
        assert!(!opens("javascript:1") && !opens("ssh://x") && !opens("nothing") && !opens(":") && !opens(""));
    }
}
