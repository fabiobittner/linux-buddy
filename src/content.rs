//! Finds the words, symbols and small pictures on a screenshot, so that boxes enclose whole lines
//! and labels don't cover what the user wants to read.

use std::collections::{HashMap, hash_map::Entry};

use anyhow::{Context, Result};
use image::GrayImage;

use crate::gesture::Area;

/// Steps of brightness from one pixel to the next, out of 255.
const MIN_EDGE: u8 = 32;
/// Letters this close to each other belong to one word.
const LETTER_GAP: u32 = 3;
/// Longer lines are borders of windows and the like, and would connect what lies next to them.
const MAX_LINE: (usize, usize) = (150, 60);
/// Smaller ones are noise.
const MIN_SIZE: f64 = 3.0;
/// How much of a word has to be in a box, across and down, for all of it to belong there.
const MIN_INSIDE: (f64, f64) = (0.5, 1.0 / 3.0);
/// How far around a mark its label may go, as shares of the screen.
const AROUND: (f64, f64) = (0.35, 0.12);
/// Enough for a wall of text, and little enough to compare with every place for a label.
const MAX_NEARBY: usize = 600;

/// The rectangles around all words, symbols and small pictures, in pixels.
pub fn find(jpeg: &[u8]) -> Result<Vec<Area>> {
    let picture = image::load_from_memory(jpeg).context("the picture is damaged")?;
    Ok(pieces(&picture.into_luma8()))
}

fn pieces(picture: &GrayImage) -> Vec<Area> {
    let (width, height) = (picture.width() as usize, picture.height() as usize);
    let ink = without_long_lines(&edges(picture), width, height);
    let mut groups = Groups::default();
    // The stretches of ink in the row above, each with its group.
    let mut above: Vec<(u32, u32, usize)> = Vec::new();
    for (row, y) in ink.chunks_exact(width.max(1)).zip(0u32..) {
        let mut current = Vec::new();
        let mut first = 0;
        for (left, right) in stretches(row) {
            let group = groups.add(Area {
                left: f64::from(left),
                top: f64::from(y),
                right: f64::from(right),
                bottom: f64::from(y + 1),
            });
            while above.get(first).is_some_and(|(_, end, _)| *end < left) {
                first += 1;
            }
            for (start, _, other) in &above[first..] {
                if *start > right {
                    break;
                }
                groups.join(group, *other);
            }
            current.push((left, right, group));
        }
        above = current;
    }
    groups.areas()
}

/// Whether each pixel differs clearly from the one beside or below it.
fn edges(picture: &GrayImage) -> Vec<bool> {
    let width = picture.width() as usize;
    let pixels = picture.as_raw();
    let mut ink = vec![false; pixels.len()];
    for (i, &value) in pixels.iter().enumerate() {
        let beside = ((i + 1) % width != 0).then_some(i + 1);
        for other in [beside, Some(i + width)].into_iter().flatten() {
            if let Some(&next) = pixels.get(other)
                && value.abs_diff(next) >= MIN_EDGE
            {
                ink[i] = true;
                ink[other] = true;
            }
        }
    }
    ink
}

fn without_long_lines(ink: &[bool], width: usize, height: usize) -> Vec<bool> {
    let mut rest = ink.to_vec();
    let mut clear = |count: usize, longest: usize, at: &dyn Fn(usize) -> usize| {
        let mut start = 0;
        for i in 0..=count {
            if i < count && ink[at(i)] {
                continue;
            }
            if i - start > longest {
                (start..i).for_each(|k| rest[at(k)] = false);
            }
            start = i + 1;
        }
    };
    for y in 0..height {
        clear(width, MAX_LINE.0, &|x| y * width + x);
    }
    for x in 0..width {
        clear(height, MAX_LINE.1, &|y| y * width + x);
    }
    rest
}

/// Where the ink in a row begins and ends. Small gaps don't count.
fn stretches(row: &[bool]) -> Vec<(u32, u32)> {
    let mut found: Vec<(u32, u32)> = Vec::new();
    for (x, _) in (0u32..).zip(row).filter(|(_, is_ink)| **is_ink) {
        match found.last_mut() {
            Some((_, end)) if x <= *end + LETTER_GAP => *end = x + 1,
            _ => found.push((x, x + 1)),
        }
    }
    found
}

/// Stretches that touch each other, each group with the rectangle around it.
#[derive(Default)]
struct Groups {
    parents: Vec<usize>,
    areas: Vec<Area>,
}

impl Groups {
    fn add(&mut self, area: Area) -> usize {
        self.parents.push(self.parents.len());
        self.areas.push(area);
        self.parents.len() - 1
    }

    fn root(&mut self, mut group: usize) -> usize {
        while self.parents[group] != group {
            self.parents[group] = self.parents[self.parents[group]];
            group = self.parents[group];
        }
        group
    }

    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.root(a), self.root(b));
        if a != b {
            self.parents[b] = a;
            self.areas[a] = around(self.areas[a], self.areas[b]);
        }
    }

    fn areas(self) -> Vec<Area> {
        self.areas
            .into_iter()
            .enumerate()
            .filter(|(i, area)| {
                self.parents[*i] == *i && area.width().max(area.height()) >= MIN_SIZE
            })
            .map(|(_, area)| area)
            .collect()
    }
}

fn around(a: Area, b: Area) -> Area {
    Area {
        left: a.left.min(b.left),
        top: a.top.min(b.top),
        right: a.right.max(b.right),
        bottom: a.bottom.max(b.bottom),
    }
}

/// How much of the piece is in the box, across and down.
fn inside(piece: &Area, area: &Area) -> (f64, f64) {
    let share = |start: f64, end: f64, from: f64, to: f64| {
        (end.min(to) - start.max(from)).max(0.0) / (end - start).max(1.0)
    };
    (
        share(piece.left, piece.right, area.left, area.right),
        share(piece.top, piece.bottom, area.top, area.bottom),
    )
}

/// Claude only estimates where a box goes, so its edges can run through a line of text. This moves
/// them behind the words that belong to the box, and in front of those that don't.
pub fn fit(area: Area, content: &[Area]) -> Area {
    let (across, down) = MIN_INSIDE;
    let mut words: Option<Area> = None;
    let mut others = Vec::new();
    for piece in content {
        // A box around one word must not grow to the picture that the word lies on.
        if piece.width() > area.width() || piece.height() > area.height() {
            continue;
        }
        let (x, y) = inside(piece, &area);
        if x >= across && y >= down {
            words = Some(words.map_or(*piece, |words| around(words, *piece)));
        } else if x > 0.0 && y > 0.0 {
            others.push((piece, x, y));
        }
    }
    let Some(words) = words else {
        return area;
    };
    let mut fitted = around(area, words);
    for (piece, x, y) in others {
        if x >= across && piece.top >= words.bottom {
            fitted.bottom = fitted.bottom.min(piece.top);
        } else if x >= across && piece.bottom <= words.top {
            fitted.top = fitted.top.max(piece.bottom);
        } else if y >= down && piece.left >= words.right {
            fitted.right = fitted.right.min(piece.left);
        } else if y >= down && piece.right <= words.left {
            fitted.left = fitted.left.max(piece.right);
        }
    }
    fitted
}

/// What the label of a mark could cover.
pub fn nearby(mark: Area, content: &[Area], (width, height): (f64, f64)) -> Vec<Area> {
    let reach = (width * AROUND.0, height * AROUND.1);
    let distance = |piece: &Area| {
        let across = (mark.left - piece.right).max(piece.left - mark.right);
        let down = (mark.top - piece.bottom).max(piece.top - mark.bottom);
        (across.max(0.0), down.max(0.0))
    };
    let mut near: Vec<_> = content
        .iter()
        .map(|piece| (distance(piece), *piece))
        .filter(|((across, down), _)| *across < reach.0 && *down < reach.1)
        .collect();
    near.sort_by(|((ax, ay), _), ((bx, by), _)| (ax + ay).total_cmp(&(bx + by)));
    near.truncate(MAX_NEARBY);
    near.into_iter().map(|(_, piece)| piece).collect()
}

/// What each screen shows. Only looked for once a mark needs it.
#[derive(Default)]
pub struct Contents(HashMap<u32, Vec<Area>>);

impl Contents {
    pub async fn of(&mut self, monitor: u32, jpeg: &[u8]) -> &[Area] {
        if let Entry::Vacant(unknown) = self.0.entry(monitor) {
            let jpeg = jpeg.to_vec();
            let found = tokio::task::spawn_blocking(move || find(&jpeg)).await;
            let content = found
                .map_err(anyhow::Error::from)
                .flatten()
                .unwrap_or_else(|error| {
                    tracing::warn!("the marks don't know what lies below them: {error:#}");
                    Vec::new()
                });
            unknown.insert(content);
        }
        &self.0[&monitor]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Luma;
    use rstest::rstest;

    fn area(left: f64, top: f64, right: f64, bottom: f64) -> Area {
        Area {
            left,
            top,
            right,
            bottom,
        }
    }

    /// Letters are 5 wide and 12 high, with 2 between them.
    fn write(picture: &mut GrayImage, x: u32, y: u32, letters: u32) {
        for letter in 0..letters {
            for dx in 0..5 {
                for dy in 0..12 {
                    picture.put_pixel(x + 7 * letter + dx, y + dy, Luma([230]));
                }
            }
        }
    }

    #[test]
    fn finds_words_but_no_borders() {
        let mut picture = GrayImage::from_pixel(400, 200, Luma([30]));
        write(&mut picture, 20, 20, 5);
        write(&mut picture, 70, 20, 3);
        for x in 5..395 {
            picture.put_pixel(x, 10, Luma([230]));
        }
        for y in 10..190 {
            picture.put_pixel(17, y, Luma([230]));
        }
        let mut found = pieces(&picture);
        found.retain(|piece| piece.width() > 8.0);
        found.sort_by(|a, b| a.left.total_cmp(&b.left));
        assert_eq!(found.len(), 2, "{found:?}");
        for (piece, expected) in found
            .iter()
            .zip([area(20.0, 20.0, 53.0, 32.0), area(70.0, 20.0, 89.0, 32.0)])
        {
            let both = [
                (piece.left, expected.left),
                (piece.top, expected.top),
                (piece.right, expected.right),
                (piece.bottom, expected.bottom),
            ];
            assert!(
                both.iter().all(|(a, b)| (a - b).abs() <= 1.0),
                "{piece:?} instead of {expected:?}"
            );
        }
    }

    #[rstest]
    #[case::cuts_through_the_last_line(area(8.0, 8.0, 200.0, 47.0), area(8.0, 8.0, 200.0, 52.0))]
    #[case::cuts_through_a_word(area(8.0, 8.0, 95.0, 55.0), area(8.0, 8.0, 100.0, 55.0))]
    #[case::touches_the_next_line(area(8.0, 8.0, 200.0, 62.0), area(8.0, 8.0, 200.0, 60.0))]
    #[case::has_room(area(4.0, 4.0, 210.0, 56.0), area(4.0, 4.0, 210.0, 56.0))]
    #[case::surrounds_nothing(area(300.0, 8.0, 350.0, 30.0), area(300.0, 8.0, 350.0, 30.0))]
    fn fits_a_box_to_whole_lines(#[case] estimate: Area, #[case] expected: Area) {
        let words = [10.0, 40.0, 60.0].map(|top| {
            [
                area(10.0, top, 40.0, top + 12.0),
                area(50.0, top, 100.0, top + 12.0),
            ]
        });
        assert_eq!(fit(estimate, &words.concat()), expected);
    }

    #[test]
    fn a_box_around_a_word_does_not_grow_to_the_picture_below_it() {
        let word = area(50.0, 50.0, 90.0, 62.0);
        let photo = area(0.0, 0.0, 100.0, 100.0);
        assert_eq!(fit(word, &[photo, word]), word);
    }

    #[test]
    fn keeps_what_a_label_could_cover() {
        let mark = area(400.0, 400.0, 500.0, 420.0);
        let near = area(520.0, 400.0, 560.0, 412.0);
        let far = area(400.0, 800.0, 500.0, 812.0);
        assert_eq!(nearby(mark, &[far, near], (1000.0, 1000.0)), [near]);
    }

    #[tokio::test]
    async fn a_damaged_picture_has_no_content() {
        assert!(Contents::default().of(0, b"no picture").await.is_empty());
    }
}
