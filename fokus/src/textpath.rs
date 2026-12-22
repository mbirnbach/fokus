//! Text that follows a circle or any other curve.
//!
//! The curve belongs to the text object, in layout units with the layout's
//! origin as its centre, so the text can be moved, turned and resized as one
//! and edited like any other. Every line of text gets a baseline of its own:
//! the curve moved sideways by the line's distance from it. Letters are set
//! along that baseline (by usvg, with kerning), each one turned but not bent.
//!
//! Text turns itself around to read from left to right, so at the bottom of a
//! circle the letters stand with their tops towards the centre.

use serde::{Deserialize, Serialize};

use crate::bezier::{dist, SubPath};
use crate::fonts::{EM, LINE_HEIGHT};

type Pt = (f64, f64);

/// Points a circle is made of.
const CIRCLE_POINTS: usize = 360;
/// Points per curved segment.
const SEGMENT_POINTS: usize = 40;
/// Smallest radius a baseline on a circle may have, layout units.
const MIN_RADIUS: f64 = EM * 0.2;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Shape {
    /// Around the layout's origin.
    Circle { r: f64 },
    Curve(SubPath),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextPath {
    pub shape: Shape,
    /// Inside a closed shape instead of outside; below an open line instead
    /// of above.
    #[serde(default)]
    pub inner: bool,
    /// Where the middle of the text is, 0..1 along the shape. A circle starts
    /// at the top and runs clockwise.
    pub at: f64,
    /// Distance from the shape to the letters, layout units.
    pub gap: f64,
    /// Letters the other way up than they would read best.
    #[serde(default)]
    pub flip: bool,
}

/// How far the letters reach above the first and below the last baseline.
#[derive(Debug, Clone, Copy)]
pub struct Extent {
    pub ascent: f64,
    pub descent: f64,
}

/// A baseline: where a line of text runs.
#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    pub pts: Vec<Pt>,
    /// Distance along `pts` at each point.
    lengths: Vec<f64>,
    /// Distance along `pts` of the middle of the text.
    pub middle: f64,
}

impl Track {
    fn new(pts: Vec<Pt>, middle: f64) -> Self {
        let lengths = lengths(&pts);
        Track { pts, lengths, middle }
    }

    /// The point `s` along the baseline and the direction there.
    pub fn at(&self, s: f64) -> (Pt, Pt) {
        let i = self.lengths.partition_point(|&l| l <= s).clamp(1, self.pts.len() - 1);
        let (a, b) = (self.pts[i - 1], self.pts[i]);
        let t = direction(a, b);
        let along = s - self.lengths[i - 1];
        ((a.0 + t.0 * along, a.1 + t.1 * along), t)
    }

    /// As SVG path data.
    pub fn svg(&self) -> String {
        let mut d = String::with_capacity(self.pts.len() * 18);
        for (i, p) in self.pts.iter().enumerate() {
            d.push_str(&format!("{}{:.3} {:.3}", if i == 0 { "M" } else { "L" }, p.0, p.1));
        }
        d
    }
}

fn lengths(pts: &[Pt]) -> Vec<f64> {
    let mut sum = 0.0;
    let mut out = vec![0.0];
    for w in pts.windows(2) {
        sum += dist(w[0], w[1]);
        out.push(sum);
    }
    out
}

fn direction(a: Pt, b: Pt) -> Pt {
    let d = dist(a, b).max(1e-12);
    ((b.0 - a.0) / d, (b.1 - a.1) / d)
}

/// Where the tops of letters point on a line running along `t` (y down).
pub fn up(t: Pt) -> Pt {
    (t.1, -t.0)
}

/// Twice the signed area; positive when running clockwise on screen.
fn area(pts: &[Pt]) -> f64 {
    pts.windows(2).map(|w| w[0].0 * w[1].1 - w[1].0 * w[0].1).sum()
}

impl Shape {
    pub fn closed(&self) -> bool {
        match self {
            Shape::Circle { .. } => true,
            Shape::Curve(c) => c.closed,
        }
    }

    /// Points along the shape, close enough together to turn letters
    /// smoothly. A closed shape ends on its first point.
    pub fn points(&self) -> Vec<Pt> {
        let mut out: Vec<Pt> = match self {
            Shape::Circle { r } => (0..=CIRCLE_POINTS)
                .map(|i| {
                    let (s, c) = ((i % CIRCLE_POINTS) as f64 / CIRCLE_POINTS as f64 * std::f64::consts::TAU).sin_cos();
                    (r * s, -r * c)
                })
                .collect(),
            Shape::Curve(c) => {
                let mut pts: Vec<Pt> = c.nodes.first().map(|n| n.p).into_iter().collect();
                for i in 0..c.segment_count() {
                    let seg = c.segment(i);
                    let n = if matches!(seg, crate::bezier::Seg::Line(..)) { 1 } else { SEGMENT_POINTS };
                    pts.extend((1..=n).map(|k| seg.at(k as f64 / n as f64)));
                }
                pts
            }
        };
        out.dedup_by(|b, a| dist(*a, *b) < 1e-6);
        out
    }

    /// How far along the shape (0..1) the point nearest to `p` is.
    pub fn nearest(&self, p: Pt) -> f64 {
        let pts = self.points();
        let l = lengths(&pts);
        let total = l.last().copied().unwrap_or(0.0).max(1e-12);
        let mut best = (f64::MAX, 0.0);
        for (i, w) in pts.windows(2).enumerate() {
            let t = direction(w[0], w[1]);
            let along = ((p.0 - w[0].0) * t.0 + (p.1 - w[0].1) * t.1).clamp(0.0, l[i + 1] - l[i]);
            let d = dist(p, (w[0].0 + t.0 * along, w[0].1 + t.1 * along));
            if d < best.0 {
                best = (d, (l[i] + along) / total);
            }
        }
        best.1
    }
}

impl TextPath {
    /// Keep the curve's size in mm when the letters' scale changes by `k`.
    pub fn rescale(&mut self, k: f64) {
        self.gap /= k;
        match &mut self.shape {
            Shape::Circle { r } => *r /= k,
            Shape::Curve(c) => *c = c.map(&|(x, y)| (x / k, y / k)),
        }
    }

    /// The baselines for lines of text of these `widths`. None if the letters
    /// don't fit the curve (inside a circle that is too small).
    pub fn tracks(&self, widths: &[f64], extent: Extent) -> Option<Vec<Track>> {
        let mut pts = self.shape.points();
        let closed = self.shape.closed();
        if pts.len() < 2 {
            return None;
        }
        let total = *lengths(&pts).last()?;
        let mut middle = if closed { self.at.rem_euclid(1.0) } else { self.at.clamp(0.0, 1.0) } * total;
        // Turn around to read from left to right.
        let backwards = Track::new(pts.clone(), 0.0).at(middle).1.0 < -1e-6;
        if backwards != self.flip {
            pts.reverse();
            middle = total - middle;
        }
        // Whether the letters stand on the shape or hang below it.
        let standing = if closed { (area(&pts) > 0.0) != self.inner } else { !self.inner };
        widths
            .iter()
            .enumerate()
            .map(|(i, &width)| {
                let rows = if standing { widths.len() - 1 - i } else { i } as f64 * EM * LINE_HEIGHT;
                let offset = if standing { self.gap + extent.descent + rows } else { -(self.gap + extent.ascent + rows) };
                if let Shape::Circle { r } = self.shape {
                    let outwards = (area(&pts) > 0.0) == (offset > 0.0);
                    if r + if outwards { offset.abs() } else { -offset.abs() } < MIN_RADIUS {
                        return None;
                    }
                }
                Some(baseline(&pts, closed, middle, offset, width))
            })
            .collect()
    }
}

/// `pts` moved by `offset` towards the letters' tops, long enough for text
/// `width` wide around `middle` (a distance along `pts`).
fn baseline(pts: &[Pt], closed: bool, middle: f64, offset: f64, width: f64) -> Track {
    let n = pts.len();
    let moved: Vec<Pt> = (0..n)
        .map(|i| {
            let before = if i > 0 { Some(direction(pts[i - 1], pts[i])) } else { closed.then(|| direction(pts[n - 2], pts[n - 1])) };
            let after = if i + 1 < n { Some(direction(pts[i], pts[i + 1])) } else { closed.then(|| direction(pts[0], pts[1])) };
            let (a, b) = (before.or(after).unwrap_or((1.0, 0.0)), after.or(before).unwrap_or((1.0, 0.0)));
            let len = (a.0 + b.0).hypot(a.1 + b.1);
            let u = up(if len > 1e-9 { ((a.0 + b.0) / len, (a.1 + b.1) / len) } else { a });
            (pts[i].0 + u.0 * offset, pts[i].1 + u.1 * offset)
        })
        .collect();
    // The same place on the moved line.
    let (from, to) = (lengths(pts), lengths(&moved));
    let i = from.partition_point(|&l| l <= middle).clamp(1, n - 1);
    let share = (middle - from[i - 1]) / (from[i] - from[i - 1]).max(1e-12);
    let middle = to[i - 1] + (to[i] - to[i - 1]) * share.clamp(0.0, 1.0);
    let total = to[n - 1];
    let need = width / 2.0 + EM;
    if closed {
        // As often around as the text needs, with its middle in the middle.
        let turns = (need / total.max(1e-9)).ceil().clamp(1.0, 20.0) as usize;
        let mut all = moved.clone();
        for _ in 0..turns * 2 {
            all.extend_from_slice(&moved[1..]);
        }
        Track::new(all, middle + total * turns as f64)
    } else {
        // Straight on where the curve ends, so no letter gets lost.
        let (a, b) = (direction(moved[0], moved[1]), direction(moved[n - 2], moved[n - 1]));
        let mut all = vec![(moved[0].0 - a.0 * need, moved[0].1 - a.1 * need)];
        all.extend_from_slice(&moved);
        all.push((moved[n - 1].0 + b.0 * need, moved[n - 1].1 + b.1 * need));
        Track::new(all, middle + need)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXTENT: Extent = Extent { ascent: 70.0, descent: 20.0 };

    fn circle(inner: bool, at: f64) -> TextPath {
        TextPath { shape: Shape::Circle { r: 500.0 }, inner, at, gap: 10.0, flip: false }
    }

    /// Radius of the baseline and where the letters' tops point (1 = outwards).
    fn stand(p: &TextPath) -> (f64, f64) {
        let t = &p.tracks(&[300.0], EXTENT).unwrap()[0];
        let (q, dir) = t.at(t.middle);
        let r = q.0.hypot(q.1);
        let u = up(dir);
        (r, (u.0 * q.0 + u.1 * q.1) / r)
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.5
    }

    #[test]
    fn text_on_a_circle_keeps_its_distance_and_reads_left_to_right() {
        // Top, outside: standing on the circle, above the descenders.
        let (r, out) = stand(&circle(false, 0.0));
        assert!(close(r, 530.0) && out > 0.99, "{r} {out}");
        // Top, inside: hanging below the line by the height of the letters.
        let (r, out) = stand(&circle(true, 0.0));
        assert!(close(r, 420.0) && out > 0.99, "{r} {out}");
        // At the bottom the letters stand the other way round.
        let (r, out) = stand(&circle(true, 0.5));
        assert!(close(r, 470.0) && out < -0.99, "{r} {out}");
        let (r, out) = stand(&circle(false, 0.5));
        assert!(close(r, 580.0) && out < -0.99, "{r} {out}");
        for p in [circle(false, 0.0), circle(true, 0.5), circle(true, 0.1), circle(false, 0.6)] {
            let t = &p.tracks(&[300.0], EXTENT).unwrap()[0];
            assert!(t.at(t.middle).1.0 > 0.0);
        }
    }

    #[test]
    fn flipping_keeps_the_side() {
        let flipped = TextPath { flip: true, ..circle(true, 0.0) };
        let (r, out) = stand(&flipped);
        assert!(close(r, 470.0) && out < -0.99, "{r} {out}");
    }

    #[test]
    fn lines_stack_away_from_the_shape() {
        let radius = |t: &Track| { let (p, _) = t.at(t.middle); p.0.hypot(p.1) };
        let t = circle(false, 0.0).tracks(&[300.0, 200.0], EXTENT).unwrap();
        assert!(close(radius(&t[1]), 530.0) && close(radius(&t[0]), 530.0 + EM * LINE_HEIGHT), "the last line is next to the circle");
        let t = circle(true, 0.0).tracks(&[300.0, 200.0], EXTENT).unwrap();
        assert!(close(radius(&t[0]), 420.0) && close(radius(&t[1]), 420.0 - EM * LINE_HEIGHT));
    }

    #[test]
    fn too_small_a_circle_is_refused_inside_but_not_outside() {
        let small = |inner| TextPath { shape: Shape::Circle { r: 60.0 }, ..circle(inner, 0.0) };
        assert!(small(true).tracks(&[300.0], EXTENT).is_none());
        assert!(small(false).tracks(&[300.0], EXTENT).is_some());
    }

    #[test]
    fn open_lines_go_on_straight_past_their_ends() {
        let line = |a, b| TextPath { shape: Shape::Curve(SubPath::polyline(&[a, b])), inner: false, at: 0.5, gap: 0.0, flip: false };
        for p in [line((0.0, 0.0), (100.0, 0.0)), line((100.0, 0.0), (0.0, 0.0))] {
            let t = &p.tracks(&[500.0], Extent { ascent: 70.0, descent: 0.0 }).unwrap()[0];
            let (a, dir) = t.at(t.middle - 250.0);
            assert!((a.0 + 200.0).abs() < 1e-6 && a.1.abs() < 1e-6 && dir.0 > 0.99, "{a:?} {dir:?}");
        }
        // Below the line instead: lower by the height of the letters (y down).
        let below = TextPath { inner: true, ..line((0.0, 0.0), (100.0, 0.0)) };
        let t = &below.tracks(&[50.0], EXTENT).unwrap()[0];
        assert!((t.at(t.middle).0.1 - 70.0).abs() < 1e-6);
    }

    #[test]
    fn nearest_place_on_a_circle() {
        let c = Shape::Circle { r: 100.0 };
        assert!((c.nearest((50.0, 0.0)) - 0.25).abs() < 0.01);
        assert!((c.nearest((0.0, 300.0)) - 0.5).abs() < 0.01);
    }
}
