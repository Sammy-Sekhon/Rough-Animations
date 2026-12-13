//! A sentence laid out one word at a time, so each word could be highlighted or moved on its
//! own. Writes `target/baseline.png`.
//!
//! Top row: the default anchor centres each word on its ink, so "say" and "you" (which have
//! descenders) float above "will" and "harm". Bottom row: `TextAnchor::BaselineLeft` puts every
//! word's baseline at the same `y`, and `Font::advance_width` spaces them like real text.

use rough_animations::prelude::*;

fn main() -> Result {
    let mut s = Stage::new(900, 360).yaw(deg(45));
    let words = ["will", "harm", "say", "you"];
    let size = 64.0;

    // Before: same y, x spaced by hand, ink-centred.
    for (i, w) in words.iter().enumerate() {
        s.add(
            text(w)
                .font_size(size)
                .steady()
                .at((-250.0 + i as f32 * 160.0, 80.0, 0.0)),
        );
    }

    // After: baseline-anchored, each word starting where the previous one ended.
    let font = Font::default_font();
    let tracking = rough_animations::text::DEFAULT_TRACKING;
    let space = font.advance_width(" ", 0.0) * size;
    let width = font.advance_width(&words.join(" "), tracking) * size;
    let mut pen = -width / 2.0;
    for w in words {
        s.add(
            text(w)
                .font_size(size)
                .steady()
                .anchor(TextAnchor::BaselineLeft)
                .at((pen, -70.0, 0.0)),
        );
        pen += font.advance_width(w, tracking) * size + space;
    }
    s.render("target/baseline.png")
}
