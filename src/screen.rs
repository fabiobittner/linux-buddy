//! Screenshots: cutting them per monitor, sizing them for Claude, and mapping points back.

use std::io::Cursor;

use anyhow::{Context, Result, ensure};
use image::{DynamicImage, RgbImage, codecs::jpeg::JpegEncoder, imageops::FilterType};
use serde::Deserialize;

use crate::{
    gesture::{Area, circled},
    reply::PointTag,
};

/// Limits up to which current Claude models read an image without shrinking it themselves.
/// <https://platform.claude.com/docs/en/build-with-claude/vision-coordinates.md>
const MAX_EDGE: u32 = 2576;
const MAX_VISUAL_TOKENS: u32 = 4784;
const PATCH: u32 = 28;
const JPEG_QUALITY: u8 = 85;
/// How much more than the circle the close-up shows on each side, as a share of its size.
const MARGIN: f64 = 0.15;
const MAX_ZOOM: u32 = 4;
const CLOSE_UP_EDGE: u32 = 800;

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
    /// Where the mouse was when the question ended, in pixels of the picture.
    pub pointer: Option<(u32, u32)>,
    pub circled: Option<CloseUp>,
}

/// What the user circled with the mouse, larger than on the whole picture.
#[derive(Debug, Clone, PartialEq)]
pub struct CloseUp {
    /// Left, top, right and bottom, in pixels of the whole picture.
    pub area: [u32; 4],
    pub jpeg: Vec<u8>,
}

/// One position of the mouse while the user was speaking. `x` and `y` run from 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Trace {
    pub monitor: u32,
    pub x: f64,
    pub y: f64,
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
    let right = monitors
        .iter()
        .map(|m| m.x + m.width as i32)
        .max()
        .unwrap_or(0);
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
        picture
            .resize_exact(width, height, FilterType::Triangle)
            .to_rgb8()
    };
    let jpeg = compress(&resized)?;
    Ok(Screen {
        monitor,
        width,
        height,
        has_pointer,
        jpeg,
        pointer: None,
        circled: None,
    })
}

fn compress(picture: &RgbImage) -> Result<Vec<u8>> {
    let mut jpeg = Cursor::new(Vec::new());
    picture
        .write_with_encoder(JpegEncoder::new_with_quality(&mut jpeg, JPEG_QUALITY))
        .context("could not compress the screenshot")?;
    Ok(jpeg.into_inner())
}

/// Notes where the mouse went while the user was speaking, and what they circled.
pub fn add_trail(screens: &mut [Screen], trail: &[Trace]) -> Result<()> {
    let Some(last) = trail.last() else {
        return Ok(());
    };
    for screen in screens.iter_mut() {
        let (width, height) = (f64::from(screen.width), f64::from(screen.height));
        screen.has_pointer = screen.monitor == last.monitor;
        screen.pointer = screen.has_pointer.then(|| {
            (
                (last.x * width).round() as u32,
                (last.y * height).round() as u32,
            )
        });
        let path: Vec<_> = trail
            .iter()
            .filter(|trace| trace.monitor == screen.monitor)
            .map(|trace| (trace.x * width, trace.y * height))
            .collect();
        if let Some(area) = circled(&path) {
            screen.circled = Some(close_up(screen, &area)?);
        }
    }
    Ok(())
}

fn close_up(screen: &Screen, area: &Area) -> Result<CloseUp> {
    // People draw their circles a little too small as often as too large.
    // Each direction has its own margin, or a flat circle around one line would include the next.
    let (beside, above) = (area.width() * MARGIN, area.height() * MARGIN);
    let bound = |value: f64, size: u32| value.round().clamp(0.0, f64::from(size)) as u32;
    let left = bound(area.left - beside, screen.width);
    let top = bound(area.top - above, screen.height);
    let right = bound(area.right + beside, screen.width).max(left + 1);
    let bottom = bound(area.bottom + above, screen.height).max(top + 1);
    let whole = image::load_from_memory(&screen.jpeg).context("the picture is damaged")?;
    let part = whole.crop_imm(left, top, right - left, bottom - top);
    let edge = part.width().max(part.height()).max(1);
    // Small symbols are easier to recognise when they are larger.
    let edge = (edge * MAX_ZOOM).clamp(1, CLOSE_UP_EDGE.max(edge));
    let larger = part.resize(edge, edge, FilterType::CatmullRom).to_rgb8();
    Ok(CloseUp {
        area: [left, top, right, bottom],
        jpeg: compress(&larger)?,
    })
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
        Monitor {
            index,
            x,
            y,
            width,
            height,
        }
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
        assert!(
            w.abs_diff(expected.0) <= 28 && h.abs_diff(expected.1) <= 28,
            "{w}x{h}"
        );
    }

    #[test]
    fn notes_the_mouse_and_enlarges_what_was_circled() {
        let picture = RgbImage::from_fn(400, 200, |x, y| {
            if (90..110).contains(&x) && (90..110).contains(&y) {
                Rgb([250, 0, 0])
            } else {
                Rgb([250, 250, 250])
            }
        });
        let mut screens = [encode(&picture.into(), 7, false).unwrap()];
        let trail: Vec<_> = (0..=40)
            .map(|i| f64::from(i) / 40.0 * std::f64::consts::TAU)
            .map(|angle| Trace {
                monitor: 7,
                x: (100.0 + 20.0 * angle.cos()) / 400.0,
                y: (100.0 + 20.0 * angle.sin()) / 200.0,
            })
            .collect();
        add_trail(&mut screens, &trail).unwrap();
        assert_eq!(screens[0].pointer, Some((120, 100)));
        let close_up = screens[0].circled.clone().unwrap();
        assert_eq!(close_up.area, [74, 74, 126, 126]);
        let larger = image::load_from_memory(&close_up.jpeg).unwrap().to_rgb8();
        assert_eq!(larger.dimensions(), (208, 208));
        assert!(close(larger.get_pixel(104, 104).0, [250, 0, 0]));
    }

    #[test]
    fn a_flat_circle_around_one_line_leaves_out_the_next() {
        let screen = encode(&RgbImage::new(1920, 1200).into(), 0, true).unwrap();
        // Around a line that is 64 high, with 16 to the lines above and below it.
        let area = Area {
            left: 745.0,
            top: 500.0,
            right: 1516.0,
            bottom: 585.0,
        };
        let [_, top, _, bottom] = close_up(&screen, &area).unwrap().area;
        assert_eq!((top, bottom), (487, 598));
    }

    #[test]
    fn a_still_mouse_circles_nothing() {
        let mut screens = [encode(&RgbImage::new(10, 10).into(), 0, true).unwrap()];
        add_trail(&mut screens, &[]).unwrap();
        assert_eq!(screens[0].pointer, None);
        add_trail(
            &mut screens,
            &[Trace {
                monitor: 0,
                x: 0.5,
                y: 0.5,
            }],
        )
        .unwrap();
        assert_eq!(
            (screens[0].pointer, screens[0].circled.is_none()),
            (Some((5, 5)), true)
        );
    }

    #[test]
    fn cuts_each_monitor_out_of_a_scaled_desktop_picture() {
        // Two monitors of 100x50 units side by side, the left one starting at -100, at 200 %.
        let picture = RgbImage::from_fn(400, 100, |x, _| {
            if x < 200 {
                Rgb([250, 0, 0])
            } else {
                Rgb([0, 0, 250])
            }
        });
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
        Screen {
            monitor,
            width: 200,
            height: 100,
            has_pointer: false,
            jpeg: vec![],
            pointer: None,
            circled: None,
        }
    }

    fn tag(x: u32, y: u32, screen: usize) -> PointTag {
        PointTag {
            x,
            y,
            label: "OK".into(),
            screen,
        }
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
