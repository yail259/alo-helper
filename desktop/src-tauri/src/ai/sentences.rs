//! Streaming sentence splitter for speech (Python `_Sentences`). Works on chars (code points), like
//! Python string indices.
use regex::Regex;
use std::sync::LazyLock;

pub const FIRST_CLAUSE: usize = 60;
static ABBREV: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:\b(?:e\.g|i\.e|etc|vs|Mr|Mrs|Ms|Dr|St|No)|\b[A-Za-z])\.$").unwrap());

pub struct Sentences<'a> {
    speak: Box<dyn FnMut(&str) + 'a>,
    show: Box<dyn FnMut(&str) + 'a>,
    shown: String,
    pending: Vec<char>,
    pub spoken: bool,
}

/// `[.!?](?=\s)|[。！？]` searched from char index `start`; returns the match end.
fn find_end(p: &[char], start: usize) -> Option<usize> {
    (start..p.len()).find_map(|i| match p[i] {
        '.' | '!' | '?' if p.get(i + 1).is_some_and(|c| c.is_whitespace()) => Some(i + 1),
        '。' | '！' | '？' => Some(i + 1),
        _ => None,
    })
}

/// Python `s.rfind(sub, start)`: last index >= start, else None.
fn rfind_from(p: &[char], sub: &[char], start: usize) -> Option<usize> {
    if p.len() < sub.len() {
        return None;
    }
    (start..=p.len() - sub.len()).rev().find(|&i| p[i..i + sub.len()] == *sub)
}

fn lstrip(p: &[char]) -> Vec<char> {
    let skip = p.iter().take_while(|c| c.is_whitespace()).count();
    p[skip..].to_vec()
}

impl<'a> Sentences<'a> {
    pub fn new(speak: impl FnMut(&str) + 'a, show: impl FnMut(&str) + 'a) -> Self {
        Self { speak: Box::new(speak), show: Box::new(show), shown: String::new(), pending: Vec::new(), spoken: false }
    }

    fn say(&mut self, s: &[char]) {
        let s: String = s.iter().collect();
        let s = s.trim();
        if !s.is_empty() {
            (self.speak)(s);
            self.spoken = true;
        }
    }

    pub fn add(&mut self, text: &str) {
        self.shown.push_str(text);
        self.pending.extend(text.chars());
        let shown = self.shown.clone();
        (self.show)(&shown);
        if !self.spoken && self.pending.len() > FIRST_CLAUSE && find_end(&self.pending, 0).is_none() {
            let a = rfind_from(&self.pending, &[',', ' '], 25);
            let b = rfind_from(&self.pending, &['，'], 10);
            let comma = match (a, b) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (a, b) => a.or(b),
            };
            if let Some(c) = comma.filter(|c| *c > 0) {
                let head = self.pending[..c + 1].to_vec();
                self.say(&head);
                self.pending = lstrip(&self.pending[c + 1..]);
            }
        }
        let mut start = 0;
        while let Some(cut) = find_end(&self.pending, start) {
            let head: String = self.pending[..cut].iter().collect();
            if ABBREV.is_match(&head) {
                start = cut;
                continue;
            }
            let head = self.pending[..cut].to_vec();
            self.say(&head);
            self.pending = lstrip(&self.pending[cut..]);
            start = 0;
        }
    }

    pub fn flush(&mut self) {
        let rest = std::mem::take(&mut self.pending);
        self.say(&rest);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn run(parts: &[&str]) -> (Vec<String>, String) {
        let said = RefCell::new(Vec::new());
        let shown = RefCell::new(String::new());
        {
            let mut s = Sentences::new(|t| said.borrow_mut().push(t.to_owned()), |t| *shown.borrow_mut() = t.to_owned());
            for p in parts {
                s.add(p);
            }
            s.flush();
        }
        (said.into_inner(), shown.into_inner())
    }

    #[test]
    fn splits_sentences_as_they_stream() {
        let (said, shown) = run(&["Opening your ", "email. Then click ", "Reply! Done."]);
        assert_eq!(said, ["Opening your email.", "Then click Reply!", "Done."]);
        assert_eq!(shown, "Opening your email. Then click Reply! Done.");
    }

    #[test]
    fn abbreviations_are_not_ends() {
        let (said, _) = run(&["Ask Dr. Smith, e.g. by phone. A. B is fine."]);
        assert_eq!(said, ["Ask Dr. Smith, e.g. by phone.", "A. B is fine."]);
    }

    #[test]
    fn chinese_ends_need_no_space() {
        let (said, _) = run(&["好的。我来帮你", "打开邮件！"]);
        assert_eq!(said, ["好的。", "我来帮你打开邮件！"]);
    }

    #[test]
    fn early_comma_only_before_anything_was_spoken() {
        let long = "When the page has finished loading after a little while, click the big blue button";
        let (said, _) = run(&[long]);
        assert_eq!(said[0], "When the page has finished loading after a little while,");
        assert_eq!(said[1], "click the big blue button");
        let (said, _) = run(&["Hi. ", long]);
        assert_eq!(said, ["Hi.", long]);
    }
}
