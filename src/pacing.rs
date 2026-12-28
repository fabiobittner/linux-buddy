//! Keeps the voice and what appears on the screen together.

use std::time::Duration;

use crate::drawing::Cue;

/// Shorter pieces would sound chopped.
const MIN_PART_CHARS: usize = 12;
/// Drawings that no word belongs to follow each other after this much text, about a second.
const MAX_CUE_CHARS: usize = 18;
/// Shorter words of a label, such as "of", also stand elsewhere in a sentence.
const MIN_WORD_CHARS: usize = 4;
/// The voice does not take exactly the same time for each letter.
const CAUTION: f64 = 1.2;

/// Cuts a long sentence behind its first comma, where a speaker pauses anyway.
pub fn split_for_quick_start(sentence: &str) -> (&str, &str) {
    let marks = [',', ';', ':', '–', '—', '，', '、'];
    sentence
        .match_indices(marks)
        .map(|(index, mark)| sentence.split_at(index + mark.len()))
        // A comma inside a number has no space behind it.
        .filter(|(_, rest)| rest.starts_with(' '))
        .map(|(beginning, rest)| (beginning, rest.trim_start()))
        .find(|(beginning, rest)| {
            [beginning, rest].iter().all(|part| part.chars().count() >= MIN_PART_CHARS)
        })
        .unwrap_or((sentence, ""))
}

/// How long the beginning has to wait so that the rest is ready when it ends. `took` is the time
/// that the voice needed to prepare the beginning, and `length` how long that part sounds.
pub fn wait_for_rest(beginning: &str, rest: &str, took: Duration, length: Duration) -> Duration {
    let share = rest.chars().count() as f64 / beginning.chars().count().max(1) as f64;
    took.mul_f64(share * CAUTION).saturating_sub(length)
}

/// Sorts what appears during a sentence by when it appears. The number says before which letter of
/// the sentence.
///
/// A drawing appears together with the word that it is labelled with. The others are spread over
/// the sentence, but come before the labelled ones that follow them.
pub fn place(text: &str, cues: Vec<Cue>) -> Vec<(usize, Cue)> {
    let text: Vec<char> = text.to_lowercase().chars().collect();
    let drawings = cues.iter().filter(|cue| matches!(cue, Cue::Draw(_))).count().max(1);
    let step = (text.len() / drawings).min(MAX_CUE_CHARS);
    let words: Vec<_> = cues
        .iter()
        .map(|cue| match cue {
            Cue::Draw(drawing) => find_label(&text, &drawing.label),
            Cue::Point(_) | Cue::Board(_) => None,
        })
        .collect();
    let (mut number, mut previous) = (0, 0);
    let mut placed: Vec<_> = cues
        .into_iter()
        .enumerate()
        .map(|(index, cue)| {
            if !matches!(cue, Cue::Draw(_)) {
                return (0, cue);
            }
            let position = words[index].unwrap_or_else(|| {
                let next = words[index..].iter().flatten().min().copied().unwrap_or(text.len());
                (number * step).min(next).max(previous)
            });
            number += 1;
            previous = position;
            (position, cue)
        })
        .collect();
    placed.sort_by_key(|(position, _)| *position);
    placed
}

/// Where the label, or else one of its longer words, begins in the sentence.
fn find_label(text: &[char], label: &str) -> Option<usize> {
    let label = label.to_lowercase();
    let words = label
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| word.chars().count() >= MIN_WORD_CHARS);
    std::iter::once(label.trim()).chain(words).find_map(|part| find_word(text, part))
}

fn find_word(text: &[char], word: &str) -> Option<usize> {
    let word: Vec<char> = word.chars().collect();
    if word.is_empty() {
        return None;
    }
    let is_start = |index: usize| index == 0 || !text[index - 1].is_alphanumeric();
    text.windows(word.len())
        .enumerate()
        .find(|(index, part)| *part == word && is_start(*index))
        .map(|(index, _)| index)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::{Color, Drawing, Shape, Surface};
    use rstest::rstest;

    #[rstest]
    #[case("Click on Sound.", "Click on Sound.", "")]
    #[case(
        "Click on Sound on the left, because the volume is there.",
        "Click on Sound on the left,",
        "because the volume is there."
    )]
    #[case("Yes, that is the right one to click.", "Yes, that is the right one to click.", "")]
    #[case("It costs about 1,000,000 dollars.", "It costs about 1,000,000 dollars.", "")]
    fn starts_long_sentences_early(
        #[case] text: &str,
        #[case] beginning: &str,
        #[case] rest: &str,
    ) {
        assert_eq!(split_for_quick_start(text), (beginning, rest));
    }

    #[rstest]
    #[case::fast_computer(200, 0)]
    #[case::slow_computer(2_000, 2_400 * 2 - 1_500)]
    fn begins_later_if_the_rest_takes_long(#[case] took: u64, #[case] wait: u64) {
        let [took, length, wait] = [took, 1_500, wait].map(Duration::from_millis);
        let actual = wait_for_rest("Ten chars,", "and here are twenty.", took, length);
        assert!(actual.abs_diff(wait) < Duration::from_millis(1), "{actual:?}");
    }

    /// Shows the first letters of the word that each drawing appears with.
    fn placed(text: &str, labels: &[&str]) -> Vec<String> {
        let draw = |label: &&str| {
            Cue::Draw(Drawing {
                surface: Surface::Board,
                shape: Shape::Box,
                color: Color::Red,
                is_filled: false,
                points: vec![],
                label: (*label).to_owned(),
            })
        };
        place(text, labels.iter().map(draw).collect())
            .into_iter()
            .map(|(position, cue)| {
                let Cue::Draw(drawing) = cue else { unreachable!() };
                let word: String = text.chars().skip(position).take(4).collect();
                format!("{}: {word}", drawing.label)
            })
            .collect()
    }

    #[rstest]
    #[case::at_their_words(&["Fan", "Compressor"], &["Fan: fan ", "Compressor: comp"])]
    #[case::in_the_order_of_the_words(&["Compressor", "Fan"], &["Fan: fan ", "Compressor: comp"])]
    #[case::by_one_word_of_the_label(&["Old compressor"], &["Old compressor: comp"])]
    #[case::without_a_word(&["", "X"], &[": The ", "X: past"])]
    #[case::before_what_builds_on_it(&["Y", "", "Fan"], &["Y: The ", ": fan ", "Fan: fan "])]
    fn places_drawings(#[case] labels: &[&str], #[case] expected: &[&str]) {
        assert_eq!(placed("The fan moves air past the compressor.", labels), expected);
    }
}
