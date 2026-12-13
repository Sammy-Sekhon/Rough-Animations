use super::GlyphRun;
use super::flatten::Flattener;
use std::fmt;
use std::path::Path;
use std::sync::{Arc, OnceLock};
use ttf_parser::{Face, OutlineBuilder};

/// The bundled font: Patrick Hand, a friendly handwriting face (SIL Open Font License, see
/// `assets/fonts/OFL.txt`).
const DEFAULT_FONT: &[u8] = include_bytes!("../../assets/fonts/PatrickHand-Regular.ttf");

#[derive(Debug, Clone)]
pub struct FontError(String);

impl fmt::Display for FontError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "font error: {}", self.0)
    }
}

impl std::error::Error for FontError {}

/// How lines of a multi-line text line up with each other.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    Left,
    #[default]
    Center,
    Right,
}

/// Which point of a block of plain text sits at the object's position.
///
/// The default, [`Center`](TextAnchor::Center), centres the glyphs' ink, which is what you want
/// for a single label. When several text objects should read as one line (a sentence laid out
/// word by word, say), use a baseline anchor: it places text by the font's metrics, not by the
/// shape of its letters, so words with descenders ("say") and without ("will") put at the same
/// `y` share a baseline.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextAnchor {
    /// The centre of the ink's bounding box, on both axes.
    #[default]
    Center,
    /// The first line's baseline, centred horizontally on the block's advance width.
    Baseline,
    /// The start of the first line's baseline: the pen position where the text begins.
    BaselineLeft,
}

/// A TrueType / OpenType font, cheap to clone.
#[derive(Clone)]
pub struct Font {
    data: Arc<Vec<u8>>,
}

impl fmt::Debug for Font {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Font({} bytes)", self.data.len())
    }
}

impl Font {
    pub fn from_bytes(data: Vec<u8>) -> Result<Self, FontError> {
        Face::parse(&data, 0).map_err(|e| FontError(e.to_string()))?;
        Ok(Self {
            data: Arc::new(data),
        })
    }

    pub fn from_file(path: impl AsRef<Path>) -> Result<Self, FontError> {
        let data = std::fs::read(path.as_ref()).map_err(|e| FontError(e.to_string()))?;
        Self::from_bytes(data)
    }

    /// The bundled hand-drawn style font.
    pub fn default_font() -> Self {
        static FONT: OnceLock<Font> = OnceLock::new();
        FONT.get_or_init(|| Font::from_bytes(DEFAULT_FONT.to_vec()).expect("bundled font is valid"))
            .clone()
    }

    /// Lay out `text` (lines separated by `\\n`) as glyph outlines, in em units, centred on
    /// the origin. `line_spacing` scales the font's natural line height (1.0 = normal);
    /// `tracking` is extra space after every glyph, in ems (0.0 = the font's own spacing).
    pub fn layout(&self, text: &str, align: Align, line_spacing: f32, tracking: f32) -> GlyphRun {
        self.layout_anchored(text, align, line_spacing, tracking, TextAnchor::Center)
    }

    /// [`layout`](Self::layout) with the origin at `anchor` instead of the ink's centre.
    pub fn layout_anchored(
        &self,
        text: &str,
        align: Align,
        line_spacing: f32,
        tracking: f32,
        anchor: TextAnchor,
    ) -> GlyphRun {
        let face = Face::parse(&self.data, 0).expect("validated on construction");
        let upem = face.units_per_em() as f32;
        let line_height =
            (face.ascender() as f32 - face.descender() as f32 + face.line_gap() as f32) / upem
                * line_spacing;

        let advance = |ch: char| {
            face.glyph_index(ch)
                .and_then(|g| face.glyph_hor_advance(g))
                .unwrap_or(0) as f32
                / upem
                + tracking
        };
        let lines: Vec<&str> = text.split('\n').collect();
        let widths: Vec<f32> = lines
            .iter()
            .map(|l| l.chars().map(&advance).sum::<f32>())
            .collect();
        let widest = widths.iter().copied().fold(0.0, f32::max);

        let mut glyphs = Vec::new();
        for (row, line) in lines.iter().enumerate() {
            let mut x = match align {
                Align::Left => 0.0,
                Align::Center => (widest - widths[row]) / 2.0,
                Align::Right => widest - widths[row],
            };
            let y = -(row as f32) * line_height;
            for ch in line.chars() {
                if let Some(id) = face.glyph_index(ch) {
                    let mut b = GlyphBuilder {
                        flat: Flattener::new(0.04),
                        upem,
                        dx: x,
                        dy: y,
                    };
                    if face.outline_glyph(id, &mut b).is_some() {
                        glyphs.push(b.flat.into_region());
                    }
                }
                x += advance(ch);
            }
        }
        // Glyphs so far have the first line's baseline on y = 0 and the block's left pen
        // position on x = 0. The trailing tracking after the last letter doesn't show.
        let block = (widest - tracking).max(0.0);
        match anchor {
            TextAnchor::Center => GlyphRun::centered(glyphs),
            TextAnchor::Baseline => GlyphRun::placed(glyphs).translated(-block / 2.0, 0.0),
            TextAnchor::BaselineLeft => GlyphRun::placed(glyphs),
        }
    }

    /// Advance width of `text` in ems: how far the pen moves to write it, with `tracking`
    /// between letters but not after the last one. For several lines, the widest. Multiply by
    /// the font size to get world units, e.g. to lay out words side by side with
    /// [`TextAnchor::BaselineLeft`].
    pub fn advance_width(&self, text: &str, tracking: f32) -> f32 {
        let face = Face::parse(&self.data, 0).expect("validated on construction");
        let upem = face.units_per_em() as f32;
        text.split('\n')
            .map(|line| {
                let n = line.chars().count() as f32;
                let w: f32 = line
                    .chars()
                    .map(|ch| {
                        face.glyph_index(ch)
                            .and_then(|g| face.glyph_hor_advance(g))
                            .unwrap_or(0) as f32
                            / upem
                    })
                    .sum();
                (w + tracking * (n - 1.0)).max(0.0)
            })
            .fold(0.0, f32::max)
    }
}

struct GlyphBuilder {
    flat: Flattener,
    upem: f32,
    dx: f32,
    dy: f32,
}

impl GlyphBuilder {
    fn p(&self, x: f32, y: f32) -> [f32; 2] {
        [x / self.upem + self.dx, y / self.upem + self.dy]
    }
}

impl OutlineBuilder for GlyphBuilder {
    fn move_to(&mut self, x: f32, y: f32) {
        let p = self.p(x, y);
        self.flat.move_to(p);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let p = self.p(x, y);
        self.flat.line_to(p);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (c, p) = (self.p(x1, y1), self.p(x, y));
        self.flat.quad_to(c, p);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (c1, c2, p) = (self.p(x1, y1), self.p(x2, y2), self.p(x, y));
        self.flat.cubic_to(c1, c2, p);
    }
    fn close(&mut self) {
        self.flat.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn font() -> Font {
        Font::default_font()
    }

    #[test]
    fn one_region_per_visible_glyph_and_spaces_are_skipped() {
        let run = font().layout("A b", Align::Center, 1.0, 0.0);
        assert_eq!(run.glyphs.len(), 2);
        assert!(font().layout("   ", Align::Center, 1.0, 0.0).is_empty());
        assert!(font().layout("", Align::Center, 1.0, 0.0).is_empty());
    }

    #[test]
    fn counters_become_holes() {
        let run = font().layout("o", Align::Center, 1.0, 0.0);
        assert_eq!(run.glyphs.len(), 1);
        assert_eq!(run.glyphs[0].contours.len(), 2, "outer + counter");
        // The glyph is centred on the origin, so the origin is inside the counter (not inked),
        // while a point just inside the left edge is on the ring.
        let g = &run.glyphs[0];
        assert!(!g.contains([0.0, 0.0]));
        let left = g.bounds().unwrap().0[0];
        assert!(g.contains([left + 0.02, 0.0]));
    }

    #[test]
    fn output_is_centred_and_scales_with_text_length() {
        let short = font().layout("ab", Align::Center, 1.0, 0.0);
        let long = font().layout("abcdefgh", Align::Center, 1.0, 0.0);
        for run in [&short, &long] {
            let (w, h) = run.size();
            assert!(w > 0.0 && h > 0.0);
            let lo = run
                .glyphs
                .iter()
                .filter_map(|g| g.bounds())
                .map(|b| b.0[0])
                .fold(f32::MAX, f32::min);
            let hi = run
                .glyphs
                .iter()
                .filter_map(|g| g.bounds())
                .map(|b| b.1[0])
                .fold(f32::MIN, f32::max);
            assert!((lo + hi).abs() < 1e-4, "centred horizontally");
        }
        assert!(long.size().0 > 3.0 * short.size().0);
    }

    #[test]
    fn lines_stack_downwards_and_alignment_shifts_them() {
        let one = font().layout("hello", Align::Left, 1.0, 0.0);
        let two = font().layout("hello\nhello", Align::Left, 1.0, 0.0);
        assert!(two.size().1 > 1.5 * one.size().1);
        assert_eq!(two.glyphs.len(), 10);

        let left = font().layout("wide line\ni", Align::Left, 1.0, 0.0);
        let right = font().layout("wide line\ni", Align::Right, 1.0, 0.0);
        // The lone "i" (last glyph) sits at opposite ends of the block.
        let x = |run: &GlyphRun| run.glyphs.last().unwrap().bounds().unwrap().0[0];
        assert!(x(&right) > x(&left) + 0.5);
    }

    #[test]
    fn tracking_spreads_glyphs_apart() {
        let tight = font().layout("hello", Align::Center, 1.0, 0.0);
        let loose = font().layout("hello", Align::Center, 1.0, 0.2);
        assert_eq!(tight.glyphs.len(), loose.glyphs.len());
        // Five letters means four gaps inside the word (the trailing one doesn't show).
        let grew = loose.size().0 - tight.size().0;
        assert!((grew - 4.0 * 0.2).abs() < 0.02, "grew by {grew}");
        // Letter heights are untouched.
        assert!((loose.size().1 - tight.size().1).abs() < 1e-4);
    }

    #[test]
    fn tracking_keeps_the_text_centred_and_multiline_aligned() {
        let run = font().layout("wide line\nhi", Align::Center, 1.0, 0.1);
        let lo = run.glyphs.iter().filter_map(|g| g.bounds()).map(|b| b.0[0]).fold(f32::MAX, f32::min);
        let hi = run.glyphs.iter().filter_map(|g| g.bounds()).map(|b| b.1[0]).fold(f32::MIN, f32::max);
        assert!((lo + hi).abs() < 1e-3, "centred even with trailing tracking");
    }

    /// Bottom of glyph `i`'s ink, in ems.
    fn bottom(run: &GlyphRun, i: usize) -> f32 {
        run.glyphs[i].bounds().unwrap().0[1]
    }

    #[test]
    fn baseline_anchor_lines_up_words_with_and_without_descenders() {
        let lay = |w: &str, anchor| font().layout_anchored(w, Align::Center, 1.0, 0.06, anchor);
        // First letters: "w", "h", "s" and "y" sit on the baseline except "y", so compare
        // "w", "h", "s" and the "o" of "you".
        let feet = |anchor| {
            [
                bottom(&lay("will", anchor), 0),
                bottom(&lay("harm", anchor), 0),
                bottom(&lay("say", anchor), 0),
                bottom(&lay("you", anchor), 1),
            ]
        };
        let spread = |f: [f32; 4]| {
            f.iter().copied().fold(f32::MIN, f32::max) - f.iter().copied().fold(f32::MAX, f32::min)
        };
        // Centred on the ink, the descenders of "say" / "you" lift those words off the line.
        assert!(
            spread(feet(TextAnchor::Center)) > 0.1,
            "{:?}",
            feet(TextAnchor::Center)
        );
        // On the baseline, every word's feet are at y = 0 (give or take the font's overshoot).
        for anchor in [TextAnchor::Baseline, TextAnchor::BaselineLeft] {
            let f = feet(anchor);
            assert!(spread(f) < 0.03, "{anchor:?}: {f:?}");
            assert!(f.iter().all(|y| y.abs() < 0.03), "{anchor:?}: {f:?}");
        }
    }

    #[test]
    fn baseline_anchors_differ_only_horizontally_by_half_the_advance() {
        let f = font();
        let lay = |anchor| f.layout_anchored("hello\nyou", Align::Center, 1.0, 0.06, anchor);
        let (left, mid) = (lay(TextAnchor::BaselineLeft), lay(TextAnchor::Baseline));
        let half = f.advance_width("hello\nyou", 0.06) / 2.0;
        for (a, b) in left.glyphs.iter().zip(&mid.glyphs) {
            let (a, b) = (a.bounds().unwrap(), b.bounds().unwrap());
            assert!((a.0[0] - half - b.0[0]).abs() < 1e-4);
            assert!((a.0[1] - b.0[1]).abs() < 1e-4);
        }
        // BaselineLeft starts at the pen position: the ink begins just right of x = 0.
        let x0 = left.bounds().unwrap().0[0];
        assert!((0.0..0.15).contains(&x0), "{x0}");
        // The default is unchanged.
        let a = f.layout("hello", Align::Center, 1.0, 0.06);
        let b = f.layout_anchored("hello", Align::Center, 1.0, 0.06, TextAnchor::Center);
        assert_eq!(a.glyphs, b.glyphs);
    }

    #[test]
    fn advance_width_counts_tracking_between_letters_only() {
        let f = font();
        let plain = f.advance_width("hello", 0.0);
        assert!(plain > 1.0);
        assert!((f.advance_width("hello", 0.2) - plain - 4.0 * 0.2).abs() < 1e-4);
        assert_eq!(f.advance_width("", 0.2), 0.0);
        assert_eq!(f.advance_width("hi\nhello", 0.0), plain);
    }

    #[test]
    fn bad_font_data_is_an_error() {
        assert!(Font::from_bytes(vec![1, 2, 3]).is_err());
        assert!(Font::from_file("/definitely/not/a/font.ttf").is_err());
    }
}
