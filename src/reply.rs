//! Turns the answer, while it streams in, into speakable sentences, places to point
//! at, and drawings.
//!
//! The answer is untrusted text. Nothing in it is ever run: it can only be spoken, shown, or
//! turned into a checked [`PointTag`] or [`DrawTag`].

use crate::drawing::DrawTag;

/// Shorter pieces are joined with what follows, so "z. B." or "1." never stands alone.
const MIN_SENTENCE_CHARS: usize = 24;
/// Longest label shown next to the arrow.
pub const MAX_LABEL_CHARS: usize = 60;
/// A bracket that stays open longer than this is ordinary text.
const MAX_TAG_CHARS: usize = 1500;
const MAX_STYLE_CHARS: usize = 300;
/// A command stands between two tags, because it may contain brackets itself.
const COMMAND: &str = "[COMMAND]";
const COMMAND_END: &str = "[/COMMAND]";
const MAX_COMMAND_CHARS: usize = 1000;
const TAG_NAMES: [&str; 15] = [
    "STYLE:",
    "POINT:",
    "LANG:",
    "DRAW:",
    "BOARD:",
    "SUGGEST:",
    "PLAN:",
    "NEXT]",
    "SCROLL]",
    "TYPE]",
    "PRESS]",
    "WAIT]",
    "RUNNING]",
    "COMMAND]",
    "/COMMAND]",
];

/// A spot on one of the screenshots, in pixels of that screenshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PointTag {
    pub x: u32,
    pub y: u32,
    pub label: String,
    /// Counted from 1, as in the prompt.
    pub screen: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ReplyPart {
    /// Two-letter code of the language the answer is written in.
    Language(String),
    Sentence(String),
    Point(PointTag),
    /// Opens the picture board with this title.
    Board(String),
    Draw(DrawTag),
    /// A command for the user to type, exactly as it has to be.
    Command(String),
    /// A question that the user may want to ask next.
    Suggestion(String),
    /// How the user wants all answers from now on. Empty for no wishes.
    Style(String),
    /// Another step of a guide follows after this one.
    Next,
    /// The answer goes on once the user has scrolled.
    Scroll,
    /// The answer goes on once the user has typed something.
    Type,
    /// The answer goes on once the user has pressed a key.
    Press,
    /// Something is still loading. The answer goes on once it is there.
    Wait,
    /// A command or an installation is running. The answer goes on once it has finished.
    Running,
}

/// Incremental parser. Feed it text as it arrives and call [`ReplyParser::finish`] at the end.
#[derive(Debug, Default)]
pub struct ReplyParser {
    pending: String,
}

impl ReplyParser {
    pub fn push(&mut self, text: &str) -> Vec<ReplyPart> {
        self.pending.push_str(text);
        self.drain(false)
    }

    pub fn finish(&mut self) -> Vec<ReplyPart> {
        self.drain(true)
    }

    fn drain(&mut self, at_end: bool) -> Vec<ReplyPart> {
        let mut parts = Vec::new();
        while let Some(part) = self.next_part(at_end) {
            parts.extend(part);
        }
        parts
    }

    /// `None` means more text is needed. `Some(vec![])` means text was consumed silently.
    fn next_part(&mut self, at_end: bool) -> Option<Vec<ReplyPart>> {
        if self.pending.trim().is_empty() {
            if at_end {
                self.pending.clear();
            }
            return None;
        }
        let tag_start = find_tag_start(&self.pending);
        let speakable_end = tag_start.unwrap_or(self.pending.len());

        if let Some(end) = sentence_end(&self.pending[..speakable_end]) {
            let sentence: String = self.pending.drain(..end).collect();
            return Some(sentence_part(&sentence));
        }
        let Some(start) = tag_start else {
            if at_end {
                let rest = std::mem::take(&mut self.pending);
                return Some(sentence_part(&rest));
            }
            return None;
        };
        let rest = &self.pending[start..];
        let end = if rest.starts_with(COMMAND) {
            COMMAND_END
        } else {
            "]"
        };
        let Some(length) = rest.find(end).map(|index| index + end.len()) else {
            if at_end {
                // A tag that was cut off is never read out.
                let rest: String = self.pending.drain(..).take(start).collect();
                return Some(sentence_part(&rest));
            }
            return None;
        };
        let before: String = self.pending.drain(..start).collect();
        let tag: String = self.pending.drain(..length).collect();
        let mut parts = sentence_part(&before);
        parts.extend(parse_tag(&tag));
        Some(parts)
    }
}

/// Finds the first bracket that is, or may still become, one of our tags.
fn find_tag_start(text: &str) -> Option<usize> {
    text.match_indices('[').map(|(i, _)| i).find(|&start| {
        let rest = &text[start + 1..];
        match rest.find(']') {
            Some(end) => {
                let body = &rest[..=end];
                TAG_NAMES.iter().any(|name| body.starts_with(name))
            }
            None => {
                rest.len() <= MAX_TAG_CHARS
                    && TAG_NAMES
                        .iter()
                        .any(|name| rest.starts_with(name) || name.starts_with(rest))
            }
        }
    })
}

/// Byte offset just after the first complete sentence.
fn sentence_end(text: &str) -> Option<usize> {
    let mut chars = text.char_indices().peekable();
    let mut length = 0;
    while let Some((index, c)) = chars.next() {
        length += 1;
        let next = chars.peek().map(|&(_, next)| next);
        let ends = match c {
            '\n' => !text[..index].trim().is_empty(),
            '.' | '!' | '?' | '…' | ':' => {
                length >= MIN_SENTENCE_CHARS && next.is_some_and(char::is_whitespace)
            }
            _ => false,
        };
        if ends {
            return Some(index + c.len_utf8());
        }
    }
    None
}

fn sentence_part(text: &str) -> Vec<ReplyPart> {
    let speakable = text
        .chars()
        .filter(|c| !matches!(c, '*' | '`' | '#'))
        .collect::<String>();
    let trimmed = speakable.trim();
    if trimmed.chars().any(char::is_alphanumeric) {
        vec![ReplyPart::Sentence(trimmed.to_owned())]
    } else {
        Vec::new()
    }
}

fn parse_tag(tag: &str) -> Option<ReplyPart> {
    if let Some(command) = tag.strip_prefix(COMMAND) {
        return clean_command(command.strip_suffix(COMMAND_END)?).map(ReplyPart::Command);
    }
    let body = tag.strip_prefix('[')?.strip_suffix(']')?;
    if let Some(code) = body.strip_prefix("LANG:") {
        let code = code.trim().to_ascii_lowercase();
        let valid = code.len() == 2 && code.bytes().all(|b| b.is_ascii_lowercase());
        return valid.then_some(ReplyPart::Language(code));
    }
    if body == "NEXT" {
        return Some(ReplyPart::Next);
    }
    if body == "SCROLL" {
        return Some(ReplyPart::Scroll);
    }
    if body == "TYPE" {
        return Some(ReplyPart::Type);
    }
    if body == "PRESS" {
        return Some(ReplyPart::Press);
    }
    if body == "WAIT" {
        return Some(ReplyPart::Wait);
    }
    if body == "RUNNING" {
        return Some(ReplyPart::Running);
    }
    if let Some(question) = body.strip_prefix("SUGGEST:") {
        let question = clean_label(question);
        return (!question.is_empty()).then_some(ReplyPart::Suggestion(question));
    }
    if let Some(style) = body.strip_prefix("STYLE:") {
        let style = style.trim();
        let style = if style.eq_ignore_ascii_case("none") {
            ""
        } else {
            style
        };
        return Some(ReplyPart::Style(
            style.chars().take(MAX_STYLE_CHARS).collect(),
        ));
    }
    if let Some(title) = body.strip_prefix("BOARD:") {
        return Some(ReplyPart::Board(clean_label(title)));
    }
    if let Some(drawing) = body.strip_prefix("DRAW:") {
        return DrawTag::parse(drawing).map(ReplyPart::Draw);
    }
    parse_point(body.strip_prefix("POINT:")?).map(ReplyPart::Point)
}

/// Reads `x,y:label:screen2`. The screen part may be missing. The label may contain colons.
fn parse_point(body: &str) -> Option<PointTag> {
    let (position, rest) = body.split_once(':')?;
    let (x, y) = position.split_once(',')?;
    let (label, screen) = match rest.rsplit_once(":screen") {
        Some((label, number)) => (label, number.trim().parse().ok()?),
        None => (rest, 1),
    };
    Some(PointTag {
        x: x.trim().parse().ok()?,
        y: y.trim().parse().ok()?,
        label: clean_label(label),
        screen,
    })
}

/// Nothing is ever cut off, because a part of a command can do something else than the whole.
fn clean_command(command: &str) -> Option<String> {
    let command: String = command
        .replace("\\\n", " ")
        .chars()
        .map(|c| if c == '\t' { ' ' } else { c })
        .filter(|&c| c == '\n' || !(c.is_control() || is_invisible(c)))
        .collect();
    let command = command.trim();
    let length = command.chars().count();
    if length > MAX_COMMAND_CHARS {
        tracing::info!("ignored a command that is too long to show");
    }
    (1..=MAX_COMMAND_CHARS)
        .contains(&length)
        .then(|| command.to_owned())
}

/// Characters that could make a command look different from what it does.
fn is_invisible(c: char) -> bool {
    matches!(c,
        '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{e0000}'..='\u{e007f}')
}

pub(crate) fn clean_label(label: &str) -> String {
    label
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_LABEL_CHARS)
        .collect::<String>()
        .trim()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    fn parse_in_chunks(text: &str, size: usize) -> Vec<ReplyPart> {
        let chars: Vec<char> = text.chars().collect();
        let mut parser = ReplyParser::default();
        let mut parts: Vec<ReplyPart> = chars
            .chunks(size)
            .flat_map(|chunk| parser.push(&chunk.iter().collect::<String>()))
            .collect();
        parts.extend(parser.finish());
        parts
    }

    fn sentence(text: &str) -> ReplyPart {
        ReplyPart::Sentence(text.to_owned())
    }

    fn point(x: u32, y: u32, label: &str, screen: usize) -> ReplyPart {
        ReplyPart::Point(PointTag {
            x,
            y,
            label: label.to_owned(),
            screen,
        })
    }

    #[rstest]
    #[case(1)]
    #[case(3)]
    #[case(1000)]
    fn splits_a_full_answer_the_same_way_for_any_chunk_size(#[case] size: usize) {
        let text = "[LANG:de]\nKlick oben rechts auf das Zahnrad. Dann öffnen sich die \
                    Einstellungen.\n[POINT:1880,24:Zahnrad:screen2]";
        assert_eq!(
            parse_in_chunks(text, size),
            vec![
                ReplyPart::Language("de".into()),
                sentence("Klick oben rechts auf das Zahnrad."),
                sentence("Dann öffnen sich die Einstellungen."),
                point(1880, 24, "Zahnrad", 2),
            ]
        );
    }

    #[test]
    fn speaks_a_complete_sentence_before_the_answer_ends() {
        let mut parser = ReplyParser::default();
        let parts = parser.push("Open the settings from the top bar. Then");
        assert_eq!(parts, vec![sentence("Open the settings from the top bar.")]);
    }

    #[test]
    fn keeps_abbreviations_with_the_text_that_follows() {
        assert_eq!(
            parse_in_chunks("Nimm z. B. den blauen Knopf unten links.", 2),
            vec![sentence("Nimm z. B. den blauen Knopf unten links.")]
        );
    }

    #[rstest]
    #[case::negative("[POINT:-4,20:x]")]
    #[case::not_a_number("[POINT:NaN,20:x]")]
    #[case::too_large("[POINT:99999999999,20:x]")]
    #[case::none("[POINT:none]")]
    #[case::bad_screen("[POINT:1,2:x:screenA]")]
    #[case::bad_language("[LANG:de-CH; rm]")]
    fn drops_invalid_tags_without_reading_them_out(#[case] text: &str) {
        assert_eq!(parse_in_chunks(text, 1), vec![]);
    }

    #[test]
    fn assumes_the_first_screen_when_none_is_named() {
        assert_eq!(
            parse_in_chunks("[POINT:5,6:a: b]", 4),
            vec![point(5, 6, "a: b", 1)]
        );
    }

    #[test]
    fn shortens_long_labels_and_removes_control_characters() {
        let text = format!("[POINT:1,2:\u{7}{}:screen1]", "x".repeat(90));
        assert_eq!(
            parse_in_chunks(&text, 7),
            vec![point(1, 2, &"x".repeat(MAX_LABEL_CHARS), 1)]
        );
    }

    #[test]
    fn never_reads_out_a_tag_that_was_cut_off() {
        assert_eq!(
            parse_in_chunks("Click it. [POINT:12,3", 5),
            vec![sentence("Click it.")]
        );
    }

    #[test]
    fn reads_ordinary_brackets_and_drops_formatting_marks() {
        assert_eq!(
            parse_in_chunks("Press **[Esc]** or `q`.", 1),
            vec![sentence("Press [Esc] or q.")]
        );
    }

    #[rstest]
    #[case(1)]
    #[case(1000)]
    fn keeps_drawings_in_front_of_their_sentence(#[case] size: usize) {
        let draw = |body| ReplyPart::Draw(DrawTag::parse(body).unwrap());
        assert_eq!(
            parse_in_chunks(
                "[BOARD:A pump] [DRAW:circle|500,350,90,90|blue fill|Wheel|board] The wheel turns. \
                 [DRAW:nonsense] [DRAW:flow|0,350,400,350|blue|Water|board]Water comes in here.",
                size
            ),
            vec![
                ReplyPart::Board("A pump".into()),
                draw("circle|500,350,90,90|blue fill|Wheel|board"),
                sentence("The wheel turns."),
                draw("flow|0,350,400,350|blue|Water|board"),
                sentence("Water comes in here."),
            ]
        );
    }

    #[rstest]
    #[case(1)]
    #[case(1000)]
    fn reads_the_end_of_a_guide_and_suggestions(#[case] size: usize) {
        assert_eq!(
            parse_in_chunks(
                "Click [Next] there now. [NEXT][SCROLL][TYPE][PRESS][WAIT][RUNNING]\
                 [PLAN:1 this. 2 that.][SUGGEST:And then?][SUGGEST: ]",
                size
            ),
            vec![
                sentence("Click [Next] there now."),
                ReplyPart::Next,
                ReplyPart::Scroll,
                ReplyPart::Type,
                ReplyPart::Press,
                ReplyPart::Wait,
                ReplyPart::Running,
                ReplyPart::Suggestion("And then?".into()),
            ]
        );
    }

    #[rstest]
    #[case("Sure. [STYLE: Short answers. ]", "Short answers.")]
    #[case("Sure. [STYLE:none]", "")]
    fn reads_the_style(#[case] text: &str, #[case] style: &str) {
        let expected = vec![sentence("Sure."), ReplyPart::Style(style.into())];
        assert_eq!(parse_in_chunks(text, 3), expected);
    }

    #[rstest]
    #[case(1)]
    #[case(7)]
    #[case(1000)]
    fn keeps_a_command_exactly_and_never_reads_it_out(#[case] size: usize) {
        let command = r#"[[ -f "$HOME/a.txt" ]] && grep -E '^[a-z]+. `x`' *.md | sed 's#a#b#'"#;
        assert_eq!(
            parse_in_chunks(
                &format!("[COMMAND]{command}[/COMMAND]Type the command that you see. [TYPE]"),
                size
            ),
            vec![
                ReplyPart::Command(command.into()),
                sentence("Type the command that you see."),
                ReplyPart::Type,
            ]
        );
    }

    #[rstest]
    #[case::spaces_around("\n ls -l \n", Some("ls -l"))]
    #[case::wrapped("nix flake \\\n  update", Some("nix flake    update"))]
    #[case::hidden_characters("ls \u{202e}-l\u{200b}\u{1b}", Some("ls -l"))]
    #[case::empty("  ", None)]
    fn cleans_a_command(#[case] text: &str, #[case] command: Option<&str>) {
        assert_eq!(clean_command(text).as_deref(), command);
    }

    #[test]
    fn never_shows_a_part_of_a_command() {
        assert_eq!(clean_command(&"x".repeat(MAX_COMMAND_CHARS + 1)), None);
        let cut_off = parse_in_chunks("Type this now. [COMMAND]rm -r /home/me/old", 5);
        assert_eq!(cut_off, vec![sentence("Type this now.")]);
    }

    #[test]
    fn stays_silent_on_empty_answers() {
        assert_eq!(parse_in_chunks(" \n\n ", 1), vec![]);
    }
}
