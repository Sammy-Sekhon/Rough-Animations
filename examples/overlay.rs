//! A transparent overlay animation for NLEs (`.mov` ProRes 4444) and browsers (`.webm` VP9).
//! Writes `target/overlay.mov` and `target/overlay.webm` (needs `ffmpeg`).

use rough_animations::prelude::*;

fn render_overlay(path: &str) -> Result {
    let mut s = Stage::new(1280, 720).theme("dark").transparent();
    let box_id = s.add(cuboid(90, 90, 90).base_at((0, 0, 0)).fill("mint"));
    let lbl = s.tag(box_id, "transparent overlay", Side::Above);
    s.play(create(box_id).duration(0.8));
    s.play(write(lbl).duration(0.5));
    s.play(move_by(box_id, (140, 0, 0)).duration(1.0));
    s.wait(0.3);
    s.render(path)
}

fn main() -> Result {
    render_overlay("target/overlay.mov")?;
    render_overlay("target/overlay.webm")?;
    Ok(())
}
