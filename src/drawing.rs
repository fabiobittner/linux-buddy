//! Drawings that explain an answer: marks on the screen, and diagrams on the picture board.
//!
//! Like the rest of the answer, a drawing is untrusted text. It is turned into a few known shapes
//! with checked numbers, and can never be anything else.

use crate::{
    content,
    gesture::Area,
    reply::clean_label,
    screen::{Screen, Target},
};

/// Size of the picture board in its own units. The prompt names the same numbers.
const BOARD_SIZE: (f64, f64) = (1000.0, 700.0);
const MAX_POINTS: usize = 40;

/// Something that happens on the screen while a sentence is read out.
#[derive(Debug, Clone, PartialEq)]
pub enum Cue {
    Point(Target),
    /// Opens an empty picture board with this title.
    Board(String),
    Draw(Drawing),
    /// Shows a command until the user has typed it.
    Command(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Circle,
    Box,
    Arrow,
    Line,
    Curve,
    /// A closed outline.
    Area,
    /// A line with dashes that keep moving, for anything that flows.
    Flow,
    Text,
}

impl Shape {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "circle" => Self::Circle,
            "box" => Self::Box,
            "arrow" => Self::Arrow,
            "line" => Self::Line,
            "curve" => Self::Curve,
            "area" => Self::Area,
            "flow" => Self::Flow,
            "text" => Self::Text,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Circle => "circle",
            Self::Box => "box",
            Self::Arrow => "arrow",
            Self::Line => "line",
            Self::Curve => "curve",
            Self::Area => "area",
            Self::Flow => "flow",
            Self::Text => "text",
        }
    }

    fn min_points(self) -> usize {
        match self {
            Self::Text => 1,
            Self::Circle | Self::Box | Self::Arrow | Self::Line | Self::Curve | Self::Flow => 2,
            Self::Area => 3,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Color {
    Black,
    Gray,
    Red,
    Orange,
    Green,
    Blue,
    Purple,
}

impl Color {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "black" => Self::Black,
            "gray" | "grey" => Self::Gray,
            "red" => Self::Red,
            "orange" => Self::Orange,
            "green" => Self::Green,
            "blue" => Self::Blue,
            "purple" => Self::Purple,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Black => "black",
            Self::Gray => "gray",
            Self::Red => "red",
            Self::Orange => "orange",
            Self::Green => "green",
            Self::Blue => "blue",
            Self::Purple => "purple",
        }
    }
}

/// Where a drawing goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    Monitor(u32),
    Board,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Drawing {
    pub surface: Surface,
    pub shape: Shape,
    pub color: Color,
    pub is_filled: bool,
    /// From 0 to 1 across the surface. Circles and boxes have two opposite corners.
    pub points: Vec<(f64, f64)>,
    pub label: String,
    /// The words around a mark on the screen, which its label should not cover. Left, top, right
    /// and bottom, from 0 to 1.
    pub content: Vec<(f64, f64, f64, f64)>,
}

impl Drawing {
    /// Fits a mark on the screen to what the screen shows there. `size` is the one of the picture
    /// in which the content was found.
    pub fn fit(&mut self, found: &[Area], size: (f64, f64)) {
        let (width, height) = size;
        let bounds = |pick: fn(f64, f64) -> f64, start: f64| {
            self.points.iter().fold((start, start), |(x, y), point| {
                (pick(x, point.0), pick(y, point.1))
            })
        };
        let (left, top) = bounds(f64::min, 1.0);
        let (right, bottom) = bounds(f64::max, 0.0);
        let mut area = Area {
            left: left * width,
            top: top * height,
            right: right * width,
            bottom: bottom * height,
        };
        let share = |area: Area| {
            (
                area.left / width,
                area.top / height,
                area.right / width,
                area.bottom / height,
            )
        };
        if self.shape == Shape::Box {
            area = content::fit(area, found);
            let (left, top, right, bottom) = share(area);
            self.points = vec![(left, top), (right, bottom)];
        }
        self.content = content::nearby(area, found, size)
            .into_iter()
            .map(share)
            .collect();
    }
}

/// Reads a color, with the word `fill` behind it or not.
fn parse_style(field: &str) -> Option<(Color, bool)> {
    let mut words = field.split_whitespace();
    let color = Color::parse(words.next()?)?;
    Some((color, words.next() == Some("fill")))
}

fn parse_numbers(field: &str) -> Option<Vec<f64>> {
    field
        .split([',', ' '])
        .filter(|number| !number.is_empty())
        .map(|number| {
            number
                .parse()
                .ok()
                .filter(|number: &f64| number.is_finite())
        })
        .collect()
}

/// A drawing as the answer describes it, in pixels of a screenshot or units of the board.
#[derive(Debug, Clone, PartialEq)]
pub struct DrawTag {
    shape: Shape,
    numbers: Vec<f64>,
    color: Color,
    is_filled: bool,
    label: String,
    /// Counted from 1. `None` is the board.
    screen: Option<usize>,
}

impl DrawTag {
    /// Reads `circle|510,300,90,60|red|Save button|screen1`. Claude sometimes puts a `|` between
    /// the points, too, so all fields before the color count as numbers.
    pub fn parse(body: &str) -> Option<Self> {
        let mut fields = body.split('|').map(str::trim);
        let shape = Shape::parse(fields.next()?)?;
        let mut numbers = Vec::new();
        let (color, is_filled) = loop {
            let field = fields.next()?;
            if let Some(style) = parse_style(field) {
                break style;
            }
            numbers.extend(parse_numbers(field)?);
        };
        let label = clean_label(fields.next()?);
        let screen = match fields.next()? {
            "board" => None,
            place => Some(place.strip_prefix("screen")?.parse().ok()?),
        };
        (numbers.len() <= 2 * MAX_POINTS && fields.next().is_none()).then_some(Self {
            shape,
            numbers,
            color,
            is_filled,
            label,
            screen,
        })
    }

    /// Checks the drawing against the pictures that were really sent.
    pub fn place(self, screens: &[Screen]) -> Option<Drawing> {
        let (surface, (width, height)) = match self.screen {
            None => (Surface::Board, BOARD_SIZE),
            Some(number) => {
                let screen = screens.get(number.checked_sub(1)?)?;
                let size = (f64::from(screen.width), f64::from(screen.height));
                (Surface::Monitor(screen.monitor), size)
            }
        };
        let pairs = self.numbers.as_chunks::<2>();
        if !pairs.1.is_empty() {
            return None;
        }
        let corners = match (self.shape, self.numbers.as_slice()) {
            (Shape::Circle, &[x, y, across, down]) if across > 0.0 && down > 0.0 => {
                vec![(x - across, y - down), (x + across, y + down)]
            }
            (Shape::Box, &[x, y, w, h]) if w > 0.0 && h > 0.0 => vec![(x, y), (x + w, y + h)],
            (Shape::Circle | Shape::Box, _) => return None,
            _ => pairs.0.iter().map(|&[x, y]| (x, y)).collect(),
        };
        let is_visible =
            |&(x, y): &(f64, f64)| (0.0..=width).contains(&x) && (0.0..=height).contains(&y);
        if corners.len() < self.shape.min_points()
            || !corners.iter().any(is_visible)
            || (self.shape == Shape::Text && self.label.is_empty())
        {
            return None;
        }
        let points = corners
            .iter()
            .map(|(x, y)| ((x / width).clamp(0.0, 1.0), (y / height).clamp(0.0, 1.0)))
            .collect();
        Some(Drawing {
            surface,
            shape: self.shape,
            color: self.color,
            is_filled: self.is_filled,
            points,
            label: self.label,
            content: vec![],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    fn screens() -> Vec<Screen> {
        vec![Screen {
            monitor: 3,
            width: 200,
            height: 100,
            has_pointer: true,
            jpeg: vec![],
            pointer: None,
            circled: None,
        }]
    }

    fn draw(body: &str) -> Option<Drawing> {
        DrawTag::parse(body)?.place(&screens())
    }

    #[test]
    fn places_a_circle_on_the_right_monitor() {
        assert_eq!(
            draw("circle|100,50,20,10|red|Save|screen1").unwrap(),
            Drawing {
                surface: Surface::Monitor(3),
                shape: Shape::Circle,
                color: Color::Red,
                is_filled: false,
                points: vec![(0.4, 0.4), (0.6, 0.6)],
                label: "Save".into(),
                content: vec![],
            }
        );
    }

    #[test]
    fn fits_a_box_and_notes_the_words_around_it() {
        let word = Area {
            left: 20.0,
            top: 40.0,
            right: 60.0,
            bottom: 52.0,
        };
        let mut drawing = draw("box|10,30,100,20|red|Text|screen1").unwrap();
        drawing.fit(&[word], (200.0, 100.0));
        assert_eq!(drawing.points, [(0.05, 0.3), (0.55, 0.52)]);
        assert_eq!(drawing.content, [(0.1, 0.4, 0.3, 0.52)]);

        let mut circle = draw("circle|60,45,50,5|red|Text|screen1").unwrap();
        let points = circle.points.clone();
        circle.fit(&[word], (200.0, 100.0));
        assert_eq!(circle.points, points, "only boxes fit around lines");
        assert_eq!(circle.content.len(), 1);
    }

    #[test]
    fn places_a_filled_box_on_the_board() {
        let drawing = draw("box | 100, 70, 400, 350 | blue fill | Pump | board").unwrap();
        assert_eq!(drawing.surface, Surface::Board);
        assert_eq!(drawing.points, [(0.1, 0.1), (0.5, 0.6)]);
        assert!(drawing.is_filled);
    }

    #[test]
    fn cuts_shapes_off_at_the_edge() {
        let drawing = draw("line|-50,50,300,50|black||screen1").map(|d| d.points);
        assert_eq!(drawing, None, "both ends are outside");
        let drawing = draw("arrow|100,50,300,50|black||screen1").unwrap();
        assert_eq!(drawing.points, [(0.5, 0.5), (1.0, 0.5)]);
    }

    /// The first three are from a real answer about a heat pump.
    #[rstest]
    #[case::curve(
        "curve|250,220|190,250|310,290|190,330|310,370|190,410|310,450|250,490\
         |blue|evaporator|board",
        "curve|250,220,190,250,310,290,190,330,310,370,190,410,310,450,250,490\
         |blue|evaporator|board"
    )]
    #[case::second_curve(
        "curve|750,220|690,250|810,290|690,330|810,370|690,410|810,450|750,490\
         |red|condenser|board",
        "curve|750,220,690,250,810,290,690,330,810,370,690,410,810,450,750,490\
         |red|condenser|board"
    )]
    #[case::line_without_label(
        "line|500,220|500,500|gray||board",
        "line|500,220,500,500|gray||board"
    )]
    #[case::size_of_a_box(
        "box|100,70|400,350|blue fill|A|board",
        "box|100,70,400,350|blue fill|A|board"
    )]
    #[case::label_like_a_number("line|1,2|3,4|red|42|board", "line|1,2,3,4|red|42|board")]
    #[case::label_like_a_color("line|1,2|3,4|red|blue|board", "line|1,2,3,4|red|blue|board")]
    fn reads_points_in_fields_of_their_own(#[case] apart: &str, #[case] together: &str) {
        let drawing = draw(apart);
        assert!(drawing.is_some());
        assert_eq!(drawing, draw(together));
    }

    #[rstest]
    #[case::unknown_shape("script|1,2|red||board")]
    #[case::unknown_color("line|1,2,3,4|url(x)||board")]
    #[case::not_a_number("line|1,2,NaN,4|red||board")]
    #[case::not_a_number_further_on("line|1,2|3,inf|red||board")]
    #[case::words_between_points("line|1,2|here|3,4|red||board")]
    #[case::odd_numbers("line|1,2,3|red||board")]
    #[case::odd_numbers_apart("line|1,2|3|red||board")]
    #[case::no_numbers("line|red||board")]
    #[case::only_points("line|1,2|3,4")]
    #[case::too_few_points("area|1,2,3,4|red||board")]
    #[case::negative_size("circle|50,50,-5,5|red||board")]
    #[case::circle_without_size("circle|50,50|red||board")]
    #[case::unknown_screen("line|1,2,3,4|red||screen2")]
    #[case::screen_zero("line|1,2,3,4|red||screen0")]
    #[case::text_without_words("text|1,2|red||board")]
    #[case::missing_fields("line|1,2,3,4|red")]
    #[case::extra_field("line|1,2,3,4|red||board|more")]
    fn ignores_invalid_drawings(#[case] body: &str) {
        assert_eq!(draw(body), None);
    }

    #[rstest]
    fn limits_the_number_of_points(#[values(",", "|")] between: &str) {
        let line = |count| format!("line|{}|red||board", vec!["5,5"; count].join(between));
        assert!(draw(&line(MAX_POINTS)).is_some());
        assert_eq!(draw(&line(MAX_POINTS + 1)), None);
    }

    #[rstest]
    fn every_name_is_read_back(
        #[values("circle", "box", "arrow", "line", "curve", "area", "flow", "text")] shape: &str,
        #[values("black", "gray", "red", "orange", "green", "blue", "purple")] color: &str,
    ) {
        assert_eq!(Shape::parse(shape).unwrap().name(), shape);
        assert_eq!(Color::parse(color).unwrap().name(), color);
    }
}
