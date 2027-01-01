//! Finds what the user circled with the mouse while they were speaking.

/// Smaller loops are a trembling hand.
const MIN_LOOP: f64 = 24.0;
/// The ends of a loop may miss each other by this share of its size.
const MAX_GAP: f64 = 0.35;
/// How much of the rectangle around it a loop fills at least. A circle fills 0.79 of it, and a line
/// that goes there and back almost nothing.
const MIN_FILL: f64 = 0.35;
/// Enough to recognise a loop, and few enough to compare all of them.
const MAX_POINTS: usize = 240;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

impl Area {
    fn at((x, y): (f64, f64)) -> Self {
        Self {
            left: x,
            top: y,
            right: x,
            bottom: y,
        }
    }

    fn including(self, (x, y): (f64, f64)) -> Self {
        Self {
            left: self.left.min(x),
            top: self.top.min(y),
            right: self.right.max(x),
            bottom: self.bottom.max(y),
        }
    }

    pub fn width(&self) -> f64 {
        self.right - self.left
    }

    pub fn height(&self) -> f64 {
        self.bottom - self.top
    }
}

/// The largest loop in the path of the mouse. The user first moves to the spot and then around it,
/// so a loop can start and end anywhere in the path.
pub fn circled(path: &[(f64, f64)]) -> Option<Area> {
    let step = path.len().div_ceil(MAX_POINTS).max(1);
    let points: Vec<_> = path
        .iter()
        .copied()
        .step_by(step)
        .chain(path.last().copied())
        .collect();
    // Sums of cross products, from which the surface between any two points follows at once.
    let mut sums = vec![0.0];
    for pair in points.windows(2) {
        let [(ax, ay), (bx, by)] = [pair[0], pair[1]];
        sums.push(sums[sums.len() - 1] + ax * by - bx * ay);
    }
    let mut best: Option<(f64, Area)> = None;
    for (start, &(sx, sy)) in points.iter().enumerate() {
        let mut area = Area::at((sx, sy));
        for (end, &(ex, ey)) in points.iter().enumerate().skip(start + 1) {
            area = area.including((ex, ey));
            let (width, height) = (area.width(), area.height());
            let gap = (ex - sx).hypot(ey - sy) / width.max(height);
            if width.max(height) < MIN_LOOP || gap > MAX_GAP {
                continue;
            }
            let closing = ex * sy - sx * ey;
            let surface = ((sums[end] - sums[start] + closing) / 2.0).abs();
            // A wide gap means that the way there or back is part of it.
            let score = surface * (1.0 - gap);
            // Going round several times adds up, so only a lower bound makes sense.
            if surface >= width * height * MIN_FILL && best.is_none_or(|(most, _)| score > most) {
                best = Some((score, area));
            }
        }
    }
    best.map(|(_, area)| area)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    fn circle(x: f64, y: f64, radius: f64, turns: f64) -> Vec<(f64, f64)> {
        let point = |i: u32| {
            let angle = f64::from(i) / 60.0 * TAU * turns;
            (x + radius * angle.cos(), y + radius * angle.sin())
        };
        (0..=60).map(point).collect()
    }

    fn line(from: (f64, f64), to: (f64, f64)) -> Vec<(f64, f64)> {
        let share = |i: u32| f64::from(i) / 30.0;
        let at = |i| {
            (
                from.0 + (to.0 - from.0) * share(i),
                from.1 + (to.1 - from.1) * share(i),
            )
        };
        (0..=30).map(at).collect()
    }

    fn assert_around(area: Option<Area>, x: f64, y: f64, radius: f64) {
        let area = area.expect("a loop");
        let edges = [x - radius, y - radius, x + radius, y + radius];
        for (found, expected) in [area.left, area.top, area.right, area.bottom]
            .iter()
            .zip(edges)
        {
            assert!((found - expected).abs() < radius * 0.35, "{area:?}");
        }
    }

    #[test]
    fn finds_a_circle_after_the_way_there_and_before_the_way_back() {
        let mut path = line((0.0, 0.0), (650.0, 400.0));
        path.extend(circle(600.0, 400.0, 50.0, 1.0));
        path.extend(line((650.0, 400.0), (1500.0, 900.0)));
        assert_around(circled(&path), 600.0, 400.0, 50.0);
    }

    #[test]
    fn finds_a_circle_that_is_not_quite_closed_or_drawn_twice() {
        assert_around(
            circled(&circle(300.0, 300.0, 80.0, 0.92)),
            300.0,
            300.0,
            80.0,
        );
        assert_around(
            circled(&circle(300.0, 300.0, 80.0, 2.1)),
            300.0,
            300.0,
            80.0,
        );
    }

    #[test]
    fn ignores_what_is_no_circle() {
        let mut there_and_back = line((100.0, 100.0), (900.0, 300.0));
        there_and_back.extend(line((900.0, 300.0), (100.0, 104.0)));
        assert_eq!(circled(&there_and_back), None);
        assert_eq!(circled(&circle(50.0, 50.0, 5.0, 1.0)), None);
        assert_eq!(circled(&circle(300.0, 300.0, 80.0, 0.5)), None);
        assert_eq!(circled(&[]), None);
        assert_eq!(circled(&[(1.0, 1.0)]), None);
    }
}
