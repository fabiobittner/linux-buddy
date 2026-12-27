//! Screenshots: cutting them per monitor, sizing them for Claude, and mapping points back.

use std::io::Cursor;

use anyhow::{Context, Result, ensure};
use image::{DynamicImage, codecs::jpeg::JpegEncoder, imageops::FilterType};
use serde::Deserialize;

use crate::reply::PointTag;

/// Limits up to which current Claude models read an image without shrinking it themselves.
/// <https://platform.claude.com/docs/en/build-with-claude/vision-coordinates.md>
const MAX_EDGE: u32 = 2576;
const MAX_VISUAL_TOKENS: u32 = 4784;
const PATCH: u32 = 28;
const JPEG_QUALITY: u8 = 85;

/// A monitor in the desktop's own coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct Monitor {
    pub index: u32,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// The picture of one monitor, ready to send.
#[derive(Debug, Clone, PartialEq)]
pub struct Screen {
    pub monitor: u32,
    pub width: u32,
    pub height: u32,
    pub has_pointer: bool,
    pub jpeg: Vec<u8>,
}

/// A spot on one monitor. `x` and `y` run from 0 to 1, so display scaling never matters.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub monitor: u32,
    pub x: f64,
    pub y: f64,
    pub label: String,
}

/// Cuts one picture of the whole desktop into one picture per monitor.
pub fn split_by_monitor(
    desktop: &DynamicImage,
    monitors: &[Monitor],
    pointer_monitor: u32,
) -> Result<Vec<Screen>> {
    ensure!(!monitors.is_empty(), "the desktop reported no monitors");
    let left = monitors.iter().map(|m| m.x).min().unwrap_or(0);
    let top = monitors.iter().map(|m| m.y).min().unwrap_or(0);
    let right = monitors.iter().map(|m| m.x + m.width as i32).max().unwrap_or(0);
    // With display scaling the picture has more pixels than the desktop has units.
    let ratio = f64::from(desktop.width()) / f64::from((right - left).max(1));
    let to_pixels = |value: f64| (value * ratio).round() as u32;

    monitors
        .iter()
        .map(|monitor| {
            let part = desktop.crop_imm(
                to_pixels(f64::from(monitor.x - left)),
                to_pixels(f64::from(monitor.y - top)),
                to_pixels(f64::from(monitor.width)),
                to_pixels(f64::from(monitor.height)),
            );
            encode(&part, monitor.index, monitor.index == pointer_monitor)
        })
        .collect()
}

/// Prepares a picture that stands for a single screen.
pub fn whole_picture(picture: &DynamicImage) -> Result<Screen> {
    encode(picture, 0, true)
}

fn encode(picture: &DynamicImage, monitor: u32, has_pointer: bool) -> Result<Screen> {
    ensure!(
        picture.width() > 0 && picture.height() > 0,
        "the screenshot does not cover monitor {}",
        monitor + 1
    );
    let (width, height) = size_for_claude(picture.width(), picture.height());
    let resized = if (width, height) == (picture.width(), picture.height()) {
        picture.to_rgb8()
    } else {
        picture.resize_exact(width, height, FilterType::Triangle).to_rgb8()
    };
    let mut jpeg = Cursor::new(Vec::new());
    resized
        .write_with_encoder(JpegEncoder::new_with_quality(&mut jpeg, JPEG_QUALITY))
        .context("could not compress the screenshot")?;
    Ok(Screen { monitor, width, height, has_pointer, jpeg: jpeg.into_inner() })
}

/// Largest size with the same shape that Claude reads as it is. Because the picture is sent at
/// this size, the coordinates in the answer need no conversion.
fn size_for_claude(width: u32, height: u32) -> (u32, u32) {
    let fits = |w: u32, h: u32| {
        let (columns, rows) = (w.div_ceil(PATCH), h.div_ceil(PATCH));
        columns * PATCH <= MAX_EDGE
            && rows * PATCH <= MAX_EDGE
            && columns * rows <= MAX_VISUAL_TOKENS
    };
    if fits(width, height) {
        return (width, height);
    }
    let scaled = |w: u32| {
        let h = (f64::from(w) * f64::from(height) / f64::from(width)).round() as u32;
        (w, h.max(1))
    };
    let (mut fitting, mut too_big) = (1, width);
    while fitting + 1 < too_big {
        let middle = (fitting + too_big) / 2;
        let (w, h) = scaled(middle);
        if fits(w, h) {
            fitting = middle;
        } else {
            too_big = middle;
        }
    }
    scaled(fitting)
}

/// Checks a point from the answer against the pictures that were really sent.
pub fn locate(tag: &PointTag, screens: &[Screen]) -> Option<Target> {
    let screen = screens.get(tag.screen.checked_sub(1)?)?;
    if tag.x >= screen.width || tag.y >= screen.height {
        return None;
    }
    // The middle of the pixel, so that the last pixel stays below 1.
    let share = |pixel: u32, size: u32| (f64::from(pixel) + 0.5) / f64::from(size);
    Some(Target {
        monitor: screen.monitor,
        x: share(tag.x, screen.width),
        y: share(tag.y, screen.height),
        label: tag.label.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};
    use rstest::rstest;

    fn monitor(index: u32, x: i32, y: i32, width: u32, height: u32) -> Monitor {
        Monitor { index, x, y, width, height }
    }

    fn colour_in_the_middle(screen: &Screen) -> [u8; 3] {
        let picture = image::load_from_memory(&screen.jpeg).unwrap().to_rgb8();
        picture.get_pixel(screen.width / 2, screen.height / 2).0
    }

    fn close(a: [u8; 3], b: [u8; 3]) -> bool {
        a.iter().zip(b).all(|(a, b)| a.abs_diff(b) < 8)
    }

    #[rstest]
    #[case::common_laptop(1920, 1200, (1920, 1200))]
    #[case::four_k(3840, 2160, (2550, 1434))]
    #[case::tiny(1, 1, (1, 1))]
    fn sizes_pictures_like_claude_does(
        #[case] width: u32,
        #[case] height: u32,
        #[case] expected: (u32, u32),
    ) {
        let (w, h) = size_for_claude(width, height);
        assert!(w.div_ceil(28) * h.div_ceil(28) <= MAX_VISUAL_TOKENS && w <= MAX_EDGE);
        assert!(w.abs_diff(expected.0) <= 28 && h.abs_diff(expected.1) <= 28, "{w}x{h}");
    }

    #[test]
    fn cuts_each_monitor_out_of_a_scaled_desktop_picture() {
        // Two monitors of 100x50 units side by side, the left one starting at -100, at 200 %.
        let picture =
            RgbImage::from_fn(
                400,
                100,
                |x, _| {
                    if x < 200 { Rgb([250, 0, 0]) } else { Rgb([0, 0, 250]) }
                },
            );
        let monitors = [monitor(0, 0, 0, 100, 50), monitor(1, -100, 0, 100, 50)];
        let screens = split_by_monitor(&picture.into(), &monitors, 1).unwrap();

        assert_eq!((screens[0].width, screens[0].height), (200, 100));
        assert!(close(colour_in_the_middle(&screens[0]), [0, 0, 250]));
        assert!(close(colour_in_the_middle(&screens[1]), [250, 0, 0]));
        assert!(!screens[0].has_pointer && screens[1].has_pointer);
    }

    #[test]
    fn fails_when_the_picture_does_not_cover_a_monitor() {
        let picture = DynamicImage::new_rgb8(100, 50);
        let monitors = [monitor(0, 0, 0, 100, 50), monitor(1, 0, 50, 100, 50)];
        assert!(split_by_monitor(&picture, &monitors, 0).is_err());
        assert!(split_by_monitor(&picture, &[], 0).is_err());
    }

    fn sent(monitor: u32) -> Screen {
        Screen { monitor, width: 200, height: 100, has_pointer: false, jpeg: vec![] }
    }

    fn tag(x: u32, y: u32, screen: usize) -> PointTag {
        PointTag { x, y, label: "OK".into(), screen }
    }

    #[test]
    fn maps_a_point_to_the_monitor_it_was_seen_on() {
        let target = locate(&tag(100, 25, 2), &[sent(0), sent(7)]).unwrap();
        assert_eq!(target.monitor, 7);
        assert!((target.x - 0.5025).abs() < 1e-9 && (target.y - 0.255).abs() < 1e-9);
    }

    #[rstest]
    #[case::screen_zero(tag(1, 1, 0))]
    #[case::unknown_screen(tag(1, 1, 2))]
    #[case::right_of_the_picture(tag(200, 1, 1))]
    #[case::below_the_picture(tag(1, 100, 1))]
    fn rejects_points_outside_the_pictures(#[case] tag: PointTag) {
        assert_eq!(locate(&tag, &[sent(0)]), None);
    }
}
