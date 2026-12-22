//! The design being edited: a list of objects (shapes, paths, text,
//! images), what happens to each colour, and undo history.
//!
//! Design coordinates are mm on the bed as seen from the front of the
//! machine: x to the right, y down, origin at the bed's top-left. The job
//! itself always starts where the laser head is, with the design's top-right
//! corner (the corner nearest our machine's origin) at the head.
//!
//! Burn settings are not stored here: a job uses one material, and each
//! colour layer only says what to do (cut, mark, engrave or skip). The
//! material supplies the speed and power for that operation. A layer with an
//! image in it is always a Photo layer (or skipped).

use std::path::Path;

use ruida::fill::{FillRule, Shape as FillShape};
use ruida::writer::{JobLayer, LayerKind};
use serde::{Deserialize, Serialize};

use crate::bezier::{self, SubPath};
use crate::fonts::{self, Ink};
use crate::kerf;
use crate::materials::{Material, OpSettings, Operation};
use crate::paths;
use crate::raster::{self, ImageData, ImageLook, ImageMode};
use crate::t;
use crate::textpath::{Shape as TextShape, TextPath};

pub type Pt = (f64, f64);
pub type Bounds = (Pt, Pt);

/// Curves are flattened to lines no further than this from the true curve.
const FLATTEN_TOLERANCE_MM: f64 = 0.02;
const PX_TO_MM: f64 = 25.4 / 96.0;
/// Hatch spacing shown for engrave layers that have no settings yet.
pub const PREVIEW_LINE_INTERVAL_MM: f32 = 0.1;
/// Time estimate constants, measured on our machine (see `line_time_s`, `engrave_time_s`).
const LINE_TURN_S: f64 = 0.12;
const PATH_START_S: f64 = 0.2;
/// Smallest width / height an object can be resized to.
pub const MIN_SIZE: f64 = 0.1;
/// Font size of new text (one em), mm.
pub const DEFAULT_TEXT_SIZE: f64 = 12.0;
/// Distance between text and the shape it is put on, mm.
const TEXT_GAP_MM: f64 = 2.0;
/// Speed of the Frame move around the design (mm/s, laser off).
pub const FRAME_SPEED: f64 = 100.0;
/// Dot size of Photo layers whose settings give no line spacing, mm (254 dpi).
pub const DEFAULT_PHOTO_INTERVAL_MM: f32 = 0.1;
/// Finest photo line spacing offered, mm (508 dpi; finer dots only blur).
pub const MIN_PHOTO_INTERVAL_MM: f32 = 0.05;
/// Longest side of an image when it is placed, mm.
const IMAGE_PLACE_MAX_MM: f64 = 100.0;

// ---------------------------------------------------------------- objects

/// Text settings: family name, weight and slant.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextStyle {
    pub family: String,
    #[serde(default)]
    pub bold: bool,
    #[serde(default)]
    pub italic: bool,
}

impl TextStyle {
    pub fn fonts(&self) -> fonts::Style {
        fonts::Style { family: self.family.clone(), bold: self.bold, italic: self.italic }
    }
}

impl Default for TextStyle {
    fn default() -> Self {
        TextStyle { family: fonts::DEFAULT_FAMILY.into(), bold: false, italic: false }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(from = "KindFile")]
pub enum Kind {
    Rect { radius: f64 },
    Ellipse,
    Polygon { sides: u32 },
    /// Drawn or imported paths, normalised to 0..1 of the object's box.
    /// Engraving fills them with the non-zero rule unless `even_odd` (as the
    /// SVG they came from asked).
    Path { subpaths: Vec<SubPath>, filled: bool, even_odd: bool },
    /// Text as outlines, normalised to 0..1 of the object's box. `ink` is
    /// the outlines' box in layout units, `scale` mm per layout unit (x, y).
    /// With `path` the text follows a circle or curve.
    Text {
        text: String,
        style: TextStyle,
        outlines: Vec<SubPath>,
        ink: Ink,
        scale: (f64, f64),
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<TextPath>,
    },
    /// A bitmap stretched over the object's box; engraved as dots.
    Image { image: ImageData, look: ImageLook },
}

/// How objects are read from project files; older files stored paths as
/// point lists and text with one of three fonts.
#[derive(Deserialize)]
enum KindFile {
    Rect { radius: f64 },
    Ellipse,
    Polygon { sides: u32 },
    Path {
        #[serde(default)]
        subpaths: Vec<SubPath>,
        #[serde(default)]
        polylines: Vec<Vec<Pt>>,
        filled: bool,
        #[serde(default)]
        even_odd: bool,
    },
    Text {
        text: String,
        #[serde(default)]
        style: Option<TextStyle>,
        /// Version 1: "Sans", "Serif" or "Mono".
        #[serde(default)]
        font: Option<String>,
        #[serde(default)]
        bold: bool,
        outlines: OutlinesFile,
        #[serde(default)]
        ink: Option<Ink>,
        #[serde(default)]
        scale: Option<(f64, f64)>,
        #[serde(default)]
        path: Option<TextPath>,
    },
    Image {
        image: ImageData,
        #[serde(default)]
        look: ImageLook,
    },
}

#[derive(Deserialize)]
#[serde(untagged)]
enum OutlinesFile {
    Curves(Vec<SubPath>),
    Points(Vec<Vec<Pt>>),
}

impl OutlinesFile {
    fn curves(self) -> Vec<SubPath> {
        match self {
            OutlinesFile::Curves(c) => c,
            OutlinesFile::Points(p) => p.iter().map(|pl| SubPath::polyline(pl)).collect(),
        }
    }
}

impl From<KindFile> for Kind {
    fn from(k: KindFile) -> Self {
        match k {
            KindFile::Rect { radius } => Kind::Rect { radius },
            KindFile::Ellipse => Kind::Ellipse,
            KindFile::Polygon { sides } => Kind::Polygon { sides },
            KindFile::Path { mut subpaths, polylines, filled, even_odd } => {
                subpaths.extend(polylines.iter().map(|pl| SubPath::polyline(pl)));
                Kind::Path { subpaths, filled, even_odd }
            }
            KindFile::Text { text, style, font, bold, outlines, ink, scale, path } => {
                let style = style.unwrap_or_else(|| TextStyle { family: fonts::legacy_family(font.as_deref().unwrap_or("Sans")), bold, italic: false });
                // Old files have no layout box: recompute it below (`Object::fix_text`).
                Kind::Text { text, style, outlines: outlines.curves(), ink: ink.unwrap_or_default(), scale: scale.unwrap_or((0.0, 0.0)), path }
            }
            KindFile::Image { image, look } => Kind::Image { image, look },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Object {
    pub name: String,
    pub kind: Kind,
    /// Box (before rotation): top-left corner and size, mm.
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// Degrees, clockwise, around the box centre.
    pub rotation: f64,
    pub flip_x: bool,
    pub flip_y: bool,
    pub color: [u8; 3],
    pub group: Option<u32>,
    /// Can't be picked, moved or deleted until unlocked (e.g. the board).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
}

impl Object {
    pub fn new(kind: Kind, (x, y, w, h): (f64, f64, f64, f64), color: [u8; 3]) -> Self {
        let name = match &kind {
            Kind::Rect { .. } => t!("object-rect"),
            Kind::Ellipse => t!("object-ellipse"),
            Kind::Polygon { .. } => t!("object-polygon"),
            Kind::Path { .. } => t!("object-path"),
            Kind::Text { .. } => t!("object-text"),
            Kind::Image { .. } => t!("object-image"),
        };
        Object { name, kind, x, y, w, h, rotation: 0.0, flip_x: false, flip_y: false, color, group: None, locked: false }
    }

    /// A path from sub-paths in design mm.
    pub fn path(subpaths: Vec<SubPath>, color: [u8; 3]) -> Self {
        let (subpaths, rect) = normalise(subpaths);
        Object::new(Kind::Path { subpaths, filled: false, even_odd: false }, rect, color)
    }

    /// Text whose first baseline starts at `origin`; `size` is the font size
    /// (one em) in mm.
    pub fn text(text: &str, style: TextStyle, origin: Pt, size: f64, color: [u8; 3]) -> Result<Self, String> {
        let s = size / fonts::EM;
        let empty = Kind::Text { text: String::new(), style: style.clone(), outlines: Vec::new(), ink: Ink::default(), scale: (s, s), path: None };
        // An empty layout has its box at the layout origin (top of the first line).
        let mut o = Object::new(empty, (origin.0, origin.1 - fonts::EM * s, 0.0, 0.0), color);
        o.set_text(text, style)?;
        Ok(o)
    }

    /// Change a text object's content or style. The letters keep their size
    /// and the start of the first line (the curve, for text on one) stays
    /// where it is.
    pub fn set_text(&mut self, text: &str, style: TextStyle) -> Result<(), String> {
        self.fix_text();
        let Kind::Text { scale, path, .. } = &self.kind else { return Err("not a text object".into()) };
        let (scale, path) = (*scale, path.clone());
        self.relayout(text, style, scale, path, self.layout_point((0.0, 0.0)))
    }

    /// A point of the text's layout (layout units) on the bed.
    pub fn layout_point(&self, (x, y): Pt) -> Pt {
        let Kind::Text { ink, scale, .. } = &self.kind else { return (self.x, self.y) };
        self.to_world(((x - ink.x0) * scale.0, (y - ink.y0) * scale.1))
    }

    /// Lay the text out again with its layout origin at `origin` on the bed.
    /// On an error the object stays as it was.
    fn relayout(&mut self, text: &str, style: TextStyle, scale: (f64, f64), path: Option<TextPath>, origin: Pt) -> Result<(), String> {
        let layout = fonts::layout_on(text, &style.fonts(), path.as_ref())?;
        let (outlines, _) = normalise(layout.outlines);
        self.w = layout.ink.w * scale.0;
        self.h = layout.ink.h * scale.1;
        self.kind = Kind::Text { text: text.to_string(), style, outlines, ink: layout.ink, scale, path };
        let now = self.layout_point((0.0, 0.0));
        self.x += origin.0 - now.0;
        self.y += origin.1 - now.1;
        Ok(())
    }

    /// Change the letters' size (one em, mm). A curve keeps its own size and
    /// place; straight text grows from its top-left corner.
    pub fn set_text_size(&mut self, size: f64) -> Result<(), String> {
        self.fix_text();
        let Kind::Text { text, style, scale, path, .. } = self.kind.clone() else { return Err("not a text object".into()) };
        let k = size / (scale.1 * fonts::EM).max(1e-9);
        let corner = self.to_world((0.0, 0.0));
        let curved = path.is_some();
        let path = path.map(|mut p| {
            p.rescale(k);
            p
        });
        self.relayout(&text, style, (scale.0 * k, scale.1 * k), path, self.layout_point((0.0, 0.0)))?;
        if !curved {
            let now = self.to_world((0.0, 0.0));
            self.x += corner.0 - now.0;
            self.y += corner.1 - now.1;
        }
        Ok(())
    }

    /// Set, change or remove the curve the text follows. A new circle bends
    /// the text where it is; a changed one keeps its centre; without a curve
    /// the text goes straight around the middle of where it was.
    pub fn set_text_path(&mut self, path: Option<TextPath>) -> Result<(), String> {
        self.fix_text();
        let Kind::Text { text, style, scale, path: old, .. } = self.kind.clone() else { return Err("not a text object".into()) };
        if path.is_some() == old.is_some() {
            return self.relayout(&text, style, scale, path, self.layout_point((0.0, 0.0)));
        }
        if let Some(TextPath { shape: TextShape::Circle { r }, .. }) = path {
            let Kind::Text { ink, .. } = &self.kind else { unreachable!() };
            let centre = self.layout_point((ink.x0 + ink.w / 2.0, ink.y0 + ink.h + r));
            return self.relayout(&text, style, scale, path, centre);
        }
        let middle = self.to_world((self.w / 2.0, self.h / 2.0));
        self.relayout(&text, style, scale, path, (0.0, 0.0))?;
        let now = self.to_world((self.w / 2.0, self.h / 2.0));
        self.x += middle.0 - now.0;
        self.y += middle.1 - now.1;
        Ok(())
    }

    /// The circle a straight text is bent onto at first: the text covers a
    /// third of it.
    pub fn first_circle(&self) -> TextPath {
        let r = match &self.kind {
            Kind::Text { ink, .. } => (ink.w * 3.0 / std::f64::consts::TAU).max(fonts::EM * 1.5),
            _ => fonts::EM * 1.5,
        };
        TextPath { shape: TextShape::Circle { r }, inner: false, at: 0.0, gap: 0.0, flip: false }
    }

    /// Make the text follow `shape`: the circle itself for a round ellipse,
    /// else the shape's sub-path nearest to the text. Text lying in a closed
    /// shape goes inside its edge, near where it was.
    pub fn put_text_on(&mut self, shape: &Object) -> Result<(), String> {
        self.fix_text();
        let Kind::Text { text, style, scale, .. } = self.kind.clone() else { return Err("not a text object".into()) };
        let ((a0, b0), (a1, b1)) = self.bounds();
        let middle = ((a0 + a1) / 2.0, (b0 + b1) / 2.0);
        let curves = shape.curves();
        let near = |c: &SubPath| c.nearest(middle).map_or(f64::MAX, |n| n.2);
        let curve = curves.iter().filter(|c| c.segment_count() > 0).min_by(|a, b| near(a).total_cmp(&near(b))).ok_or_else(|| t!("err-text-no-line"))?;
        let outline = curve.flatten(FLATTEN_TOLERANCE_MM);
        let ((x0, y0), (x1, y1)) = points_bounds(outline.iter()).ok_or_else(|| t!("err-text-no-line"))?;
        let origin = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        // Letters keep their size; a stretched text goes back to its proportions.
        let s = scale.1;
        let units = |p: Pt| ((p.0 - origin.0) / s, (p.1 - origin.1) / s);
        let round = matches!(shape.kind, Kind::Ellipse) && (shape.w - shape.h).abs() < 1e-3;
        let line = if round { TextShape::Circle { r: shape.w / 2.0 / s } } else { TextShape::Curve(curve.map(&units)) };
        let inside = curve.closed && inside(&outline, middle);
        let at = if !curve.closed {
            0.5
        } else if dist(middle, origin) < 0.15 * (x1 - x0).min(y1 - y0) {
            // In the centre: no side is meant, so the top.
            line.nearest(units((origin.0, y0)))
        } else {
            line.nearest(units(middle))
        };
        // On a circle, exactly at the top, bottom or side when nearly there.
        let quarter = (at * 4.0).round() / 4.0;
        let at = if round && (at - quarter).abs() < 5.0 / 360.0 { quarter.rem_euclid(1.0) } else { at };
        let path = TextPath { shape: line, inner: inside, at, gap: TEXT_GAP_MM / s, flip: false };
        let (rotation, flips) = (self.rotation, (self.flip_x, self.flip_y));
        (self.rotation, self.flip_x, self.flip_y) = (0.0, false, false);
        let result = self.relayout(&text, style, (s, s), Some(path), origin);
        if result.is_err() {
            (self.rotation, (self.flip_x, self.flip_y)) = (rotation, flips);
        }
        result
    }

    /// The curve a text follows, on the bed.
    pub fn text_guide(&self) -> Option<Vec<Pt>> {
        let Kind::Text { path: Some(p), .. } = &self.kind else { return None };
        Some(p.shape.points().into_iter().map(|q| self.layout_point(q)).collect())
    }

    /// Text from version 1 files has no layout box or scale; work them out
    /// from its content (keeps the outlines it was saved with).
    pub fn fix_text(&mut self) {
        let Kind::Text { text, style, ink, scale, .. } = &mut self.kind else { return };
        if scale.0 > 0.0 {
            return;
        }
        match fonts::layout(text, &style.fonts()) {
            Ok(l) if l.ink.w > 0.0 && l.ink.h > 0.0 => {
                *ink = l.ink;
                *scale = (self.w / l.ink.w, self.h / l.ink.h);
            }
            _ => {
                let s = self.h.max(1.0) / fonts::EM;
                *scale = (s, s);
            }
        }
    }

    /// How engraving fills the shape: fonts and drawn shapes use the
    /// non-zero rule (overlapping parts of a letter stay filled).
    pub fn fill_rule(&self) -> FillRule {
        match self.kind {
            Kind::Path { even_odd: true, .. } => FillRule::EvenOdd,
            _ => FillRule::NonZero,
        }
    }

    /// Filled shapes suggest engraving rather than cutting.
    pub fn fill_hint(&self) -> bool {
        matches!(self.kind, Kind::Path { filled: true, .. } | Kind::Text { .. })
    }

    /// A closed shape that can be filled with copies: not text, no open lines.
    pub fn is_area(&self) -> bool {
        match &self.kind {
            Kind::Text { .. } => false,
            Kind::Path { subpaths, .. } => !subpaths.is_empty() && subpaths.iter().all(|s| s.closed),
            _ => self.w > 0.0 && self.h > 0.0,
        }
    }

    pub fn is_image(&self) -> bool {
        matches!(self.kind, Kind::Image { .. })
    }

    /// What a new layer for this object does.
    fn default_operation(&self) -> Operation {
        if self.is_image() {
            Operation::Photo
        } else if self.fill_hint() {
            Operation::Engrave
        } else {
            Operation::Cut
        }
    }

    /// The shape as curves in mm relative to the box's top-left, before
    /// flipping and rotation.
    fn local_curves(&self) -> Vec<SubPath> {
        let (w, h) = (self.w, self.h);
        match &self.kind {
            Kind::Rect { radius } => vec![bezier::rect(w, h, *radius)],
            Kind::Image { .. } => vec![bezier::rect(w, h, 0.0)],
            Kind::Ellipse => vec![bezier::ellipse(w, h)],
            Kind::Polygon { sides } => vec![bezier::polygon(w, h, *sides)],
            Kind::Path { subpaths, .. } | Kind::Text { outlines: subpaths, .. } => subpaths.iter().map(|s| s.map(&|(u, v)| (u * w, v * h))).collect(),
        }
    }

    /// Box-local mm (before flipping) → design mm.
    pub fn to_world(&self, (px, py): Pt) -> Pt {
        let (cx, cy) = (self.w / 2.0, self.h / 2.0);
        let px = if self.flip_x { self.w - px } else { px };
        let py = if self.flip_y { self.h - py } else { py };
        let (sin, cos) = self.rotation.to_radians().sin_cos();
        let (dx, dy) = (px - cx, py - cy);
        (self.x + cx + dx * cos - dy * sin, self.y + cy + dx * sin + dy * cos)
    }

    /// Design mm → box-local mm (before flipping); the inverse of `to_world`.
    pub fn to_local(&self, (x, y): Pt) -> Pt {
        let (cx, cy) = (self.w / 2.0, self.h / 2.0);
        let (sin, cos) = self.rotation.to_radians().sin_cos();
        let (dx, dy) = (x - self.x - cx, y - self.y - cy);
        let (px, py) = (cx + dx * cos + dy * sin, cy - dx * sin + dy * cos);
        (if self.flip_x { self.w - px } else { px }, if self.flip_y { self.h - py } else { py })
    }

    /// The shape as curves in design coordinates.
    pub fn curves(&self) -> Vec<SubPath> {
        self.local_curves().iter().map(|s| s.map(&|p| self.to_world(p))).collect()
    }

    /// Outline in design coordinates.
    pub fn outline(&self) -> Vec<Vec<Pt>> {
        bezier::flatten_all(&self.curves(), FLATTEN_TOLERANCE_MM)
    }

    pub fn bounds(&self) -> Bounds {
        if self.rotation.rem_euclid(360.0) == 0.0 {
            return ((self.x, self.y), (self.x + self.w, self.y + self.h));
        }
        points_bounds(self.outline().iter().flatten()).unwrap_or(((self.x, self.y), (self.x, self.y)))
    }

    /// Replace the shape with a path in design coordinates (no rotation or
    /// flipping left), for editing its points. Text loses its letters;
    /// images stay images.
    pub fn make_path(&mut self) {
        if self.is_image() || matches!(self.kind, Kind::Path { .. }) && self.rotation == 0.0 && !self.flip_x && !self.flip_y {
            return;
        }
        let filled = self.fill_hint();
        let even_odd = self.fill_rule() == FillRule::EvenOdd;
        let curves = self.curves();
        let name = if matches!(self.kind, Kind::Path { .. }) { self.name.clone() } else { t!("object-path") };
        let mut o = Object::path(curves, self.color);
        if let Kind::Path { filled: f, even_odd: e, .. } = &mut o.kind {
            *f = filled;
            *e = even_odd;
        }
        o.name = name;
        o.group = self.group;
        *self = o;
    }

    /// A path's curves in design coordinates (call `make_path` first).
    pub fn path_curves(&self) -> Option<Vec<SubPath>> {
        matches!(self.kind, Kind::Path { .. }).then(|| self.curves())
    }

    /// Set a path's curves from design coordinates; the box follows them.
    pub fn set_path_curves(&mut self, curves: Vec<SubPath>) {
        let Kind::Path { filled, even_odd, .. } = self.kind else { return };
        let (subpaths, (x, y, w, h)) = normalise(curves);
        (self.x, self.y, self.w, self.h) = (x, y, w, h);
        (self.rotation, self.flip_x, self.flip_y) = (0.0, false, false);
        self.kind = Kind::Path { subpaths, filled, even_odd };
    }
}

/// The objects to copy: sorted, without the shape itself.
fn fill_template(template: &[usize], container: usize, len: usize) -> Vec<usize> {
    let mut t: Vec<usize> = template.iter().copied().filter(|&i| i != container && i < len).collect();
    t.sort_unstable();
    t.dedup();
    t
}

/// Whether a closed outline surrounds `p`.
fn inside(outline: &[Pt], p: Pt) -> bool {
    outline.windows(2).fold(false, |odd, w| {
        let (a, b) = (w[0], w[1]);
        if (a.1 <= p.1) != (b.1 <= p.1) && p.0 < a.0 + (p.1 - a.1) / (b.1 - a.1) * (b.0 - a.0) { !odd } else { odd }
    })
}

fn points_bounds<'a>(pts: impl Iterator<Item = &'a Pt>) -> Option<Bounds> {
    pts.fold(None, |b, &(x, y)| match b {
        None => Some(((x, y), (x, y))),
        Some(((x0, y0), (x1, y1))) => Some(((x0.min(x), y0.min(y)), (x1.max(x), y1.max(y)))),
    })
}

/// Scale curves (mm) into 0..1 of the bounds of the drawn curve; returns
/// them with the bounds as (x, y, w, h). A zero width or height stays 0.
fn normalise(curves: Vec<SubPath>) -> (Vec<SubPath>, (f64, f64, f64, f64)) {
    let ((x0, y0), (x1, y1)) = bezier::bounds(&curves, FLATTEN_TOLERANCE_MM).unwrap_or(((0.0, 0.0), (0.0, 0.0)));
    let (w, h) = (x1 - x0, y1 - y0);
    let n = |v: f64, lo: f64, size: f64| if size > 0.0 { (v - lo) / size } else { 0.0 };
    let out = curves.iter().map(|s| s.map(&|(x, y)| (n(x, x0, w), n(y, y0, h)))).collect();
    (out, (x0, y0, w, h))
}

pub fn union(a: Bounds, b: Bounds) -> Bounds {
    ((a.0.0.min(b.0.0), a.0.1.min(b.0.1)), (a.1.0.max(b.1.0), a.1.1.max(b.1.1)))
}

// ---------------------------------------------------------------- start point

/// Where on the design the laser head is when the job starts, as in
/// LotusCut: one of 9 points on the box around all objects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Anchor {
    /// -1 = left, 0 = centre, 1 = right.
    pub h: i8,
    /// -1 = top, 0 = middle, 1 = bottom.
    pub v: i8,
}

impl Anchor {
    pub const TOP_RIGHT: Anchor = Anchor { h: 1, v: -1 };

    pub fn point(self, ((x0, y0), (x1, y1)): Bounds) -> Pt {
        let pick = |a: f64, b: f64, t: i8| match t {
            -1 => a,
            0 => (a + b) / 2.0,
            _ => b,
        };
        (pick(x0, x1, self.h), pick(y0, y1, self.v))
    }

    pub fn label(self) -> String {
        match (self.v, self.h) {
            (-1, -1) => t!("anchor-top-left"),
            (-1, 0) => t!("anchor-top"),
            (-1, _) => t!("anchor-top-right"),
            (0, -1) => t!("anchor-left"),
            (0, 0) => t!("anchor-centre"),
            (0, _) => t!("anchor-right"),
            (_, -1) => t!("anchor-bottom-left"),
            (_, 0) => t!("anchor-bottom"),
            _ => t!("anchor-bottom-right"),
        }
    }
}

// ---------------------------------------------------------------- layers

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    Do(Operation),
    Skip,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayerSettings {
    pub color: [u8; 3],
    pub action: Action,
    /// Hand-tuned values replacing the material's for this layer.
    pub adjusted: Option<OpSettings>,
    /// Shown instead of the colour's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// A field of a test grid, testing this operation (see `testgrid`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub test_cell: Option<Operation>,
}

/// Why a layer can't be lasered as set up.
#[derive(Debug, Clone, PartialEq)]
pub enum LayerProblem {
    NoMaterial,
    NotForMaterial(Operation),
}

impl LayerProblem {
    pub fn message(&self, material: Option<&Material>) -> String {
        match self {
            LayerProblem::NoMaterial => t!("problem-no-material"),
            LayerProblem::NotForMaterial(op) => t!(
                "problem-not-for-material",
                material = material.map(|m| m.name.clone()).unwrap_or_else(|| t!("problem-this-material")),
                operation = op.label()
            ),
        }
    }
}

impl LayerSettings {
    fn new(color: [u8; 3], op: Operation) -> Self {
        LayerSettings { color, action: Action::Do(op), adjusted: None, label: None, test_cell: None }
    }

    /// The settings this layer will be lasered with.
    pub fn resolve(&self, material: Option<&Material>) -> Result<Option<(Operation, OpSettings)>, LayerProblem> {
        let Action::Do(op) = self.action else { return Ok(None) };
        if let Some(s) = &self.adjusted {
            return Ok(Some((op, s.clone())));
        }
        let material = material.ok_or(LayerProblem::NoMaterial)?;
        let mut s = material.settings(op).cloned().ok_or(LayerProblem::NotForMaterial(op))?;
        // The reference sheet gives photo settings without a line spacing.
        if op == Operation::Photo && s.line_interval_mm <= 0.0 {
            s.line_interval_mm = DEFAULT_PHOTO_INTERVAL_MM;
        }
        Ok(Some((op, s)))
    }
}

// ---------------------------------------------------------------- design

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Design {
    pub objects: Vec<Object>,
    pub layers: Vec<LayerSettings>,
    /// New on every geometry change, for caches (not saved).
    #[serde(skip)]
    pub revision: u64,
    next_group: u32,
}

/// A revision never used before. Counting up from the last one isn't enough:
/// a change after an undo would get the number of the change undone.
pub fn next_revision() -> u64 {
    static LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    LAST.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1
}

impl Design {
    pub fn is_empty(&self) -> bool {
        self.objects.is_empty()
    }

    /// Same drawing and layer setup, ignoring the cache revision.
    pub fn same_content(&self, other: &Design) -> bool {
        self.objects == other.objects && self.layers == other.layers
    }

    pub fn bounds(&self) -> Option<Bounds> {
        self.objects.iter().map(Object::bounds).reduce(union)
    }

    pub fn selection_bounds(&self, sel: &[usize]) -> Option<Bounds> {
        sel.iter().filter_map(|&i| self.objects.get(i)).map(Object::bounds).reduce(union)
    }

    /// Call after changing objects: refreshes caches and the layer list.
    pub fn touch(&mut self) {
        self.revision = next_revision();
        for o in &self.objects {
            if !self.layers.iter().any(|l| l.color == o.color) {
                self.layers.push(LayerSettings::new(o.color, o.default_operation()));
            }
        }
        let used: Vec<[u8; 3]> = self.objects.iter().map(|o| o.color).collect();
        self.layers.retain(|l| used.contains(&l.color));
        // Images can only be engraved as photos.
        for i in 0..self.layers.len() {
            let l = &self.layers[i];
            if matches!(l.action, Action::Do(op) if op != Operation::Photo) && self.has_images(l.color) {
                self.layers[i] = LayerSettings::new(l.color, Operation::Photo);
            }
        }
    }

    /// Whether the layer has an image in it (and so is a Photo layer).
    pub fn has_images(&self, color: [u8; 3]) -> bool {
        self.objects.iter().any(|o| o.color == color && o.is_image())
    }

    pub fn add(&mut self, object: Object) -> usize {
        self.objects.push(object);
        self.touch();
        self.objects.len() - 1
    }

    /// Import an SVG as a group, its top-right corner at `top_right`.
    /// Returns the new objects' indices.
    pub fn import_svg(&mut self, path: &Path, top_right: Pt) -> Result<Vec<usize>, String> {
        let data = std::fs::read(path).map_err(|e| t!("err-could-not-read", file = path.display().to_string(), error = e.to_string()))?;
        let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        self.import_svg_data(&data, &name, top_right)
    }

    fn import_svg_data(&mut self, data: &[u8], name: &str, top_right: Pt) -> Result<Vec<usize>, String> {
        let shapes = svg_shapes(data)?;
        self.import_shapes(shapes, name, top_right).ok_or_else(|| t!("err-svg-empty"))
    }

    /// Import a DXF as a group, its top-right corner at `top_right`. Returns
    /// the new objects' indices and the entity types it left out.
    pub fn import_dxf(&mut self, path: &Path, top_right: Pt) -> Result<(Vec<usize>, Vec<(String, usize)>), String> {
        let data = std::fs::read(path).map_err(|e| t!("err-could-not-read", file = path.display().to_string(), error = e.to_string()))?;
        let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let drawing = crate::dxf::read(&data)?;
        let shapes = drawing.shapes.into_iter().map(|s| Shape { color: s.color, filled: s.filled, even_odd: s.filled, curves: s.curves }).collect();
        let new = self.import_shapes(shapes, &name, top_right).ok_or_else(|| t!("err-dxf-empty"))?;
        Ok((new, drawing.skipped))
    }

    /// Shapes as a group, with the top-right corner of them all at `top_right`.
    fn import_shapes(&mut self, shapes: Vec<Shape>, name: &str, top_right: Pt) -> Option<Vec<usize>> {
        let all: Vec<SubPath> = shapes.iter().flat_map(|s| s.curves.iter().cloned()).collect();
        let ((_, y0), (x1, _)) = bezier::bounds(&all, FLATTEN_TOLERANCE_MM)?;
        let (dx, dy) = (top_right.0 - x1, top_right.1 - y0);
        let group = self.new_group();
        let first = self.objects.len();
        for s in shapes {
            let moved = s.curves.iter().map(|c| c.map(&|(x, y)| (x + dx, y + dy))).collect();
            let (subpaths, rect) = normalise(moved);
            let mut o = Object::new(Kind::Path { subpaths, filled: s.filled, even_odd: s.even_odd }, rect, s.color);
            o.name = name.to_string();
            o.group = Some(group);
            self.objects.push(o);
        }
        self.touch();
        Some((first..self.objects.len()).collect())
    }

    /// Place an image file with its top-right corner at `top_right`, at
    /// 96 dpi but at most 10 cm on its longest side. Returns its index.
    pub fn import_image(&mut self, path: &Path, top_right: Pt, color: [u8; 3]) -> Result<usize, String> {
        let bytes = std::fs::read(path).map_err(|e| t!("err-could-not-read", file = path.display().to_string(), error = e.to_string()))?;
        let image = ImageData::new(bytes).map_err(|_| t!("err-image-unreadable", file = path.display().to_string()))?;
        let (pw, ph) = image.size().unwrap_or((1, 1));
        let (mut w, mut h) = (pw as f64 * PX_TO_MM, ph as f64 * PX_TO_MM);
        let k = (IMAGE_PLACE_MAX_MM / w.max(h)).min(1.0);
        (w, h) = (w * k, h * k);
        let mut o = Object::new(Kind::Image { image, look: ImageLook::default() }, (top_right.0 - w, top_right.1, w, h), color);
        o.name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or(o.name);
        Ok(self.add(o))
    }

    fn new_group(&mut self) -> u32 {
        self.next_group += 1;
        self.next_group
    }

    /// The object and every other member of its group.
    pub fn with_group(&self, i: usize) -> Vec<usize> {
        match self.objects[i].group {
            Some(g) => (0..self.objects.len()).filter(|&j| self.objects[j].group == Some(g)).collect(),
            None => vec![i],
        }
    }

    /// Lock or unlock objects, whole groups at a time.
    pub fn set_locked(&mut self, sel: &[usize], locked: bool) {
        let mut all: Vec<usize> = sel.iter().flat_map(|&i| self.with_group(i)).collect();
        all.sort_unstable();
        all.dedup();
        for i in all {
            self.objects[i].locked = locked;
        }
    }

    /// Everything that isn't locked, for select all.
    pub fn unlocked(&self) -> Vec<usize> {
        (0..self.objects.len()).filter(|&i| !self.objects[i].locked).collect()
    }

    /// What filling `container` with copies of `template` starts from: the
    /// shape, the piece, and everything else lying in the shape (the
    /// originals too), which stays where it is.
    pub fn fill_problem(&self, container: usize, template: &[usize], settings: &crate::nest::Settings) -> Option<crate::nest::Problem> {
        let template = fill_template(template, container, self.objects.len());
        let ((x0, y0), (x1, y1)) = self.selection_bounds(&template)?;
        let ((sx0, sy0), (sx1, sy1)) = self.objects.get(container)?.bounds();
        let obstacles = (0..self.objects.len())
            .filter(|&i| i != container)
            .filter(|&i| {
                let ((a0, b0), (a1, b1)) = self.objects[i].bounds();
                a1 >= sx0 && a0 <= sx1 && b1 >= sy0 && b0 <= sy1
            })
            .flat_map(|i| self.objects[i].outline())
            .collect();
        Some(crate::nest::Problem {
            container: self.objects[container].outline(),
            obstacles,
            piece: template.iter().flat_map(|&i| self.objects[i].outline()).collect(),
            centre: ((x0 + x1) / 2.0, (y0 + y1) / 2.0),
            settings: settings.clone(),
        })
    }

    /// Add a copy of `template` for each placement. Each copy is a group of
    /// its own when the template is several objects. Returns their indices.
    pub fn apply_fill(&mut self, container: usize, template: &[usize], placements: &[crate::nest::Placement]) -> Vec<usize> {
        let template = fill_template(template, container, self.objects.len());
        let originals: Vec<Object> = template.iter().map(|&i| self.objects[i].clone()).collect();
        let mut new = Vec::new();
        for p in placements {
            let copy = self.paste(&originals, p.offset);
            if p.angle != 0.0 {
                self.rotate(&copy, p.angle);
            }
            if copy.len() > 1 && copy.iter().any(|&i| self.objects[i].group != self.objects[copy[0]].group || self.objects[i].group.is_none()) {
                self.group(&copy);
            }
            new.extend(copy);
        }
        new
    }

    /// Fill `container` with as many copies of `template` as the quick fill
    /// finds (see `nest`). Returns the copies' indices. The app searches
    /// longer (`nest::search`) and applies the result with `apply_fill`.
    #[cfg(test)]
    pub fn fill_with(&mut self, container: usize, template: &[usize], settings: &crate::nest::Settings) -> Vec<usize> {
        let Some(problem) = self.fill_problem(container, template, settings) else { return Vec::new() };
        let placements = crate::nest::fill(&problem);
        self.apply_fill(container, template, &placements)
    }

    pub fn group(&mut self, sel: &[usize]) {
        if sel.len() < 2 {
            return;
        }
        let g = self.new_group();
        for &i in sel {
            self.objects[i].group = Some(g);
        }
    }

    pub fn ungroup(&mut self, sel: &[usize]) {
        for &i in sel {
            self.objects[i].group = None;
        }
    }

    /// Copies of the selection, offset a little; returns their indices.
    pub fn duplicate(&mut self, sel: &[usize]) -> Vec<usize> {
        let copies: Vec<Object> = sel.iter().map(|&i| self.objects[i].clone()).collect();
        self.paste(&copies, (5.0, 5.0))
    }

    /// Add copies of `objects` moved by `offset`, in new groups of their
    /// own; returns their indices.
    pub fn paste(&mut self, objects: &[Object], offset: Pt) -> Vec<usize> {
        let mut groups = std::collections::HashMap::new();
        let first = self.objects.len();
        for o in objects {
            let mut o = o.clone();
            o.x += offset.0;
            o.y += offset.1;
            // Copies can be moved, even of something locked.
            o.locked = false;
            if let Some(g) = o.group {
                let next = *groups.entry(g).or_insert_with(|| {
                    self.next_group += 1;
                    self.next_group
                });
                o.group = Some(next);
            }
            self.objects.push(o);
        }
        self.touch();
        (first..self.objects.len()).collect()
    }

    /// Move the selection to the top of the drawing order (drawn and picked
    /// last) or to the bottom; returns its new indices.
    pub fn reorder(&mut self, sel: &[usize], to_front: bool) -> Vec<usize> {
        let mut picked = Vec::new();
        let mut rest = Vec::new();
        for (i, o) in std::mem::take(&mut self.objects).into_iter().enumerate() {
            if sel.contains(&i) { picked.push(o) } else { rest.push(o) }
        }
        let n = picked.len();
        let start = if to_front { rest.len() } else { 0 };
        self.objects = if to_front { rest.into_iter().chain(picked).collect() } else { picked.into_iter().chain(rest).collect() };
        self.revision = next_revision();
        (start..start + n).collect()
    }

    /// Turn the selection by `deg` degrees (clockwise) around its centre.
    pub fn rotate(&mut self, sel: &[usize], deg: f64) {
        let Some(((x0, y0), (x1, y1))) = self.selection_bounds(sel) else { return };
        let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        let (sin, cos) = deg.to_radians().sin_cos();
        for &i in sel {
            let o = &mut self.objects[i];
            let (dx, dy) = (o.x + o.w / 2.0 - cx, o.y + o.h / 2.0 - cy);
            o.x = cx + dx * cos - dy * sin - o.w / 2.0;
            o.y = cy + dx * sin + dy * cos - o.h / 2.0;
            o.rotation = (o.rotation + deg).rem_euclid(360.0);
        }
        self.touch();
    }

    /// Mirror the selection as one picture, around its middle.
    pub fn mirror(&mut self, sel: &[usize], horizontal: bool) {
        let Some(((x0, y0), (x1, y1))) = self.selection_bounds(sel) else { return };
        for &i in sel {
            let o = &mut self.objects[i];
            if horizontal {
                o.x = x0 + x1 - o.x - o.w;
                o.flip_x = !o.flip_x;
            } else {
                o.y = y0 + y1 - o.y - o.h;
                o.flip_y = !o.flip_y;
            }
            o.rotation = (-o.rotation).rem_euclid(360.0);
        }
        self.touch();
    }

    pub fn remove(&mut self, sel: &[usize]) {
        let mut sel = sel.to_vec();
        sel.sort_unstable();
        for i in sel.into_iter().rev() {
            if i < self.objects.len() {
                self.objects.remove(i);
            }
        }
        self.touch();
    }

    pub fn translate(&mut self, sel: &[usize], (dx, dy): Pt) {
        for &i in sel {
            self.objects[i].x += dx;
            self.objects[i].y += dy;
        }
        self.revision = next_revision();
    }

    /// Scale the selection so its bounds become `to`; `originals` are the
    /// objects as they were when the resize started, `from` their bounds.
    pub fn resize(&mut self, originals: &[(usize, Object)], from: Bounds, to: Bounds) {
        let ((fx0, fy0), (fx1, fy1)) = from;
        let ((tx0, ty0), (tx1, ty1)) = to;
        let sx = (tx1 - tx0) / (fx1 - fx0).max(1e-9);
        let sy = (ty1 - ty0) / (fy1 - fy0).max(1e-9);
        for (i, o) in originals {
            let obj = &mut self.objects[*i];
            obj.x = tx0 + (o.x - fx0) * sx;
            obj.y = ty0 + (o.y - fy0) * sy;
            obj.w = (o.w * sx).max(if o.w > 0.0 { MIN_SIZE } else { 0.0 });
            obj.h = (o.h * sy).max(if o.h > 0.0 { MIN_SIZE } else { 0.0 });
            if let (Kind::Text { scale, .. }, Kind::Text { scale: old, .. }) = (&mut obj.kind, &o.kind) {
                // An empty text has no size to scale from: keep its letter size.
                let k = |new: f64, was: f64| if was > 1e-9 { new / was } else { 1.0 };
                *scale = (old.0 * k(obj.w, o.w), old.1 * k(obj.h, o.h));
            }
        }
        self.revision = next_revision();
    }

    /// Outlines of one layer in design coordinates.
    pub fn layer_paths(&self, color: [u8; 3]) -> Vec<Vec<Pt>> {
        self.objects.iter().filter(|o| o.color == color).flat_map(|o| o.outline()).collect()
    }

    /// What drives the time of a layer that follows its lines: their length
    /// in mm and how many there are.
    pub fn line_stats(&self, color: [u8; 3]) -> (f64, usize) {
        let paths = self.layer_paths(color);
        (paths.iter().map(|pl| pl.windows(2).map(|w| dist(w[0], w[1])).sum::<f64>()).sum(), paths.len())
    }

    /// A layer's outlines for filling, mapped by `f` (design mm → µm), with
    /// one fill shape per object (each with its own rule; shapes are united).
    /// Images count as their box only with `images`.
    pub fn layer_fill(&self, color: [u8; 3], images: bool, f: impl Fn(Pt) -> (i32, i32)) -> (Vec<Vec<(i32, i32)>>, Vec<FillShape>) {
        let mut polys = Vec::new();
        let mut shapes = Vec::new();
        for o in self.objects.iter().filter(|o| o.color == color && (images || !o.is_image())) {
            let outline: Vec<Vec<(i32, i32)>> = o.outline().into_iter().map(|pl| pl.into_iter().map(&f).collect()).collect();
            shapes.push(FillShape { len: outline.len(), rule: o.fill_rule() });
            polys.extend(outline);
        }
        (polys, shapes)
    }

    /// A layer's outlines in design µm, for filling.
    pub fn layer_fill_um(&self, color: [u8; 3], images: bool) -> (Vec<Vec<(i32, i32)>>, Vec<FillShape>) {
        let um = |v: f64| (v * 1000.0).round() as i32;
        self.layer_fill(color, images, |(x, y)| (um(x), um(y)))
    }

    /// A Photo layer as dots `interval_mm` apart on the box around it, black
    /// or white, row by row from the top: images dithered or cut at mid-grey
    /// (as their look says), other shapes in the layer solid. Returns the
    /// grid's top-left corner, its column count and the dots.
    pub fn layer_dots(&self, color: [u8; 3], interval_mm: f32) -> Result<(Pt, usize, Vec<bool>), String> {
        let step = interval_mm.max(0.01) as f64;
        let objects: Vec<&Object> = self.objects.iter().filter(|o| o.color == color).collect();
        let Some(((x0, y0), (x1, y1))) = objects.iter().map(|o| o.bounds()).reduce(union) else {
            return Ok(((0.0, 0.0), 0, Vec::new()));
        };
        let cols = ((x1 - x0) / step).ceil().max(1.0) as usize;
        let rows = ((y1 - y0) / step).ceil().max(1.0) as usize;
        if cols.saturating_mul(rows) > raster::MAX_DOTS {
            return Err(t!("err-photo-too-large"));
        }
        let mut ink = vec![0.0f32; cols * rows];
        let mut diffuse = vec![false; cols * rows];
        let centre = |c: usize, r: usize| (x0 + (c as f64 + 0.5) * step, y0 + (r as f64 + 0.5) * step);
        let cell = |x: f64, y: f64| (((x - x0) / step).floor().max(0.0) as usize, ((y - y0) / step).floor().max(0.0) as usize);
        // In drawing order: what's on top wins where objects overlap.
        for o in objects {
            let ((ox0, oy0), (ox1, oy1)) = o.bounds();
            let (c0, r0) = cell(ox0, oy0);
            let (c1, r1) = cell(ox1, oy1);
            let (c1, r1) = ((c1 + 1).min(cols), (r1 + 1).min(rows));
            match &o.kind {
                Kind::Image { image, look } => {
                    let pw = (o.w / step).ceil().max(1.0) as u32;
                    let ph = (o.h / step).ceil().max(1.0) as u32;
                    let Some(px) = image.resized(pw, ph) else { continue };
                    for r in r0..r1 {
                        for c in c0..c1 {
                            let (lx, ly) = o.to_local(centre(c, r));
                            let (u, v) = (lx / o.w, ly / o.h);
                            if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
                                continue;
                            }
                            let luma = px.get_pixel((u * pw as f64) as u32, (v * ph as f64) as u32)[0];
                            ink[r * cols + c] = look.ink(luma);
                            diffuse[r * cols + c] = look.mode == ImageMode::Dither;
                        }
                    }
                }
                _ => {
                    let um = |v: f64| (v * 1000.0).round() as i32;
                    let outline: Vec<Vec<(i32, i32)>> = o.outline().into_iter().map(|pl| pl.into_iter().map(|(x, y)| (um(x), um(y))).collect()).collect();
                    let shape = [FillShape { len: outline.len(), rule: o.fill_rule() }];
                    for r in r0..r1 {
                        let y = centre(0, r).1 * 1000.0;
                        for (a, b) in ruida::fill::spans_shapes(&outline, &shape, y) {
                            for c in c0..c1 {
                                let x = centre(c, r).0 * 1000.0;
                                if x >= a as f64 && x < b as f64 {
                                    ink[r * cols + c] = 1.0;
                                    diffuse[r * cols + c] = false;
                                }
                            }
                        }
                    }
                }
            }
        }
        Ok(((x0, y0), cols, raster::dither(ink, &diffuse, cols)))
    }

    /// A Photo layer's burn spans as two-point paths, mapped by `f` (design
    /// mm → µm); see [`Self::layer_dots`].
    pub fn layer_spans(&self, color: [u8; 3], interval_mm: f32, f: impl Fn(Pt) -> (i32, i32)) -> Result<Vec<Vec<(i32, i32)>>, String> {
        let ((x0, y0), cols, dots) = self.layer_dots(color, interval_mm)?;
        let step = interval_mm.max(0.01) as f64;
        let mut spans = Vec::new();
        for (r, row) in dots.chunks(cols.max(1)).enumerate() {
            let y = y0 + (r as f64 + 0.5) * step;
            for (a, b) in raster::runs(row) {
                spans.push(vec![f((x0 + a as f64 * step, y)), f((x0 + b as f64 * step, y))]);
            }
        }
        Ok(spans)
    }

    /// Engraving geometry that drives the time: total width of all scan
    /// lines (from first to last span, gaps included) in mm, and line count.
    /// Images count as their whole box (white rows are skipped in the job,
    /// so photos with white borders take a little less).
    pub fn engrave_stats(&self, color: [u8; 3], interval_mm: f32) -> (f64, usize) {
        let interval = (interval_mm * 1000.0).round().max(1.0) as i32;
        let (polys, shapes) = self.layer_fill_um(color, true);
        let lines = ruida::fill::scan_shapes(&polys, &shapes, interval);
        let extent: f64 = lines
            .iter()
            .map(|l| {
                let xs = l.spans.iter().flat_map(|&(a, b)| [a, b]);
                let (lo, hi) = xs.fold((i32::MAX, i32::MIN), |(lo, hi), x| (lo.min(x), hi.max(x)));
                (hi - lo) as f64 / 1000.0
            })
            .sum();
        (extent, lines.len())
    }

    #[cfg(test)]
    /// Expected time for one layer with these settings, in seconds.
    ///
    /// Calibrated on our machine: engraving goes over the full width of every
    /// line (gaps included) and needs about 0.12 s to turn around per line;
    /// each cut path takes about 0.2 s extra to start and stop.
    pub fn layer_time_s(&self, color: [u8; 3], op: Operation, s: &OpSettings) -> f64 {
        let one_pass = match op {
            Operation::Engrave | Operation::Photo => {
                let (extent, lines) = self.engrave_stats(color, s.line_interval_mm);
                Self::engrave_time_s(extent, lines, s.speed)
            }
            Operation::Cut | Operation::Mark => {
                let (length, paths) = self.line_stats(color);
                Self::line_time_s(length, paths, s.speed)
            }
        };
        one_pass * s.passes as f64
    }

    /// Time to follow lines, from [`Self::line_stats`].
    pub fn line_time_s(length_mm: f64, paths: usize, speed: f64) -> f64 {
        length_mm / speed + paths as f64 * PATH_START_S
    }

    /// Engraving time from [`Self::engrave_stats`] (split out so callers can cache the stats).
    pub fn engrave_time_s(extent_mm: f64, lines: usize, speed: f64) -> f64 {
        extent_mm / speed + lines as f64 * LINE_TURN_S
    }

    /// Every layer's problem, if any; empty means the job can be made.
    pub fn problems(&self, material: Option<&Material>) -> Vec<(usize, LayerProblem)> {
        self.layers.iter().enumerate().filter_map(|(i, l)| l.resolve(material).err().map(|e| (i, e))).collect()
    }

    /// Convert to job layers in controller µm, relative to the head, which
    /// sits at `anchor` on the box around all objects.
    /// `origin_right`: the machine's X axis counts from the right.
    ///
    /// Burn order: engraving first, then marking, then cutting (a part that
    /// is already cut free can shift); within a layer, holes before the
    /// shape around them and otherwise the nearest path next (see `paths`).
    pub fn to_job(&self, material: Option<&Material>, origin_right: bool, anchor: Anchor) -> Result<Vec<JobLayer>, String> {
        let (ax, ay) = anchor.point(self.bounds().ok_or_else(|| t!("err-design-empty"))?);
        let um = |v: f64| (v * 1000.0).round() as i32;
        let to_ctrl = |(x, y): Pt| {
            let cx = if origin_right { ax - x } else { x - ax };
            (um(cx), um(y - ay))
        };
        let mut layers = Vec::new();
        for l in &self.layers {
            match l.resolve(material) {
                Ok(Some((op, s))) => layers.push((l, op, s)),
                Ok(None) => {}
                Err(e) => return Err(e.message(material)),
            }
        }
        if layers.is_empty() {
            return Err(t!("err-all-skipped"));
        }
        layers.sort_by_key(|(_, op, _)| match op {
            Operation::Engrave | Operation::Photo => 0,
            Operation::Mark => 1,
            Operation::Cut => 2,
        });
        // Parts and holes follow from all that is cut, across layers.
        let nesting = layers.iter().any(|(_, op, s)| *op == Operation::Cut && s.kerf_mm > 0.0).then(|| kerf::Nesting::new(layers.iter().filter(|(_, op, _)| *op == Operation::Cut).flat_map(|(l, _, _)| self.layer_paths(l.color))));
        // Each layer's paths are ordered from where the previous one ended
        // (the head, for the first), innermost shapes first.
        let mut pos = (0, 0);
        layers
            .into_iter()
            .map(|(l, op, s)| {
                // Engraving is filled line by line: the outline order doesn't matter.
                let (paths, shapes) = if op == Operation::Engrave {
                    self.layer_fill(l.color, false, to_ctrl)
                } else if op == Operation::Photo {
                    (self.layer_spans(l.color, s.line_interval_mm, to_ctrl)?, Vec::new())
                } else {
                    let mut outlines = self.layer_paths(l.color);
                    if let (Operation::Cut, true, Some(nesting)) = (op, s.kerf_mm > 0.0, &nesting) {
                        outlines = kerf::compensate(outlines, s.kerf_mm as f64, nesting);
                    }
                    let paths: Vec<Vec<(i32, i32)>> = outlines.into_iter().map(|pl| pl.into_iter().map(to_ctrl).collect()).collect();
                    let ordered = paths::order(paths, pos);
                    if let Some(&last) = ordered.last().and_then(|p| p.last()) {
                        pos = last;
                    }
                    (ordered, Vec::new())
                };
                let interval = (s.line_interval_mm * 1000.0).round() as i32;
                Ok(JobLayer {
                kind: match op {
                    Operation::Engrave => LayerKind::Engrave { interval },
                    Operation::Photo => LayerKind::Raster { interval },
                    _ => LayerKind::Cut,
                },
                color: l.color,
                speed: s.speed,
                min_power: s.min_power,
                max_power: s.max_power,
                passes: s.passes,
                air_assist: s.air_assist,
                paths,
                shapes,
            })})
            .collect()
    }
}

impl Design {
    /// A job that moves the head once around the box of the whole design
    /// with the laser off ("Frame"), so you can check where it will go.
    pub fn frame_job(&self, origin_right: bool, anchor: Anchor) -> Result<Vec<JobLayer>, String> {
        let b @ ((x0, y0), (x1, y1)) = self.bounds().ok_or_else(|| t!("err-design-empty"))?;
        let (ax, ay) = anchor.point(b);
        let um = |v: f64| (v * 1000.0).round() as i32;
        let to_ctrl = |(x, y): Pt| (um(if origin_right { ax - x } else { x - ax }), um(y - ay));
        let rect = vec![to_ctrl((x0, y0)), to_ctrl((x1, y0)), to_ctrl((x1, y1)), to_ctrl((x0, y1)), to_ctrl((x0, y0))];
        Ok(vec![JobLayer {
            kind: LayerKind::Cut,
            color: [0, 0, 0],
            speed: FRAME_SPEED,
            min_power: 0.0,
            max_power: 0.0,
            passes: 1,
            air_assist: false,
            // Start at the corner nearest the head.
            paths: paths::order(vec![rect], (0, 0)),
            shapes: Vec::new(),
        }])
    }

    /// Expected time of [`Self::frame_job`] in seconds.
    pub fn frame_time_s(&self) -> f64 {
        self.bounds().map(|((x0, y0), (x1, y1))| 2.0 * ((x1 - x0) + (y1 - y0)) / FRAME_SPEED + 1.0).unwrap_or(0.0)
    }
}

/// Undo / redo by whole-design snapshots (designs are small).
#[derive(Default)]
pub struct History {
    undo: Vec<Design>,
    redo: Vec<Design>,
}

impl History {
    const LIMIT: usize = 100;

    /// Remember `design` as it is now, before a change.
    pub fn checkpoint(&mut self, design: &Design) {
        self.redo.clear();
        if self.undo.last().is_some_and(|d| d.same_content(design)) {
            return;
        }
        self.undo.push(design.clone());
        if self.undo.len() > Self::LIMIT {
            self.undo.remove(0);
        }
    }

    pub fn undo(&mut self, design: &mut Design) -> bool {
        let Some(prev) = self.undo.pop() else { return false };
        self.redo.push(std::mem::replace(design, prev));
        design.revision = next_revision();
        true
    }

    pub fn redo(&mut self, design: &mut Design) -> bool {
        let Some(next) = self.redo.pop() else { return false };
        self.undo.push(std::mem::replace(design, next));
        design.revision = next_revision();
        true
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
}

fn dist(a: Pt, b: Pt) -> f64 {
    (b.0 - a.0).hypot(b.1 - a.1)
}

// ---------------------------------------------------------------- SVG and text

struct Shape {
    color: [u8; 3],
    /// Any path of this colour has a fill (suggests engraving).
    filled: bool,
    /// A filled path asked for the even-odd rule.
    even_odd: bool,
    /// In mm.
    curves: Vec<SubPath>,
}

fn svg_shapes(data: &[u8]) -> Result<Vec<Shape>, String> {
    let tree = usvg::Tree::from_data(data, &fonts::svg_options()).map_err(|e| t!("err-svg-unreadable", error = e.to_string()))?;
    let mut shapes: Vec<Shape> = Vec::new();
    collect(tree.root(), &mut shapes);
    shapes.retain(|s| !s.curves.is_empty());
    if shapes.is_empty() {
        return Err(t!("err-svg-empty"));
    }
    Ok(shapes)
}

fn collect(group: &usvg::Group, shapes: &mut Vec<Shape>) {
    for node in group.children() {
        match node {
            usvg::Node::Group(g) => collect(g, shapes),
            usvg::Node::Text(t) => collect(t.flattened(), shapes),
            usvg::Node::Path(p) => {
                let color = path_color(p);
                let filled = p.fill().is_some();
                let even_odd = p.fill().is_some_and(|f| f.rule() == usvg::FillRule::EvenOdd);
                let ts = p.abs_transform().post_scale(PX_TO_MM as f32, PX_TO_MM as f32);
                let curves = bezier::from_usvg(p.data(), ts);
                match shapes.iter_mut().find(|s| s.color == color) {
                    Some(s) => {
                        s.curves.extend(curves);
                        s.filled |= filled;
                        s.even_odd |= even_odd;
                    }
                    None => shapes.push(Shape { color, filled, even_odd, curves }),
                }
            }
            usvg::Node::Image(_) => {}
        }
    }
}

/// Layer colour: the stroke colour, else the fill colour, else black.
fn path_color(p: &usvg::Path) -> [u8; 3] {
    let paint = p.stroke().map(|s| s.paint()).or_else(|| p.fill().map(|f| f.paint()));
    match paint {
        Some(usvg::Paint::Color(c)) => [c.red, c.green, c.blue],
        _ => [0, 0, 0],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::materials::reference_materials;

    /// A tag: cut outline, cut hanging hole, filled (engraved) bar.
    const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="50mm" height="20mm" viewBox="0 0 50 20">
        <rect x="0" y="0" width="50" height="20" fill="none" stroke="#000000"/>
        <circle cx="5" cy="10" r="2" fill="none" stroke="#000000"/>
        <rect x="15" y="8" width="30" height="4" fill="#ff0000"/>
    </svg>"##;

    fn design() -> Design {
        let mut d = Design::default();
        d.import_svg_data(SVG.as_bytes(), "tag", (100.0, 10.0)).unwrap();
        d
    }

    fn plywood() -> Material {
        reference_materials().into_iter().find(|m| m.name == "Pappelsperrholz 4 mm").unwrap()
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.01
    }

    #[test]
    fn svg_import_is_mm_grouped_and_placed() {
        let d = design();
        assert_eq!(d.objects.len(), 2, "one object per colour");
        let ((x0, y0), (x1, y1)) = d.bounds().unwrap();
        assert!(close(x1, 100.0) && close(y0, 10.0), "top-right at the requested point");
        assert!(close(x1 - x0, 50.0) && close(y1 - y0, 20.0));
        assert_eq!(d.with_group(0), vec![0, 1]);
    }

    #[test]
    fn default_actions_from_fill() {
        let d = design();
        let actions: Vec<_> = d.layers.iter().map(|l| (l.color, l.action)).collect();
        assert_eq!(actions, vec![([0, 0, 0], Action::Do(Operation::Cut)), ([255, 0, 0], Action::Do(Operation::Engrave))]);
    }

    #[test]
    fn shapes_have_exact_geometry() {
        let rect = Object::new(Kind::Rect { radius: 0.0 }, (10.0, 20.0, 30.0, 15.0), [0, 0, 0]);
        let pl = &rect.outline()[0];
        assert_eq!(pl.first(), pl.last(), "closed");
        let len: f64 = pl.windows(2).map(|w| dist(w[0], w[1])).sum();
        assert!(close(len, 90.0));

        let circle = Object::new(Kind::Ellipse, (0.0, 0.0, 20.0, 20.0), [0, 0, 0]);
        let len: f64 = circle.outline()[0].windows(2).map(|w| dist(w[0], w[1])).sum();
        assert!((len - std::f64::consts::PI * 20.0).abs() < 0.05, "{len}");

        let hex = Object::new(Kind::Polygon { sides: 6 }, (0.0, 0.0, 20.0, 20.0), [0, 0, 0]);
        assert_eq!(hex.outline()[0].len(), 7);

        let mut r = rect.clone();
        r.rotation = 90.0;
        let ((x0, y0), (x1, y1)) = r.bounds();
        assert!(close(x1 - x0, 15.0) && close(y1 - y0, 30.0), "rotated box swaps size");
    }

    #[test]
    fn text_renders_to_outlines() {
        let style = TextStyle { bold: true, ..TextStyle::default() };
        let t = Object::text("FOKUS", style, (0.0, 20.0), 10.0, [0, 0, 0]).unwrap();
        // Capitals are about 0.73 em high in Inter, sitting on the baseline.
        assert!(t.h > 6.5 && t.h < 8.0, "{}", t.h);
        // Round letters (O, S) dip slightly below the baseline.
        assert!((t.y + t.h - 20.0).abs() < 0.2, "{}", t.y + t.h);
        assert!(t.w > 25.0 && t.w < 60.0, "{}", t.w);
        assert!(t.outline().len() >= 5, "at least one outline per letter");
    }

    #[test]
    fn editing_text_keeps_its_start_and_size() {
        let mut t = Object::text("Hi", TextStyle::default(), (10.0, 20.0), 10.0, [0, 0, 0]).unwrap();
        t.rotation = 30.0;
        let start = t.to_world((-match t.kind { Kind::Text { ink, scale, .. } => ink.x0 * scale.0, _ => 0.0 }, 0.0));
        t.set_text("Hi there", TextStyle::default()).unwrap();
        let after = t.to_world((-match t.kind { Kind::Text { ink, scale, .. } => ink.x0 * scale.0, _ => 0.0 }, 0.0));
        assert!(close(start.0, after.0) && close(start.1, after.1), "{start:?} {after:?}");
        assert!(t.w > 30.0);
        t.set_text("", TextStyle::default()).unwrap();
        assert_eq!(t.outline().len(), 0);
        t.set_text("Hi", TextStyle::default()).unwrap();
        assert!(t.w > 5.0, "size survives empty text");
    }

    #[test]
    fn resizing_empty_text_keeps_its_letter_size() {
        let mut d = Design::default();
        d.add(Object::text("", TextStyle::default(), (10.0, 20.0), 12.0, [0, 0, 0]).unwrap());
        let o = d.objects[0].clone();
        let from = o.bounds();
        d.resize(&[(0, o)], from, (from.0, (from.0.0 + 0.1, from.0.1 + 0.1)));
        d.objects[0].set_text("Hi", TextStyle::default()).unwrap();
        assert!(d.objects[0].h > 7.0, "{}", d.objects[0].h);
    }

    #[test]
    fn overlapping_letter_parts_engrave_solid() {
        // Inter draws the bar of "t" over its stem: no gap where they cross.
        let mut d = Design::default();
        d.add(Object::text("t", TextStyle::default(), (0.0, 20.0), 20.0, [255, 0, 0]).unwrap());
        let (polys, shapes) = d.layer_fill_um([255, 0, 0], true);
        let ((x0, y0), (x1, y1)) = d.objects[0].bounds();
        // Across the crossbar, a little above the middle of the letter.
        let mut found_bar = false;
        for k in 1..40 {
            let y = (y0 + (y1 - y0) * k as f64 / 40.0) * 1000.0;
            let spans = ruida::fill::spans_shapes(&polys, &shapes, y);
            if spans.len() == 1 && (spans[0].1 - spans[0].0) as f64 > (x1 - x0) * 1000.0 * 0.8 {
                found_bar = true;
            }
            let even_odd = ruida::fill::spans_at(&polys, y);
            assert!(spans.len() <= even_odd.len().max(1));
        }
        assert!(found_bar, "the crossbar is one solid span");
    }

    #[test]
    fn shapes_become_editable_paths() {
        let mut r = Object::new(Kind::Rect { radius: 0.0 }, (10.0, 10.0, 20.0, 10.0), [0, 0, 0]);
        r.rotation = 90.0;
        let before = r.bounds();
        r.make_path();
        assert!(matches!(r.kind, Kind::Path { .. }));
        assert_eq!(r.rotation, 0.0);
        let after = r.bounds();
        assert!(close(before.0.0, after.0.0) && close(before.1.1, after.1.1));
        let mut curves = r.path_curves().unwrap();
        for n in &mut curves[0].nodes {
            n.p.0 -= 5.0;
        }
        r.set_path_curves(curves);
        assert!(close(r.bounds().0.0, before.0.0 - 5.0));
    }

    #[test]
    fn resize_group_and_undo() {
        let mut d = design();
        let mut history = History::default();
        let sel = d.with_group(0);
        let from = d.selection_bounds(&sel).unwrap();
        let originals: Vec<(usize, Object)> = sel.iter().map(|&i| (i, d.objects[i].clone())).collect();
        history.checkpoint(&d);
        // Double the size, keeping the top-left corner.
        let to = (from.0, (from.0.0 + 100.0, from.0.1 + 40.0));
        d.resize(&originals, from, to);
        let b = d.bounds().unwrap();
        assert!(close(b.1.0 - b.0.0, 100.0) && close(b.1.1 - b.0.1, 40.0));
        assert!(history.undo(&mut d));
        assert!(close(d.bounds().unwrap().1.0 - d.bounds().unwrap().0.0, 50.0));
        assert!(history.redo(&mut d));
    }

    #[test]
    fn reorder_and_rotate() {
        let mut d = design();
        let n = d.objects.len();
        let moved = d.reorder(&[0], true);
        assert_eq!(moved, vec![n - 1]);
        let back = d.reorder(&[n - 1], false);
        assert_eq!(back, vec![0]);
        let before = d.selection_bounds(&[0]).unwrap();
        d.rotate(&[0], 90.0);
        let after = d.selection_bounds(&[0]).unwrap();
        assert!(close(after.1.0 - after.0.0, before.1.1 - before.0.1));
    }

    #[test]
    fn duplicate_gets_its_own_group() {
        let mut d = design();
        let copies = d.duplicate(&[0, 1]);
        assert_eq!(copies, vec![2, 3]);
        assert_ne!(d.objects[2].group, d.objects[0].group);
        assert_eq!(d.with_group(2), vec![2, 3]);
    }

    #[test]
    fn colour_change_updates_layers() {
        let mut d = design();
        d.objects[1].color = [0, 0, 255];
        d.touch();
        let colors: Vec<_> = d.layers.iter().map(|l| l.color).collect();
        assert_eq!(colors, vec![[0, 0, 0], [0, 0, 255]]);
    }

    #[test]
    fn one_material_gives_each_operation_its_settings() {
        let job = design().to_job(Some(&plywood()), true, Anchor::TOP_RIGHT).unwrap();
        assert_eq!(job[0].kind, LayerKind::Engrave { interval: 150 });
        assert_eq!((job[0].speed, job[0].max_power), (300.0, 30.0));
        assert_eq!(job[1].kind, LayerKind::Cut);
        assert_eq!((job[1].speed, job[1].max_power), (25.0, 100.0));
        assert!(job[1].paths[0].len() > 5, "the hole is cut before the outline");
    }

    #[test]
    fn missing_operation_and_material_are_reported() {
        let d = design();
        assert_eq!(d.problems(None).len(), 2);
        let paper = reference_materials().into_iter().find(|m| m.name == "Papier").unwrap();
        assert_eq!(d.problems(Some(&paper)), vec![(1, LayerProblem::NotForMaterial(Operation::Engrave))]);
        assert!(d.to_job(Some(&paper), true, Anchor::TOP_RIGHT).is_err());
    }

    #[test]
    fn job_is_relative_to_top_right_corner() {
        let job = design().to_job(Some(&plywood()), true, Anchor::TOP_RIGHT).unwrap();
        let pts: Vec<_> = job.iter().flat_map(|l| l.paths.iter().flatten()).copied().collect();
        assert_eq!(pts.iter().map(|p| p.0).min(), Some(0));
        assert_eq!(pts.iter().map(|p| p.1).min(), Some(0));
        // The hole is near the left edge, so far from the head (large controller X).
        assert!(job[1].paths[0].iter().all(|p| p.0 >= 42_900), "{:?}", &job[1].paths[0][..3]);
    }

    #[test]
    fn anchor_moves_the_job_origin() {
        let d = design();
        let centre = Anchor { h: 0, v: 0 };
        let job = d.to_job(Some(&plywood()), true, centre).unwrap();
        let pts: Vec<_> = job.iter().flat_map(|l| l.paths.iter().flatten()).copied().collect();
        let (xmin, xmax) = (pts.iter().map(|p| p.0).min().unwrap(), pts.iter().map(|p| p.0).max().unwrap());
        let (ymin, ymax) = (pts.iter().map(|p| p.1).min().unwrap(), pts.iter().map(|p| p.1).max().unwrap());
        // The 50 x 20 mm tag centred on the head.
        assert!((xmin + 25_000).abs() <= 1 && (xmax - 25_000).abs() <= 1, "{xmin}..{xmax}");
        assert!((ymin + 10_000).abs() <= 1 && (ymax - 10_000).abs() <= 1, "{ymin}..{ymax}");
        assert_eq!(Anchor { h: -1, v: 1 }.label(), "bottom-left corner");
    }

    #[test]
    fn time_estimate_matches_the_live_tag_job() {
        // examples/tag.svg on "Pappelsperrholz 4 mm" took about 42 s on the
        // machine (46 s minus a 4 s pause).
        let mut d = Design::default();
        d.import_svg(std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/tag.svg")), (100.0, 10.0)).unwrap();
        let ply = plywood();
        let t: f64 = d.layers.iter().map(|l| {
            let (op, s) = l.resolve(Some(&ply)).unwrap().unwrap();
            d.layer_time_s(l.color, op, &s)
        }).sum();
        assert!((t - 42.0).abs() < 4.0, "estimate {t:.1} s");
    }

    #[test]
    fn frame_traces_the_design_box_with_the_laser_off() {
        let d = design();
        let frame = d.frame_job(true, Anchor::TOP_RIGHT).unwrap();
        assert_eq!(frame.len(), 1);
        assert_eq!((frame[0].min_power, frame[0].max_power, frame[0].air_assist), (0.0, 0.0, false));
        let pts = &frame[0].paths[0];
        assert_eq!(pts.len(), 5);
        assert_eq!(pts.first(), pts.last());
        assert_eq!(pts[0], (0, 0), "starts at the head (the top-right corner)");
        let job = d.to_job(Some(&plywood()), true, Anchor::TOP_RIGHT).unwrap();
        let bounds = |ps: &mut dyn Iterator<Item = (i32, i32)>| ps.fold((i32::MAX, i32::MAX, i32::MIN, i32::MIN), |b, p| (b.0.min(p.0), b.1.min(p.1), b.2.max(p.0), b.3.max(p.1)));
        let frame_box = bounds(&mut pts.iter().copied());
        let job_box = bounds(&mut job.iter().flat_map(|l| l.paths.iter().flatten().copied()));
        assert_eq!(frame_box, job_box, "the frame is exactly the job's box");
    }

    /// A 2 × 1 mm image at (10, 10): black on the left half, white on the right.
    fn half_black() -> Object {
        let png = raster::png(2, 1, |x, _| if x == 0 { image::Rgba([0, 0, 0, 255]) } else { image::Rgba([255, 255, 255, 255]) });
        Object::new(Kind::Image { image: ImageData::new(png).unwrap(), look: ImageLook { mode: ImageMode::Threshold, ..ImageLook::default() } }, (10.0, 10.0, 2.0, 1.0), [47, 158, 68])
    }

    #[test]
    fn image_layers_are_photo_layers() {
        let mut d = design();
        let i = d.add(half_black());
        let photo = d.layers.iter().find(|l| l.color == [47, 158, 68]).unwrap();
        assert_eq!(photo.action, Action::Do(Operation::Photo));
        // An image moved onto a cut layer turns that layer into a Photo layer.
        d.objects[i].color = [0, 0, 0];
        d.touch();
        assert_eq!(d.layers.iter().find(|l| l.color == [0, 0, 0]).unwrap().action, Action::Do(Operation::Photo));
        // Skipping stays allowed.
        d.layers.iter_mut().find(|l| l.color == [0, 0, 0]).unwrap().action = Action::Skip;
        d.touch();
        assert_eq!(d.layers.iter().find(|l| l.color == [0, 0, 0]).unwrap().action, Action::Skip);
    }

    #[test]
    fn photo_settings_without_spacing_get_the_default() {
        let mut d = Design::default();
        d.add(half_black());
        let (op, s) = d.layers[0].resolve(Some(&plywood())).unwrap().unwrap();
        assert_eq!((op, s.line_interval_mm), (Operation::Photo, DEFAULT_PHOTO_INTERVAL_MM));
    }

    #[test]
    fn photo_layer_becomes_raster_spans() {
        let mut d = Design::default();
        d.add(half_black());
        let job = d.to_job(Some(&plywood()), true, Anchor::TOP_RIGHT).unwrap();
        assert_eq!(job[0].kind, LayerKind::Raster { interval: 100 });
        // 10 rows of 0.1 mm; on each, the black left millimetre. The machine's
        // X counts from the right, so that is 1–2 mm from the head.
        assert_eq!(job[0].paths.len(), 10);
        for span in &job[0].paths {
            let xs = (span[0].0.min(span[1].0), span[0].0.max(span[1].0));
            assert_eq!(xs, (1_000, 2_000), "{span:?}");
            assert_eq!(span[0].1, span[1].1);
        }
        let ys: Vec<i32> = job[0].paths.iter().map(|s| s[0].1).collect();
        assert_eq!(ys, (0..10).map(|r| 50 + r * 100).collect::<Vec<_>>());
        // The estimate counts the image's whole box: 10 lines of 2 mm.
        let (op, s) = d.layers[0].resolve(Some(&plywood())).unwrap().unwrap();
        let expected = Design::engrave_time_s(20.0, 10, s.speed);
        assert!((d.layer_time_s([47, 158, 68], op, &s) - expected).abs() < 1e-9);
    }

    #[test]
    fn mirrored_images_burn_mirrored() {
        let mut d = Design::default();
        let mut o = half_black();
        o.flip_x = true;
        d.add(o);
        let job = d.to_job(Some(&plywood()), true, Anchor::TOP_RIGHT).unwrap();
        assert!(job[0].paths.iter().all(|s| s[0].0.min(s[1].0) == 0 && s[0].0.max(s[1].0) == 1_000));
    }

    #[test]
    fn shapes_in_a_photo_layer_burn_solid_and_grey_dithers() {
        let mut d = Design::default();
        let grey = raster::png(10, 10, |_, _| image::Rgba([191, 191, 191, 255]));
        d.add(Object::new(Kind::Image { image: ImageData::new(grey).unwrap(), look: ImageLook::default() }, (0.0, 0.0, 10.0, 10.0), [47, 158, 68]));
        d.add(Object::new(Kind::Rect { radius: 0.0 }, (20.0, 0.0, 10.0, 10.0), [47, 158, 68]));
        let ((x0, _), cols, dots) = d.layer_dots([47, 158, 68], 0.1).unwrap();
        assert_eq!((x0, cols), (0.0, 300));
        let share = |c0: usize, c1: usize| {
            let n = dots.chunks(cols).map(|row| row[c0..c1].iter().filter(|&&v| v).count()).sum::<usize>();
            n as f64 / ((c1 - c0) * dots.len() / cols) as f64
        };
        // 75 % grey: about a quarter of the dots burn; the rectangle fully, the gap not at all.
        assert!((share(0, 100) - 0.25).abs() < 0.03, "{}", share(0, 100));
        assert_eq!(share(100, 200), 0.0);
        assert_eq!(share(200, 300), 1.0);
    }

    #[test]
    fn photo_job_decodes() {
        let mut d = design();
        d.add(half_black());
        let job = d.to_job(Some(&plywood()), true, Anchor::TOP_RIGHT).unwrap();
        let plain = ruida::writer::write_plain(&job).unwrap();
        let tp = ruida::job::Toolpath::from_records(&ruida::command::parse(&plain));
        assert_eq!(tp.unknown_commands, 0);
        // Engrave, photo, cut: the photo burns 10 lines of 1 mm.
        assert_eq!(tp.layers.len(), 3);
        assert!((tp.layers[&1].cut_mm - 10.0).abs() < 1e-6, "{}", tp.layers[&1].cut_mm);
    }

    #[test]
    fn kerf_only_moves_cuts_and_keeps_holes_cut_first() {
        let mut d = Design::default();
        d.add(Object::new(Kind::Rect { radius: 0.0 }, (0.0, 0.0, 20.0, 20.0), [0, 0, 0]));
        d.add(Object::new(Kind::Ellipse, (5.0, 5.0, 10.0, 10.0), [0, 0, 0]));
        d.add(Object::new(Kind::Rect { radius: 0.0 }, (0.0, 30.0, 20.0, 20.0), [224, 49, 49]));
        d.layers[1].action = Action::Do(Operation::Mark);
        let mut m = plywood();
        m.cut.as_mut().unwrap().kerf_mm = 0.2;
        m.mark = m.cut.clone();
        let job = d.to_job(Some(&m), true, Anchor::TOP_RIGHT).unwrap();
        let width = |p: &Vec<(i32, i32)>| p.iter().map(|q| q.0).max().unwrap() - p.iter().map(|q| q.0).min().unwrap();
        // The mark stays on the line, whatever its settings say.
        assert_eq!(width(&job[0].paths[0]), 20_000);
        // Hole first and smaller, then the part, larger.
        assert!((width(&job[1].paths[0]) - 9_800).abs() < 10, "{}", width(&job[1].paths[0]));
        assert!((width(&job[1].paths[1]) - 20_200).abs() < 10, "{}", width(&job[1].paths[1]));
        // No kerf set: exactly as drawn.
        m.cut.as_mut().unwrap().kerf_mm = 0.0;
        let plain = d.to_job(Some(&m), true, Anchor::TOP_RIGHT).unwrap();
        assert_eq!(width(&plain[1].paths[1]), 20_000);
        // It still makes a job the controller can read.
        let tp = ruida::job::Toolpath::from_records(&ruida::command::parse(&ruida::writer::write_plain(&job).unwrap()));
        assert_eq!(tp.unknown_commands, 0);
    }

    #[test]
    fn filling_places_copies_inside_and_keeps_the_original() {
        let mut d = Design::default();
        let board = d.add(Object::new(Kind::Rect { radius: 0.0 }, (0.0, 0.0, 100.0, 50.0), [0, 0, 0]));
        d.set_locked(&[board], true);
        // A 10 mm square in the board's corner, and a label next to it as part of the piece.
        let sq = d.add(Object::new(Kind::Rect { radius: 0.0 }, (0.0, 0.0, 10.0, 10.0), [224, 49, 49]));
        let settings = crate::nest::Settings { spacing: 0.0, rotate: false, max: None };
        let new = d.fill_with(board, &[sq], &settings);
        // 50 places, one taken by the original.
        assert_eq!(new.len(), 49);
        for &i in &new {
            let ((x0, y0), (x1, y1)) = d.objects[i].bounds();
            assert!(x0 >= -1e-9 && y0 >= -1e-9 && x1 <= 100.0 + 1e-9 && y1 <= 50.0 + 1e-9);
            assert!(!d.objects[i].locked);
            assert!(!(x0.abs() < 1e-9 && y0.abs() < 1e-9), "not on top of the original");
        }
        assert!(d.objects[board].locked && d.objects[sq].x == 0.0);
    }

    #[test]
    fn turned_copies_and_several_objects_become_groups() {
        let mut d = Design::default();
        let board = d.add(Object::new(Kind::Rect { radius: 0.0 }, (0.0, 0.0, 12.0, 70.0), [0, 0, 0]));
        let a = d.add(Object::new(Kind::Rect { radius: 0.0 }, (100.0, 0.0, 30.0, 10.0), [224, 49, 49]));
        let b = d.add(Object::new(Kind::Ellipse, (102.0, 2.0, 6.0, 6.0), [224, 49, 49]));
        let settings = crate::nest::Settings { spacing: 1.0, rotate: true, max: None };
        let new = d.fill_with(board, &[a, b], &settings);
        assert_eq!(new.len(), 4, "two turned copies of two objects each");
        // Upright now: 10 wide, 30 high, inside the board.
        let ((x0, y0), (x1, y1)) = d.selection_bounds(&new[..2]).unwrap();
        assert!((x1 - x0 - 10.0).abs() < 1e-6 && (y1 - y0 - 30.0).abs() < 1e-6);
        assert!(x0 >= 1.0 - 1e-6 && x1 <= 11.0 + 1e-6 && y0 >= 1.0 - 1e-6);
        assert_eq!(d.objects[new[0]].group, d.objects[new[1]].group);
        assert!(d.objects[new[0]].group.is_some());
        assert_ne!(d.objects[new[0]].group, d.objects[new[2]].group);
    }

    #[test]
    fn locking_takes_whole_groups_and_select_all_skips_them() {
        let mut d = design();
        d.set_locked(&[0], true);
        assert!(d.objects.iter().all(|o| o.locked), "the imported tag is one group");
        assert!(d.unlocked().is_empty());
        let copies = d.duplicate(&[0, 1]);
        assert!(copies.iter().all(|&i| !d.objects[i].locked));
        d.set_locked(&[1], false);
        assert_eq!(d.unlocked().len(), d.objects.len());
        // Saved and loaded.
        d.set_locked(&[0], true);
        let json = serde_json::to_string(&d).unwrap();
        let back: Design = serde_json::from_str(&json).unwrap();
        assert!(back.objects[0].locked && !back.objects[copies[0]].locked);
    }

    fn text_at(s: &str, x: f64, y: f64) -> Object {
        let mut o = Object::text(s, TextStyle::default(), (0.0, 0.0), 10.0, [224, 49, 49]).unwrap();
        (o.x, o.y) = (x - o.w / 2.0, y - o.h / 2.0);
        o
    }

    /// Nearest and farthest point of an object from `c`.
    fn reach(o: &Object, c: Pt) -> (f64, f64) {
        o.outline().concat().iter().fold((f64::MAX, 0.0), |(a, b), &p| (a.min(dist(p, c)), b.max(dist(p, c))))
    }

    #[test]
    fn a_name_goes_inside_a_circle_and_stays_there_while_typing() {
        let ring = Object::new(Kind::Ellipse, (50.0, 50.0, 100.0, 100.0), [0, 0, 0]);
        let c = (100.0, 100.0);
        // Lying near the bottom of the circle, so that's where it goes.
        // A little off the middle: it snaps to the bottom.
        let mut o = text_at("Jenny", 101.0, 130.0);
        o.put_text_on(&ring).unwrap();
        assert!(matches!(&o.kind, Kind::Text { path: Some(p), .. } if p.at == 0.5 && p.inner));
        let ((x0, y0), (x1, _)) = o.bounds();
        assert!((x0 + x1 - 200.0).abs() < 2.0 && y0 > 120.0, "at the bottom, in the middle");
        assert!((reach(&o, c).1 - 48.0).abs() < 0.3, "2 mm from the line: {:?}", reach(&o, c));
        o.set_text("Jenny und Lea", TextStyle::default()).unwrap();
        assert!((reach(&o, c).1 - 48.0).abs() < 0.3);
        // Larger letters: still the same circle.
        o.set_text_size(14.0).unwrap();
        assert!((reach(&o, c).1 - 48.0).abs() < 0.5, "{:?}", reach(&o, c));
        let Kind::Text { path: Some(p), scale, .. } = &o.kind else { panic!() };
        let TextShape::Circle { r } = p.shape else { panic!("a circle stays one") };
        assert!((r * scale.1 - 50.0).abs() < 1e-6 && (scale.1 * fonts::EM - 14.0).abs() < 1e-9);
        // Outside it goes when it lay outside.
        let mut o = text_at("Jenny", 100.0, 20.0);
        o.put_text_on(&ring).unwrap();
        assert!((reach(&o, c).0 - 52.0).abs() < 0.3 && o.bounds().1.1 < 60.0);
    }

    #[test]
    fn text_follows_a_drawn_line() {
        // A wave, and rotated text that goes onto it.
        let wave = SubPath { nodes: vec![
            crate::bezier::Node { p: (0.0, 100.0), c_in: None, c_out: Some((30.0, 60.0)), smooth: false },
            crate::bezier::Node { p: (120.0, 100.0), c_in: Some((90.0, 140.0)), c_out: None, smooth: false },
        ], closed: false };
        let line = Object::path(vec![wave.clone()], [0, 0, 0]);
        let mut o = text_at("Willkommen", 60.0, 50.0);
        o.rotation = 40.0;
        o.put_text_on(&line).unwrap();
        let guide = o.text_guide().unwrap();
        assert!(dist(guide[0], (0.0, 100.0)) < 1e-6 && dist(guide[guide.len() - 1], (120.0, 100.0)) < 1e-6, "the curve stays in place");
        // Above the line and clear of it, all along.
        for p in o.outline().concat() {
            let d = wave.nearest(p).unwrap().2;
            assert!(d > 1.0 && d < 14.0, "{p:?} {d}");
        }
    }

    #[test]
    fn bending_straightening_and_saving_curved_text() {
        // Equally tall letters, so the middle one is the highest once bent.
        let mut o = text_at("HHHHHHHHH", 100.0, 100.0);
        let (w, h) = (o.w, o.h);
        let circle = o.first_circle();
        o.set_text_path(Some(circle)).unwrap();
        let ((x0, y0), (x1, _)) = o.bounds();
        assert!((x0 + x1 - 200.0).abs() < 2.0 && (y0 - (100.0 - h / 2.0)).abs() < 1.5, "bends where it is");
        assert!(o.h > h * 1.3);
        // The curve comes back from a project.
        let json = serde_json::to_string(&o).unwrap();
        assert_eq!(serde_json::from_str::<Object>(&json).unwrap(), o);
        // Too small a circle is refused and changes nothing.
        let before = o.clone();
        assert!(o.set_text_path(Some(TextPath { shape: TextShape::Circle { r: 50.0 }, inner: true, at: 0.0, gap: 0.0, flip: false })).is_err());
        assert_eq!(o, before);
        o.set_text_path(None).unwrap();
        assert!((o.w - w).abs() < 1e-6 && (o.h - h).abs() < 1e-6);
    }

    #[test]
    fn mirroring_turns_the_whole_picture_over() {
        let mut d = design();
        d.objects[1].rotation = 30.0;
        let all: Vec<usize> = (0..d.objects.len()).collect();
        let before: Vec<Vec<Pt>> = d.objects.iter().flat_map(Object::outline).collect();
        let ((x0, y0), (x1, y1)) = d.bounds().unwrap();
        for horizontal in [true, false] {
            let mut m = d.clone();
            m.mirror(&all, horizontal);
            for (a, b) in before.iter().flatten().zip(m.objects.iter().flat_map(Object::outline).collect::<Vec<_>>().iter().flatten()) {
                let want = if horizontal { (x0 + x1 - a.0, a.1) } else { (a.0, y0 + y1 - a.1) };
                assert!(dist(want, *b) < 1e-6, "{want:?} {b:?}");
            }
            m.mirror(&all, horizontal);
            assert!(m.objects.iter().zip(&d.objects).all(|(a, b)| (a.x - b.x).abs() < 1e-9 && a.flip_x == b.flip_x && (a.rotation - b.rotation).abs() < 1e-9));
        }
    }

    #[test]
    fn a_change_after_an_undo_gets_a_revision_of_its_own() {
        let mut d = design();
        let mut h = History::default();
        h.checkpoint(&d);
        d.translate(&[0], (1.0, 0.0));
        let first = d.revision;
        assert!(h.undo(&mut d));
        assert_ne!(d.revision, first, "else caches would show the undone change");
        // Nothing changed since: no second undo step.
        h.checkpoint(&d);
        h.checkpoint(&d);
        assert!(h.undo(&mut d) && !h.can_undo());
    }

    #[test]
    fn exported_job_decodes() {
        let job = design().to_job(Some(&plywood()), true, Anchor::TOP_RIGHT).unwrap();
        let file = ruida::writer::write_file(&job).unwrap();
        let records = ruida::command::parse(&ruida::scramble::unscramble(&file, ruida::scramble::MAGIC_644X));
        let tp = ruida::job::Toolpath::from_records(&records);
        assert_eq!(tp.unknown_commands, 0);
        assert_eq!(tp.layers.len(), 2);
        let engraved = tp.layers[&0].cut_mm;
        assert!((engraved - 26.0 * 30.0).abs() < 35.0, "{engraved}");
    }
}
