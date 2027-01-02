//! Reads the whole text of a window through the interface for screen readers, without scrolling.

use std::{
    collections::HashMap,
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};

use anyhow::{Context, Result};
use futures_util::{
    FutureExt,
    future::{BoxFuture, join_all},
};
use serde::{Deserialize, de::DeserializeOwned};
use tokio::{sync::Semaphore, time::Instant};
use zbus::{Connection, OwnedObjectPath, OwnedVariant, connection, proxy, wire};

/// Letters in each part of a long page, about 8000 tokens.
const PART_CHARS: usize = 30_000;
const MAX_PARTS: usize = 10;
/// A page that takes longer to read than this is cut off.
const MAX_TIME: Duration = Duration::from_secs(8);
const MAX_ROUNDS: usize = 4;
const ROUND_PAUSE: Duration = Duration::from_millis(150);
/// An app that hangs must not hold up the search for the right window.
const MAX_SEARCH_TIME: Duration = Duration::from_secs(1);
/// Chromium and its relatives build the text of a page only after an app has asked for it.
const MAX_WAKE_TIME: Duration = Duration::from_secs(4);
const WAKE_PAUSE: Duration = Duration::from_millis(50);
const CHROMIUM: &str = "Chromium";
const MAX_ELEMENTS: usize = 30_000;
/// Questions to the app that are on their way at the same time.
const MAX_CALLS: usize = 64;
const HEADING: &str = "# ";
const MAX_HEADINGS: usize = 200;
/// Stands in a text for something inside it, such as a link.
const EMBEDDED: char = '\u{fffc}';
pub const SHOWN_FROM_HERE: &str = "[visible on the screen from here]";
pub const SHOWN_TO_HERE: &str = "[visible on the screen up to here]";

/// Reads the page once it is needed, and not before.
pub type Unread<'a> = BoxFuture<'a, Result<Page>>;

/// The text of a window.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Page {
    pub title: String,
    pub text: String,
    /// Some of the text is missing, because the page is too long.
    pub is_cut: bool,
}

impl Page {
    /// What Claude gets to read. The first part has the number 1.
    pub fn part(&self, number: usize) -> String {
        let parts = split(&self.text);
        let Some(text) = parts.get(number.saturating_sub(1)) else {
            return format!(
                "There is no part {number}. The last one is {}.",
                parts.len()
            );
        };
        let cut = if self.is_cut {
            " The page is too long to read all of it."
        } else {
            ""
        };
        format!(
            "Text of the window “{}”, part {} of {}.{cut}{}\n\n{text}",
            self.title,
            number.max(1),
            parts.len(),
            if number <= 1 {
                headings(&parts)
            } else {
                String::new()
            }
        )
    }
}

/// Tells which part to read next.
fn headings(parts: &[&str]) -> String {
    let headings: String = parts
        .iter()
        .enumerate()
        .skip(1)
        .flat_map(|(index, part)| {
            let headings = part.lines().filter_map(|line| line.strip_prefix(HEADING));
            headings.map(move |heading| format!("\nPart {}: {heading}", index + 1))
        })
        .take(MAX_HEADINGS)
        .collect();
    if headings.is_empty() {
        headings
    } else {
        format!("\n\nHeadings in the other parts:{headings}")
    }
}

/// Cuts a text at the ends of lines. A line that is longer than a part is cut anywhere.
fn split(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut rest = text;
    while let Some((end, _)) = rest.char_indices().nth(PART_CHARS) {
        let end = rest[..end].rfind('\n').map_or(end, |line| line + 1);
        let (part, others) = rest.split_at(end);
        parts.push(part);
        rest = others;
    }
    if !rest.is_empty() || parts.is_empty() {
        parts.push(rest);
    }
    parts
}

#[proxy(
    interface = "org.a11y.Bus",
    default_service = "org.a11y.Bus",
    default_path = "/org/a11y/bus"
)]
trait Bus {
    fn get_address(&self) -> zbus::Result<String>;
}

#[proxy(
    interface = "org.a11y.Status",
    default_service = "org.a11y.Bus",
    default_path = "/org/a11y/bus"
)]
trait Status {
    #[zbus(property)]
    fn is_enabled(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn set_is_enabled(&self, is_enabled: bool) -> zbus::Result<()>;
}

/// Asks all apps to offer their text. Some browsers only look when they start.
pub async fn ask_apps_to_share(desktop: &Connection) -> Result<()> {
    let status = StatusProxy::new(desktop).await?;
    if !status.is_enabled().await? {
        status.set_is_enabled(true).await?;
    }
    Ok(())
}

/// Reads the window with this title. If it holds a document, such as a web page, reads only that.
pub async fn read(desktop: &Connection, title: &str) -> Result<Page> {
    let address = BusProxy::new(desktop).await?.get_address().await?;
    let connection = connection::Builder::address(address.as_str())
        .build()
        .await?;
    let start = Instant::now();
    let reader = Reader {
        connection,
        calls: Semaphore::new(MAX_CALLS),
        ends: start + MAX_TIME,
        elements: AtomicUsize::new(0),
    };
    let window = reader
        .find_window(title)
        .await
        .context("this app does not share its text")?;
    let document = if reader.is_chromium(&window).await {
        reader
            .wake_document(&window)
            .await
            .context("the browser does not share its page")?
    } else {
        reader.find_document(&window).await.unwrap_or(window)
    };
    let lines = reader.read_all(document).await;
    let elements = reader.elements.load(Ordering::Relaxed);
    let seconds = start.elapsed().as_secs_f64();
    tracing::debug!("read {elements} elements of the page in {seconds:.2} s");
    // Some apps name their window, but keep quiet about what is in it.
    let has_text = lines.iter().any(|line| line.text != title);
    anyhow::ensure!(has_text, "this app does not share its text");
    let mut text = write(&lines);
    let end = split(&text)
        .iter()
        .take(MAX_PARTS)
        .map(|part| part.len())
        .sum();
    let is_cut = reader.is_over() || end < text.len();
    text.truncate(end);
    Ok(Page {
        title: title.to_owned(),
        text,
        is_cut,
    })
}

/// An element of a window: the app on the accessibility bus, and the element's path there.
#[derive(Debug, Clone, Deserialize, wire::Type)]
struct Element(String, OwnedObjectPath);

/// Numbers from `AtspiRole`.
mod role {
    pub const PICTURES: [u32; 2] = [26, 27];
    pub const PASSWORD: u32 = 40;
    pub const ENTRY: u32 = 79;
    pub const HEADING: u32 = 83;
    pub const TABLE_ROW: u32 = 90;
    /// Documents of any kind, such as web pages, texts and emails.
    pub const DOCUMENTS: [u32; 6] = [82, 92, 93, 94, 95, 96];
    /// Labels, buttons, links and pieces of text, which can stand in the middle of a sentence.
    pub const INLINE: [u32; 6] = [26, 27, 29, 43, 88, 116];
    /// A piece of plain text.
    pub const STATIC: u32 = 116;
}

/// Bits from `AtspiStateType`.
mod state {
    pub const ACTIVE: u64 = 1 << 1;
    /// Inside the part of the window that can be seen now.
    pub const SHOWING: u64 = 1 << 25;
    /// Not hidden, but maybe only visible after scrolling.
    pub const VISIBLE: u64 = 1 << 30;
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Line {
    text: String,
    is_showing: bool,
}

#[derive(Debug, Default)]
struct Content {
    is_inline: bool,
    is_plain: bool,
    lines: Vec<Line>,
}

struct Reader {
    connection: Connection,
    calls: Semaphore,
    ends: Instant,
    elements: AtomicUsize,
}

impl Reader {
    fn is_over(&self) -> bool {
        Instant::now() >= self.ends || self.elements.load(Ordering::Relaxed) >= MAX_ELEMENTS
    }

    /// `None` if the app does not offer this, or does not answer in time.
    async fn call<T>(
        &self,
        element: &Element,
        interface: &str,
        method: &str,
        arguments: &(impl serde::Serialize + wire::DynamicType + Sync),
    ) -> Option<T>
    where
        T: DeserializeOwned + wire::Type,
    {
        let _turn = self.calls.acquire().await.ok()?;
        let Element(app, path) = element;
        let answer = self.connection.call_method(
            Some(app.as_str()),
            path,
            Some(interface),
            method,
            arguments,
        );
        let answer = tokio::time::timeout_at(self.ends, answer)
            .await
            .ok()?
            .ok()?;
        answer.body().deserialize().ok()
    }

    async fn children(&self, element: &Element) -> Vec<Element> {
        let children = self
            .call(element, "org.a11y.atspi.Accessible", "GetChildren", &())
            .await;
        children.unwrap_or_default()
    }

    async fn role(&self, element: &Element) -> Option<u32> {
        self.call(element, "org.a11y.atspi.Accessible", "GetRole", &())
            .await
    }

    async fn state(&self, element: &Element) -> Option<u64> {
        let words: Vec<u32> = self
            .call(element, "org.a11y.atspi.Accessible", "GetState", &())
            .await?;
        Some(
            words
                .iter()
                .rev()
                .fold(0, |state, word| state << 32 | u64::from(*word)),
        )
    }

    async fn property(&self, element: &Element, interface: &str, name: &str) -> String {
        let value: Option<OwnedVariant> = self
            .call(
                element,
                "org.freedesktop.DBus.Properties",
                "Get",
                &(interface, name),
            )
            .await;
        value
            .and_then(|value| String::try_from(value).ok())
            .unwrap_or_default()
    }

    async fn name(&self, element: &Element) -> String {
        self.property(element, "org.a11y.atspi.Accessible", "Name")
            .await
    }

    async fn text(&self, element: &Element) -> String {
        let text: Option<String> = self
            .call(element, "org.a11y.atspi.Text", "GetText", &(0_i32, -1_i32))
            .await;
        text.unwrap_or_default()
    }

    async fn find_window(&self, title: &str) -> Option<Element> {
        let path = OwnedObjectPath::try_from("/org/a11y/atspi/accessible/root").ok()?;
        let apps = self
            .children(&Element("org.a11y.atspi.Registry".into(), path))
            .await;
        let search = |app: Element| async move {
            let windows = self.children(&app).await;
            join_all(windows.into_iter().map(|window| async move {
                let (name, state) = tokio::join!(self.name(&window), self.state(&window));
                let is_active = state.unwrap_or(0) & state::ACTIVE != 0;
                (name == title).then_some((is_active, window))
            }))
            .await
        };
        let searches = apps
            .into_iter()
            .map(|app| tokio::time::timeout(MAX_SEARCH_TIME, search(app)));
        let found = join_all(searches)
            .await
            .into_iter()
            .filter_map(Result::ok)
            .flatten()
            .flatten();
        // Two windows can have the same title. Not every app says which of them is active.
        found
            .max_by_key(|(is_active, _)| *is_active)
            .map(|(_, window)| window)
    }

    /// True for Chromium and what is built on it, such as Brave and Chrome.
    async fn is_chromium(&self, window: &Element) -> bool {
        let Ok(path) = OwnedObjectPath::try_from("/org/a11y/atspi/accessible/root") else {
            return false;
        };
        let app = Element(window.0.clone(), path);
        self.property(&app, "org.a11y.atspi.Application", "ToolkitName")
            .await
            == CHROMIUM
    }

    /// Finds the page in a window of Chromium, which starts to share its pages when an app asks for
    /// the attributes of a window. No other question does that.
    async fn wake_document(&self, window: &Element) -> Option<Element> {
        let _: Option<HashMap<String, String>> = self
            .call(window, "org.a11y.atspi.Accessible", "GetAttributes", &())
            .await;
        let ends = Instant::now() + MAX_WAKE_TIME;
        loop {
            // A page that is still being prepared is empty at first.
            let document = self.find_document(window).await;
            let is_ready = match &document {
                Some(document) => !self.children(document).await.is_empty(),
                None => false,
            };
            if is_ready || Instant::now() >= ends {
                return document;
            }
            tokio::time::sleep(WAKE_PAUSE).await;
        }
    }

    /// The document that can be seen now. Those in other tabs can't.
    async fn find_document(&self, window: &Element) -> Option<Element> {
        let mut level = vec![window.clone()];
        while !level.is_empty() && !self.is_over() {
            let looks = level.into_iter().map(|element| async move {
                let (role, state) = tokio::join!(self.role(&element), self.state(&element));
                if state? & state::SHOWING == 0 {
                    return None;
                }
                let is_document = role::DOCUMENTS.contains(&role?);
                let children = if is_document {
                    Vec::new()
                } else {
                    self.children(&element).await
                };
                Some((is_document, element, children))
            });
            let mut next = Vec::new();
            for (is_document, element, children) in join_all(looks).await.into_iter().flatten() {
                if is_document {
                    return Some(element);
                }
                next.extend(children);
            }
            level = next;
        }
        None
    }

    /// Reads until nothing new comes, because Firefox prepares its text only when asked.
    async fn read_all(&self, document: Element) -> Vec<Line> {
        let mut lines = Vec::new();
        for _ in 0..MAX_ROUNDS {
            let start = Instant::now();
            self.elements.store(0, Ordering::Relaxed);
            let Content { lines: new, .. } = self.read(document.clone()).await;
            // Better the round before than one that was cut off.
            if self.is_over() && !lines.is_empty() {
                break;
            }
            let has_changed = new != lines;
            lines = new;
            let has_time = Instant::now() + start.elapsed() < self.ends;
            if !has_changed || !has_time {
                break;
            }
            tokio::time::sleep(ROUND_PAUSE).await;
        }
        lines
    }

    /// Reads an element with everything inside it.
    fn read(&self, element: Element) -> BoxFuture<'_, Content> {
        async move {
            if self.is_over() {
                return Content::default();
            }
            self.elements.fetch_add(1, Ordering::Relaxed);
            let (role, state) = tokio::join!(self.role(&element), self.state(&element));
            let (Some(role), Some(state)) = (role, state) else {
                return Content::default();
            };
            if state & (state::VISIBLE | state::SHOWING) == 0 || role == role::PASSWORD {
                return Content::default();
            }
            let text = self.text(&element).await;
            let children = if text.trim().is_empty() || text.contains(EMBEDDED) {
                let children = self.children(&element).await;
                join_all(children.into_iter().map(|child| self.read(child))).await
            } else {
                Vec::new()
            };
            let is_showing = state & state::SHOWING != 0;
            let mut lines = assemble(role, &text, is_showing, children);
            if lines.is_empty() || role == role::ENTRY {
                let name = self.name(&element).await;
                name_lines(role, name.trim(), is_showing, &mut lines);
            }
            Content {
                is_inline: role::INLINE.contains(&role),
                is_plain: role == role::STATIC,
                lines,
            }
        }
        .boxed()
    }
}

fn join(lines: Vec<Line>) -> String {
    lines
        .into_iter()
        .map(|line| line.text)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Puts the text of an element together with what is embedded in it.
fn assemble(role: u32, text: &str, is_showing: bool, children: Vec<Content>) -> Vec<Line> {
    let has_own_text = text
        .chars()
        .any(|letter| letter != EMBEDDED && !letter.is_whitespace());
    let mut lines = Vec::new();
    let mut current = String::new();
    let finish = |current: &mut String, lines: &mut Vec<Line>| {
        let text = std::mem::take(current);
        lines.extend(
            text.lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(|line| Line {
                    text: line.to_owned(),
                    is_showing,
                }),
        );
    };
    if has_own_text {
        // Chromium lists the plain pieces of the text once more, without a place for them.
        let has_place = text.matches(EMBEDDED).count() >= children.len();
        let mut children = children
            .into_iter()
            .filter(|child| has_place || !child.is_plain);
        for (index, piece) in text.split(EMBEDDED).enumerate() {
            if index > 0 {
                match children.next() {
                    Some(Content {
                        is_inline: true,
                        lines,
                        ..
                    }) => current.push_str(&join(lines)),
                    Some(Content { lines: block, .. }) => {
                        finish(&mut current, &mut lines);
                        lines.extend(block);
                    }
                    None => (),
                }
            }
            current.push_str(piece);
        }
        finish(&mut current, &mut lines);
    } else if role == role::TABLE_ROW {
        let cells: Vec<_> = children.into_iter().map(|cell| join(cell.lines)).collect();
        current = cells.join(" | ");
        finish(&mut current, &mut lines);
    } else {
        lines = children.into_iter().flat_map(|child| child.lines).collect();
    }
    if role == role::HEADING
        && let Some(first) = lines.first_mut()
    {
        first.text.insert_str(0, HEADING);
    }
    lines
}

/// Uses the name of an element that has no text of its own, or of a field that says what to enter.
fn name_lines(role: u32, name: &str, is_showing: bool, lines: &mut Vec<Line>) {
    if name.is_empty() {
        return;
    }
    if role == role::ENTRY {
        let value = join(std::mem::take(lines));
        lines.push(Line {
            text: format!("{name}: {value}").trim_end().to_owned(),
            is_showing,
        });
    } else if role::PICTURES.contains(&role) {
        lines.push(Line {
            text: format!("[picture: {name}]"),
            is_showing,
        });
    } else {
        lines.push(Line {
            text: name.to_owned(),
            is_showing,
        });
    }
}

/// Writes the lines down and marks what can be seen now.
fn write(lines: &[Line]) -> String {
    let mut text = String::new();
    let mut add = |line: &str| {
        text.push_str(line);
        text.push('\n');
    };
    let mut was_showing = false;
    for line in lines {
        if line.is_showing != was_showing {
            add(if line.is_showing {
                SHOWN_FROM_HERE
            } else {
                SHOWN_TO_HERE
            });
            was_showing = line.is_showing;
        }
        add(&line.text);
    }
    if was_showing {
        add(SHOWN_TO_HERE);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINK: u32 = 88;
    const LIST: u32 = 31;
    const PARAGRAPH: u32 = 73;

    fn line(text: &str, is_showing: bool) -> Line {
        Line {
            text: text.into(),
            is_showing,
        }
    }

    fn content(is_inline: bool, texts: &[&str]) -> Content {
        let lines = texts.iter().map(|text| line(text, true)).collect();
        Content {
            is_inline,
            is_plain: false,
            lines,
        }
    }

    fn texts(lines: Vec<Line>) -> Vec<String> {
        lines.into_iter().map(|line| line.text).collect()
    }

    #[test]
    fn keeps_links_inside_their_sentence_and_lists_outside() {
        let children = vec![
            content(true, &["the form"]),
            content(false, &["One", "Two"]),
        ];
        let lines = assemble(
            PARAGRAPH,
            "Use \u{fffc} for returns. \u{fffc}Then wait.",
            true,
            children,
        );
        assert_eq!(
            texts(lines),
            ["Use the form for returns.", "One", "Two", "Then wait."]
        );
    }

    #[test]
    fn leaves_out_plain_pieces_that_the_text_already_has() {
        let plain = |text| Content {
            is_plain: true,
            ..content(true, &[text])
        };
        let children = vec![
            plain("See "),
            content(true, &["the form"]),
            plain(" first."),
        ];
        assert_eq!(
            texts(assemble(PARAGRAPH, "See \u{fffc} first.", true, children)),
            ["See the form first."]
        );
        let lines = assemble(PARAGRAPH, "See \u{fffc} first.", true, vec![plain("this")]);
        assert_eq!(texts(lines), ["See this first."]);
    }

    #[test]
    fn separates_elements_without_a_sentence_around_them() {
        let children = || vec![content(true, &["Home"]), content(true, &["Shop"])];
        assert_eq!(
            texts(assemble(LIST, "\u{fffc} \u{fffc}", true, children())),
            ["Home", "Shop"]
        );
        assert_eq!(
            texts(assemble(role::TABLE_ROW, "", true, children())),
            ["Home | Shop"]
        );
        assert_eq!(
            texts(assemble(role::HEADING, "Refunds", true, vec![])),
            ["# Refunds"]
        );
        assert!(assemble(LINK, "", true, vec![]).is_empty());
    }

    #[test]
    fn names_pictures_and_fields() {
        let mut lines = vec![line("Ann", true)];
        name_lines(role::ENTRY, "Name", true, &mut lines);
        name_lines(role::PICTURES[1], "A red bicycle", true, &mut lines);
        name_lines(LINK, "", true, &mut lines);
        assert_eq!(texts(lines), ["Name: Ann", "[picture: A red bicycle]"]);
    }

    #[test]
    fn marks_what_can_be_seen_now() {
        let lines = [
            line("a", false),
            line("b", true),
            line("c", true),
            line("d", false),
        ];
        let expected = format!("a\n{SHOWN_FROM_HERE}\nb\nc\n{SHOWN_TO_HERE}\nd\n");
        assert_eq!(write(&lines), expected);
    }

    #[test]
    fn hands_out_long_pages_in_parts() {
        let page = Page {
            title: "Rules".into(),
            text: "ä123456789\n".repeat(6000),
            is_cut: true,
        };
        let parts = split(&page.text);
        assert_eq!(parts.concat(), page.text);
        assert_eq!(parts.len(), 3);
        assert!(
            parts
                .iter()
                .all(|part| part.ends_with('\n') && part.chars().count() <= PART_CHARS)
        );
        let first = page.part(1);
        let start = "Text of the window “Rules”, part 1 of 3. The page is too long";
        assert!(first.starts_with(start));
        assert_eq!(page.part(4), "There is no part 4. The last one is 3.");
        let text = format!("{}# Refunds\nNone\n", page.text);
        assert!(
            Page { text, ..page }
                .part(1)
                .contains("other parts:\nPart 3: Refunds\n\nä1")
        );
        assert_eq!(split(&"x".repeat(PART_CHARS + 1)).len(), 2);
        assert!(Page::default().part(1).contains("part 1 of 1"));
    }
}
