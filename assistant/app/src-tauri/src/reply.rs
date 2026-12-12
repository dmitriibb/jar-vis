//! Split an agent reply into the part that is spoken and the part that is only shown.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub summary: String,
    pub details: String,
}

pub const SEPARATOR: &str = "-----------------------------------------";
pub const MAX_SUMMARY_WORDS: usize = 50;

/// Split on the first standalone separator outside fenced code blocks.
/// Accept `---` for replies saved before this protocol was introduced.
pub fn split(text: &str, max_spoken_chars: usize) -> Reply {
    let text = text.trim();
    let mut offset = 0;
    let mut fence: Option<(char, usize)> = None;
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            let marker = trimmed.chars().next().unwrap();
            let len = trimmed.chars().take_while(|c| *c == marker).count();
            match fence {
                None => fence = Some((marker, len)),
                Some((open, count)) if open == marker && len >= count
                    && trimmed[len..].trim().is_empty() => fence = None,
                _ => {},
            }
        } else if fence.is_none() && (trimmed == SEPARATOR || trimmed == "---") && offset > 0 {
            let intro = text[..offset].trim();
            if !intro.is_empty() {
                return Reply {
                    summary: limit_summary(intro, max_spoken_chars),
                    details: text[offset + line.len()..].trim().to_string(),
                };
            }
        }
        offset += line.len();
    }
    let summary = limit_summary(&first_sentences(text, 2, max_spoken_chars), max_spoken_chars);
    let details = if summary == text { String::new() } else { text.to_string() };
    Reply { summary, details }
}

pub fn limit_summary(text: &str, max_chars: usize) -> String {
    let mut words = text.split_whitespace();
    let limited = words.by_ref().take(MAX_SUMMARY_WORDS).collect::<Vec<_>>().join(" ");
    let limited = if words.next().is_some() { format!("{limited}…") } else { limited };
    truncate_at_sentence(&limited, max_chars)
}

/// The first `count` sentences of `text`, cut to at most `max_chars`.
pub fn first_sentences(text: &str, count: usize, max_chars: usize) -> String {
    let first_block = text.split("\n\n").next().unwrap_or(text).trim();
    let mut end = 0;
    let mut found = 0;
    for (start, len) in sentence_spans(first_block) {
        end = start + len;
        found += 1;
        if found == count {
            break;
        }
    }
    let picked = if end == 0 { first_block } else { first_block[..end].trim() };
    truncate_at_sentence(picked, max_chars)
}

/// Cut `text` to at most `max_chars`, preferring a sentence boundary, then a word boundary.
pub fn truncate_at_sentence(text: &str, max_chars: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let limit = text.char_indices().nth(max_chars).map(|(i, _)| i).unwrap_or(text.len());
    let mut best = 0;
    for (start, len) in sentence_spans(text) {
        if start + len <= limit {
            best = start + len;
        } else {
            break;
        }
    }
    if best > 0 {
        return text[..best].trim().to_string();
    }
    let head = &text[..limit];
    let cut = head.rfind(char::is_whitespace).unwrap_or(limit);
    format!("{}…", head[..cut].trim_end())
}

/// Byte spans `(start, len)` of the sentences in `text`. A sentence ends at
/// `.`, `!` or `?` followed by whitespace or the end of the text.
pub fn sentence_spans(text: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if matches!(c, '.' | '!' | '?') {
            let at_end = match chars.peek() {
                None => true,
                Some((_, next)) => next.is_whitespace(),
            };
            // "3.5" and "e.g. x" style dots inside tokens are not sentence ends.
            if at_end {
                let end = i + c.len_utf8();
                if !text[start..end].trim().is_empty() {
                    spans.push((start, end - start));
                }
                start = end;
            }
        }
    }
    if !text[start..].trim().is_empty() {
        spans.push((start, text.len() - start));
    }
    spans
}

/// The sentences of the spoken intro, handed out as the reply streams in, so
/// speech can start before the turn ends. It follows `split`: the intro ends at
/// the first separator line outside code. Until a separator shows up, only the
/// first two sentences of the first paragraph are certain to be spoken; later
/// ones are held, and released only if a separator follows. Speech stops at a
/// code fence, at `MAX_SUMMARY_WORDS` words and at `max_chars` characters.
#[derive(Debug, Default)]
pub struct IntroStream {
    buf: String,
    /// Byte offset in `buf` up to which sentences have been taken.
    taken: usize,
    held: Vec<String>,
    /// Sentences counted towards the two spoken without a separator.
    early: usize,
    words: usize,
    chars: usize,
    max_chars: usize,
    done: bool,
    spoke: bool,
}

/// Where the speakable intro ends in the text received so far.
enum IntroEnd {
    /// No separator yet; the intro may continue.
    Open(usize),
    /// A separator line starts here: the intro is complete.
    Separator(usize),
    /// A code fence starts here: nothing after it is spoken.
    Fence(usize),
}

impl IntroStream {
    pub fn new(max_chars: usize) -> Self {
        Self { max_chars, ..Default::default() }
    }

    /// Whether any sentence has been handed out.
    pub fn spoke(&self) -> bool {
        self.spoke
    }

    /// Hand out nothing more (the user interrupted, or the turn ended).
    pub fn stop(&mut self) {
        self.done = true;
        self.held.clear();
    }

    fn intro_end(&self) -> IntroEnd {
        let mut offset = 0;
        for line in self.buf.split_inclusive('\n') {
            let trimmed = line.trim();
            let complete = line.ends_with('\n');
            if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
                return IntroEnd::Fence(offset);
            }
            let has_intro = !self.buf[..offset].trim().is_empty();
            if has_intro && complete && (trimmed == SEPARATOR || trimmed == "---") {
                return IntroEnd::Separator(offset);
            }
            // A last line of only dashes may still become the separator.
            if !complete && !trimmed.is_empty() && trimmed.chars().all(|c| c == '-') {
                return IntroEnd::Open(offset);
            }
            offset += line.len();
        }
        IntroEnd::Open(self.buf.len())
    }

    /// Feed the next piece of the reply. Returns the sentences to speak now.
    pub fn push(&mut self, delta: &str) -> Vec<String> {
        if self.done {
            return Vec::new();
        }
        self.buf.push_str(delta);
        let end = self.intro_end();
        let (intro_end, last) = match end {
            IntroEnd::Open(at) => (at, false),
            IntroEnd::Separator(at) | IntroEnd::Fence(at) => (at, true),
        };
        // Complete sentences after what was taken: end punctuation followed by whitespace.
        let mut found: Vec<(usize, String)> = Vec::new();
        let region = &self.buf[self.taken..intro_end.max(self.taken)];
        let mut start = 0;
        let mut chars = region.char_indices().peekable();
        while let Some((i, c)) = chars.next() {
            if matches!(c, '.' | '!' | '?') && chars.peek().is_some_and(|(_, n)| n.is_whitespace()) {
                let stop = i + c.len_utf8();
                found.push((self.taken + start, region[start..stop].trim().to_string()));
                start = stop;
            }
        }
        if last {
            found.push((self.taken + start, region[start..].trim().to_string()));
            start = region.len();
        }
        self.taken += start;
        found.retain(|(_, s)| s.chars().any(char::is_alphanumeric));

        let lead = self.buf.len() - self.buf.trim_start().len();
        let first_block_end = self.buf[lead..].find("\n\n").map(|p| p + lead);
        let mut ready = Vec::new();
        match end {
            IntroEnd::Separator(_) => {
                ready.append(&mut self.held);
                ready.extend(found.into_iter().map(|(_, s)| s));
                self.done = true;
            }
            IntroEnd::Fence(_) | IntroEnd::Open(_) => {
                for (at, sentence) in found {
                    let in_first_block = first_block_end.is_none_or(|e| at < e);
                    if self.early < 2 && in_first_block && self.held.is_empty() {
                        self.early += 1;
                        ready.push(sentence);
                    } else {
                        self.held.push(sentence);
                    }
                }
                if matches!(end, IntroEnd::Fence(_)) {
                    self.stop();
                }
            }
        }
        self.limit(ready)
    }

    /// Apply the word and character caps to sentences about to be spoken.
    fn limit(&mut self, sentences: Vec<String>) -> Vec<String> {
        let mut out = Vec::new();
        for sentence in sentences {
            let words: Vec<&str> = sentence.split_whitespace().collect();
            let length = sentence.chars().count();
            if self.chars + length > self.max_chars {
                // A first sentence longer than the cap is cut, like `split` does.
                if self.chars == 0 {
                    out.push(truncate_at_sentence(&sentence, self.max_chars));
                }
                self.stop();
                break;
            }
            if self.words + words.len() > MAX_SUMMARY_WORDS {
                let room = MAX_SUMMARY_WORDS - self.words;
                if room > 0 {
                    out.push(format!("{}…", words[..room].join(" ")));
                }
                self.stop();
                break;
            }
            self.words += words.len();
            self.chars += length;
            out.push(sentence);
        }
        self.spoke |= !out.is_empty();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Feed `text` in small pieces, the way deltas arrive.
    fn stream(text: &str, piece: usize) -> Vec<String> {
        let mut s = IntroStream::new(400);
        let chars: Vec<char> = text.chars().collect();
        let mut out = Vec::new();
        for chunk in chars.chunks(piece) {
            out.extend(s.push(&chunk.iter().collect::<String>()));
        }
        out
    }

    #[test]
    fn streams_the_intro_until_the_separator() {
        let text = format!("Three tests failed. The fix is small. I listed them below.\n{SEPARATOR}\n## Details\nMore. Even more.");
        for piece in [1, 3, 7, 200] {
            assert_eq!(
                stream(&text, piece),
                ["Three tests failed.", "The fix is small.", "I listed them below."],
                "piece size {piece}"
            );
        }
    }

    #[test]
    fn first_sentences_come_before_the_reply_is_complete() {
        let mut s = IntroStream::new(400);
        assert!(s.push("Team Atlas owns").is_empty());
        assert!(s.push(" billing.").is_empty(), "a dot at the end may be a decimal point");
        assert_eq!(s.push(" It moved"), ["Team Atlas owns billing."]);
        assert!(s.spoke());
    }

    #[test]
    fn without_a_separator_only_two_sentences_are_spoken() {
        assert_eq!(stream("One. Two! Three? Four.", 2), ["One.", "Two!"]);
    }

    #[test]
    fn held_sentences_are_released_by_a_late_separator() {
        let text = format!("One. Two. Three.\n\nFour.\n{SEPARATOR}\nDetails.");
        assert_eq!(stream(&text, 4), ["One.", "Two.", "Three.", "Four."]);
    }

    #[test]
    fn intro_without_end_punctuation_is_flushed_at_the_separator() {
        assert_eq!(stream("All done\n---\nDetails here.", 3), ["All done"]);
    }

    #[test]
    fn code_and_word_cap_stop_speech() {
        assert_eq!(stream("Here is the fix.\n```rust\nlet a = 1.\n```\nMore.", 5), ["Here is the fix."]);
        let long = format!("{}.\n{SEPARATOR}\nx", "word ".repeat(60).trim());
        let spoken = stream(&long, 9);
        assert_eq!(spoken.len(), 1);
        assert_eq!(spoken[0].split_whitespace().count(), 50);
        assert!(spoken[0].ends_with('…'));
    }

    #[test]
    fn decimals_and_partial_separators_wait() {
        let mut s = IntroStream::new(400);
        assert!(s.push("Version 3.5 is out").is_empty());
        assert_eq!(s.push(". \n--"), ["Version 3.5 is out."]);
        assert!(s.push("-").is_empty(), "\"---\" may still grow into the separator");
        assert!(s.push("\nDetails. More.").is_empty(), "the details are never spoken");
    }

    #[test]
    fn stop_silences_the_rest() {
        let mut s = IntroStream::new(400);
        assert_eq!(s.push("One. "), ["One."]);
        s.stop();
        assert!(s.push("Two. Three.\n---\n").is_empty());
    }

    #[test]
    fn exact_separator_and_limits_apply_to_formatted_replies() {
        let text = format!("{}\n{SEPARATOR}\nFull answer", "word ".repeat(80));
        let r = split(&text, 10000);
        assert_eq!(r.summary.split_whitespace().count(), 50);
        assert_eq!(r.details, "Full answer");
        assert!(split(&text, 40).summary.chars().count() <= 41);
    }

    #[test]
    fn does_not_split_code_fences_or_later_separators() {
        let text = format!("Intro.\n```text\n{SEPARATOR}\n```\n{SEPARATOR}\nDetails\n{SEPARATOR}\nMore.");
        let r = split(&text, 1000);
        assert!(r.summary.contains("```"));
        assert_eq!(r.details, format!("Details\n{SEPARATOR}\nMore."));
    }

    #[test]
    fn splits_on_separator() {
        let r = split("All tests pass.\n---\n## Details\n- 12 passed", 400);
        assert_eq!(r.summary, "All tests pass.");
        assert_eq!(r.details, "## Details\n- 12 passed");
    }

    #[test]
    fn separator_with_crlf_and_spaces() {
        let r = split("Done.\r\n ---  \r\nMore here.", 400);
        assert_eq!(r.summary, "Done.");
        assert_eq!(r.details, "More here.");
    }

    #[test]
    fn leading_separator_is_not_a_split() {
        let r = split("---\nJust text. And more. And a third.", 400);
        assert_eq!(r.summary, "--- Just text. And more.");
    }

    #[test]
    fn no_separator_takes_two_sentences() {
        let r = split("One. Two! Three? Four.", 400);
        assert_eq!(r.summary, "One. Two!");
        assert_eq!(r.details, "One. Two! Three? Four.");
    }

    #[test]
    fn short_reply_has_no_details() {
        let r = split("Four.", 400);
        assert_eq!(r.summary, "Four.");
        assert_eq!(r.details, "");
    }

    #[test]
    fn decimals_do_not_end_sentences() {
        let r = split("Version 3.5 is out. It is fast. Third.", 400);
        assert_eq!(r.summary, "Version 3.5 is out. It is fast.");
    }

    #[test]
    fn summary_is_capped() {
        let long = "word ".repeat(200);
        let r = split(&long, 50);
        assert!(r.summary.chars().count() <= 51);
        assert!(r.summary.ends_with('…'));
    }

    #[test]
    fn truncates_at_sentence_boundary() {
        let t = truncate_at_sentence("First sentence here. Second sentence is longer than the cap.", 30);
        assert_eq!(t, "First sentence here.");
    }
}
