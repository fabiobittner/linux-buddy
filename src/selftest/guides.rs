//! The parts of the test in which Linux Buddy waits for what the user does. Most of them use
//! something to practice on in the test window.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

use image::{Rgb, RgbImage};
use tokio::{sync::oneshot, time::Instant};

use super::{Bench, Part, Practice, Script, Update, line, outcome};
use crate::{
    desktop::{Desktop, Phase},
    screen::Screen,
    session::Event,
};

/// Until the window shows what the next picture needs.
const DRAW_TIME: Duration = Duration::from_millis(600);
/// Scrolling, moving the window and then clicking takes longer than a single thing.
const LONG_PATIENCE: Duration = Duration::from_secs(120);
/// The app looks again after ten seconds in any case.
const NOTICE_TIME: Duration = Duration::from_secs(7);
/// How long the made-up page needs to load.
const LOAD_TIME: Duration = Duration::from_secs(2);
/// The title of the test window.
pub const TITLE: &str = "Test every feature";
/// Stands at the end of the list, far below what the window shows.
pub const LAST_LINE: &str = "This is the end of the list.";
/// The two colors of each spot in the list, from left to right. At the end, they are swapped.
pub const SPOT_COLORS: [&str; 2] = ["#ff00ff", "#00ff00"];
/// Runs nowhere. The window only pretends to be a terminal.
const COMMAND: &str = "update --all --pretend";
const RUNNING: &str = "I wait until the command has finished.";
const MIN_SPOT_ROWS: usize = 4;
/// Pixels of one color in a row.
const MIN_RUN: u32 = 4;
/// The compression of the picture blurs the edge between two colors.
const MAX_BLUR: u32 = 12;

impl Bench {
    /// Shows something to practice on. What to do has to be there already, because its text moves
    /// everything below it.
    async fn practice(&self, practice: Practice) {
        self.update(Update::Practice(practice)).await;
        tokio::time::sleep(DRAW_TIME).await;
    }

    pub(super) async fn test_steps(&mut self, script: &Script, report: &mut String) {
        script.set(|number, screens| match number {
            0 => format!(
                "[LANG:en][POINT:{},14:Clock:screen1][NEXT]Click on the clock at the top of the \
                 screen, right now, while I am still talking. I will simply go on talking until \
                 you have clicked, because this is the part that did not work before. You do not \
                 have to wait until I am done, so please do not be polite.",
                screens.first().map_or(0, |screen| screen.width / 2)
            ),
            _ => "[LANG:en]Well done, that click counted.".to_owned(),
        });
        self.say("Click where the arrow points, while Linux Buddy is still talking.")
            .await;
        self.start("Test the steps").await;
        let name = Part::Steps.title();
        let Some(has_waited) = self.wait_for_step(LONG_PATIENCE).await else {
            line(report, name, "no click arrived");
            return;
        };
        let when = if has_waited {
            "only after the voice"
        } else {
            "during the voice"
        };
        // The first answer has its times, too.
        self.wait(|event| (*event == Event::Phase(Phase::Speaking)).then_some(()))
            .await;
        let times = self.wait_for_times().await;
        line(report, name, &format!("click counted {when}, then {times}"));
    }

    /// Waits until the user has done what the answer asks for. Returns whether Linux Buddy was done
    /// speaking by then, or `None` if nothing happened.
    async fn wait_for_step(&mut self, patience: Duration) -> Option<bool> {
        let (mut has_spoken, mut has_waited) = (false, false);
        let done = self.wait_for(patience, |event| match event {
            Event::Phase(Phase::Speaking) => {
                has_spoken = true;
                None
            }
            Event::Phase(Phase::Waiting | Phase::WaitingForScroll | Phase::WaitingForKeys) => {
                has_waited = true;
                None
            }
            Event::Phase(Phase::Thinking) if has_spoken => Some(true),
            // The answer was the last one.
            Event::Phase(Phase::Idle) if has_spoken => Some(false),
            _ => None,
        });
        done.await.filter(|is_done| *is_done).map(|_| has_waited)
    }

    /// The click at the end only counts if the app still knows where its target is.
    pub(super) async fn test_follow(&mut self, script: &Script, report: &mut String) {
        let has_spot = Arc::new(AtomicBool::new(false));
        let found = Arc::clone(&has_spot);
        script.set(move |number, screens| {
            if number > 0 {
                return "[LANG:en]That click was in the right place.".to_owned();
            }
            let Some(Spot { screen, x, y, size }) = find_spot(screens, Place::Start) else {
                return "[LANG:en]I can't find the colored spot.".to_owned();
            };
            found.store(true, Ordering::Relaxed);
            format!(
                "[LANG:en][POINT:{x},{y}:Here:screen{screen}]\
                 [DRAW:box|{left},{top},{width},{height}|blue||screen{screen}][NEXT]\
                 Scroll a little, and move the window. Then click on the spot.",
                left = x.saturating_sub(4 * size),
                top = y.saturating_sub(size / 2),
                width = 8 * size,
                height = size,
            )
        });
        self.say(
            "Scroll the list a little, so that you still see the colored spot. Move this window \
             by its title bar. Then click on the spot.",
        )
        .await;
        self.practice(Practice::List).await;
        self.start("Test the marks").await;
        let name = Part::Follow.title();
        let has_clicked = self.wait_for_step(LONG_PATIENCE).await.is_some();
        if !has_spot.load(Ordering::Relaxed) {
            line(report, name, "did NOT find the spot in the picture");
            return;
        }
        let state = if has_clicked {
            "click counted"
        } else {
            "no click arrived"
        };
        line(report, name, state);
        let seen = self
            .ask(
                "Did the arrow and the blue box stay on the colored spot while you scrolled and \
                 moved the window?",
            )
            .await;
        line(report, "Arrow and box stayed on the spot", seen);
    }

    pub(super) async fn test_scroll(&mut self, script: &Script, report: &mut String) {
        script.set(|number, screens| match find_spot(screens, Place::End) {
            Some(Spot { screen, x, y, .. }) => format!(
                "[LANG:en][POINT:{x},{y}:The end:screen{screen}]There it is, the end of the list."
            ),
            None if number == 0 => "[LANG:en]The end of the list is further down. Please scroll \
                                    down until you see it. [SCROLL]"
                .to_owned(),
            None => "[LANG:en]I can't see the end yet. Please scroll on. [SCROLL]".to_owned(),
        });
        self.say("Do what Linux Buddy asks for. It should go on by itself.")
            .await;
        self.practice(Practice::List).await;
        self.start("Show me the end of the list").await;
        let mut looks = 0;
        let ended = self.wait_for(LONG_PATIENCE, |event| match event {
            Event::Said(text) if text.starts_with("There it is") => Some(()),
            Event::Said(_) => {
                looks += 1;
                None
            }
            _ => None,
        });
        let state = match ended.await {
            Some(()) => format!("noticed, and found the end after {looks} requests"),
            None if looks > 1 => "noticed, but the end was not reached".to_owned(),
            None => "no scrolling was noticed".to_owned(),
        };
        line(report, Part::Scroll.title(), &state);
        self.wait(super::is_idle).await;
    }

    /// Nothing to do for the user.
    pub(super) async fn test_loading(&mut self, script: &Script, report: &mut String) {
        script.set(|number, _| match number {
            0 => "[LANG:en]The page is still loading. [WAIT]".to_owned(),
            _ => "[LANG:en]Now the page is there.".to_owned(),
        });
        self.say(
            "This part runs by itself. Linux Buddy waits until the page below has loaded. Please \
             stay in this window.",
        )
        .await;
        self.practice(Practice::Loading).await;
        self.start("Test a page that loads").await;
        self.wait_for_times().await;
        let name = Part::Loading.title();
        let early = self.wait_for(LOAD_TIME, |event| {
            (*event == Event::Phase(Phase::Speaking)).then_some(())
        });
        if early.await.is_some() {
            line(report, name, "went on TOO EARLY");
            return;
        }
        let start = Instant::now();
        self.update(Update::Practice(Practice::List)).await;
        let noticed = self.wait_for(NOTICE_TIME, |event| {
            (*event == Event::Phase(Phase::Speaking)).then_some(())
        });
        let state = match noticed.await {
            Some(()) => format!("went on after {:.1} s", start.elapsed().as_secs_f64()),
            None => "did NOT notice the page".to_owned(),
        };
        line(report, name, &state);
        self.wait(super::is_idle).await;
    }

    /// A guide as in a terminal: a command on a card, its output, and then a single key.
    pub(super) async fn test_command(&mut self, script: &Script, report: &mut String) {
        let has_started = Arc::new(AtomicBool::new(false));
        let is_running = Arc::clone(&has_started);
        let later = AtomicUsize::new(0);
        script.set(move |number, _| {
            if !is_running.load(Ordering::Relaxed) {
                let request = if number == 0 {
                    "Type the command that you see on the card, and press Enter."
                } else {
                    "Please type the whole command, and then press Enter."
                };
                return format!("[LANG:en][COMMAND]{COMMAND}[/COMMAND]{request} [TYPE]");
            }
            match later.fetch_add(1, Ordering::Relaxed) {
                0 => format!("[LANG:en]{RUNNING} [RUNNING]"),
                1 => "[LANG:en]The command has finished. Now press the letter A. [PRESS]".into(),
                _ => "[LANG:en]That key counted, too.".into(),
            }
        });
        let (started, has_typed) = oneshot::channel();
        let (finished, mut has_finished) = oneshot::channel();
        self.say(
            "Type the command from the card into the field below, and press Enter. Nothing is run, \
             this window only pretends to be a terminal.",
        )
        .await;
        self.practice(Practice::Terminal {
            command: COMMAND,
            started,
            finished,
        })
        .await;
        self.start("Test a command").await;
        let name = Part::Command.title();
        if !matches!(
            tokio::time::timeout(LONG_PATIENCE, has_typed).await,
            Ok(Ok(()))
        ) {
            line(report, name, "the command was not typed");
            return;
        }
        has_started.store(true, Ordering::Relaxed);
        self.say("Wait until the command has finished. Linux Buddy should notice it.")
            .await;
        let noticed =
            self.wait(|event| matches!(event, Event::Said(text) if text == RUNNING).then_some(()));
        if noticed.await.is_none() {
            line(report, name, "did NOT notice the typing");
            return;
        }
        let is_early = tokio::select! {
            biased;
            _ = &mut has_finished => false,
            early = self.wait(is_thinking) => early.is_some(),
        };
        if is_early {
            line(
                report,
                name,
                "went on TOO EARLY, while the command was running",
            );
        } else {
            let end = Instant::now();
            let state = match self.wait(is_thinking).await {
                Some(()) => format!(
                    "noticed the typing, and the end of the command after {:.1} s",
                    end.elapsed().as_secs_f64()
                ),
                None => "did NOT notice the end of the command".to_owned(),
            };
            line(report, name, &state);
        }
        self.say("Now press the letter A, once.").await;
        let state = match self.wait_for_step(super::PATIENCE).await {
            Some(_) => "noticed",
            None => "no key was noticed",
        };
        line(report, "Pressing a key", state);
        let seen = self
            .ask(
                "Was the command on a card close to the field, and did the card go away after you \
                 had typed it?",
            )
            .await;
        line(report, "Card with the command", seen);
    }

    /// Reads the list in the test window, which nobody has to scroll for that.
    pub(super) async fn test_whole_page(&mut self, report: &mut String) {
        self.say("This part runs by itself. Please stay in this window.")
            .await;
        self.practice(Practice::List).await;
        let result = async {
            let window = self.gnome.window().await?;
            anyhow::ensure!(
                window.as_deref() == Some(TITLE),
                "another window was in front"
            );
            let start = Instant::now();
            let page = self.gnome.read_page(TITLE).await?;
            anyhow::ensure!(
                page.text.contains(LAST_LINE),
                "the end of the list is missing"
            );
            Ok(format!(
                "read the list to its end in {:.2} s",
                start.elapsed().as_secs_f64()
            ))
        };
        let result = result.await;
        line(report, Part::WholePage.title(), &outcome(result));
    }
}

fn is_thinking(event: &Event) -> Option<()> {
    (*event == Event::Phase(Phase::Thinking)).then_some(())
}

/// Which of the two spots in the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Start,
    End,
}

/// Where the colored spot is on the screens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Spot {
    /// Counted from 1, as in the tags.
    screen: usize,
    x: u32,
    y: u32,
    /// Its height.
    size: u32,
}

/// Wayland tells no app where its own window is, so this looks for the spot in the picture.
fn find_spot(screens: &[Screen], place: Place) -> Option<Spot> {
    let colors: [fn(&Rgb<u8>) -> bool; 2] = match place {
        Place::Start => [is_pink, is_green],
        Place::End => [is_green, is_pink],
    };
    screens.iter().enumerate().find_map(|(index, screen)| {
        let picture = image::load_from_memory(&screen.jpeg).ok()?.into_rgb8();
        let rows: Vec<_> = (0..picture.height())
            .filter_map(|y| border(&picture, y, colors).map(|x| (x, y)))
            .collect();
        let (x, y) = *rows.get(rows.len() / 2)?;
        (rows.len() >= MIN_SPOT_ROWS).then(|| Spot {
            screen: index + 1,
            x,
            y,
            size: u32::try_from(rows.len()).unwrap_or(u32::MAX).min(100),
        })
    })
}

fn is_pink(Rgb([red, green, blue]): &Rgb<u8>) -> bool {
    *red > 180 && *blue > 180 && *green < 90
}

fn is_green(Rgb([red, green, blue]): &Rgb<u8>) -> bool {
    *green > 180 && *red < 90 && *blue < 90
}

/// Where the second color follows the first one in this row.
fn border(picture: &RgbImage, y: u32, [first, second]: [fn(&Rgb<u8>) -> bool; 2]) -> Option<u32> {
    let (mut first_run, mut second_run) = (0, 0);
    let mut first_end = None;
    for x in 0..picture.width() {
        let pixel = picture.get_pixel(x, y);
        first_run = if first(pixel) { first_run + 1 } else { 0 };
        second_run = if second(pixel) { second_run + 1 } else { 0 };
        if first_run >= MIN_RUN {
            first_end = Some(x);
        }
        if second_run >= MIN_RUN {
            let start = x + 1 - second_run;
            if first_end.is_some_and(|end| start - end.min(start) <= MAX_BLUR) {
                return Some(start);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    const PINK: Rgb<u8> = Rgb([255, 0, 255]);
    const GREEN: Rgb<u8> = Rgb([0, 255, 0]);

    /// A gray screen with two fields of color next to each other.
    fn screen(left: Rgb<u8>, right: Rgb<u8>) -> Screen {
        let picture = RgbImage::from_fn(800, 500, |x, y| match (x, y) {
            (300..340, 200..220) => left,
            (340..380, 200..220) => right,
            _ => Rgb([240, 240, 240]),
        });
        crate::screen::whole_picture(&picture.into()).unwrap()
    }

    #[rstest]
    #[case(Place::Start, PINK, GREEN)]
    #[case(Place::End, GREEN, PINK)]
    fn finds_the_right_spot(#[case] place: Place, #[case] left: Rgb<u8>, #[case] right: Rgb<u8>) {
        let other = screen(right, left);
        assert_eq!(find_spot(std::slice::from_ref(&other), place), None);
        let spot = find_spot(&[other, screen(left, right)], place).unwrap();
        assert_eq!(spot.screen, 2);
        assert!(spot.x.abs_diff(340) <= 4 && spot.y.abs_diff(210) <= 2);
        assert!(spot.size.abs_diff(20) <= 4);
    }

    #[test]
    fn a_single_color_is_no_spot() {
        assert_eq!(find_spot(&[screen(PINK, PINK)], Place::Start), None);
    }
}
