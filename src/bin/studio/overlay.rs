//! Lines drawn by the GPU on top of the rendered picture: floor grid, axes, the selection box
//! and the polygon being sketched. They are projected with the stage's own camera, so they
//! stay glued to the scene while you orbit, pan and zoom.

use crate::Studio;
use crate::sketch::Tool;
use gpui::{AnyElement, Bounds, PathBuilder, Pixels, canvas, point, prelude::*, px, rgba};
use rough_animations::render::camera::IsoCamera;

pub struct Poly {
    pub pts: Vec<[f32; 3]>,
    /// `0xRRGGBBAA`
    pub color: u32,
    pub width: f32,
    pub closed: bool,
}

fn line(a: [f32; 3], b: [f32; 3], color: u32, width: f32) -> Poly {
    Poly { pts: vec![a, b], color, width, closed: false }
}

impl Studio {
    pub fn overlay_polys(&self) -> Vec<Poly> {
        let mut out = vec![];
        let zoom = self.camera_f("zoom", 1.0) as f32;
        if self.show_grid {
            let step = if zoom < 0.5 { 100.0 } else { 50.0 };
            let extent = 500.0;
            let mut k: f32 = -extent;
            while k <= extent + 0.1 {
                let major = ((k / step).round() as i32) % 4 == 0;
                let c = if major { 0x80808055 } else { 0x80808028 };
                out.push(line([k, 0.0, -extent], [k, 0.0, extent], c, 1.0));
                out.push(line([-extent, 0.0, k], [extent, 0.0, k], c, 1.0));
                k += step;
            }
        }
        // x runs to the lower right (red), z to the lower left (blue), y up (green).
        out.push(line([0.0; 3], [140.0, 0.0, 0.0], 0xe5484dff, 2.0));
        out.push(line([0.0; 3], [0.0, 0.0, 140.0], 0x3b82f6ff, 2.0));
        out.push(line([0.0; 3], [0.0, 140.0, 0.0], 0x30a46cff, 2.0));

        if let (Some(i), Some(fig)) = (self.sel_obj, &self.fig) {
            let id = self.doc["objects"][i]["id"].as_str();
            let hit = id.and_then(|n| fig.names.iter().find(|(_, x)| x == n)).and_then(|(id, _)| fig.stage.scene.get(*id));
            if let Some(o) = hit {
                let b = o.bounds();
                let (lo, hi) = ([b.min.x, b.min.y, b.min.z], [b.max.x, b.max.y, b.max.z]);
                let c = |x: usize, y: usize, z: usize| [[lo[0], hi[0]][x], [lo[1], hi[1]][y], [lo[2], hi[2]][z]];
                for (a, bb) in [
                    ((0, 0, 0), (1, 0, 0)), ((0, 0, 0), (0, 1, 0)), ((0, 0, 0), (0, 0, 1)),
                    ((1, 1, 1), (0, 1, 1)), ((1, 1, 1), (1, 0, 1)), ((1, 1, 1), (1, 1, 0)),
                    ((1, 0, 0), (1, 1, 0)), ((1, 0, 0), (1, 0, 1)), ((0, 1, 0), (1, 1, 0)),
                    ((0, 1, 0), (0, 1, 1)), ((0, 0, 1), (1, 0, 1)), ((0, 0, 1), (0, 1, 1)),
                ] {
                    out.push(line(c(a.0, a.1, a.2), c(bb.0, bb.1, bb.2), 0x7c5cffcc, 1.5));
                }
            }
        }

        if self.tool == Tool::Polygon && !self.poly.is_empty() {
            let pts: Vec<[f32; 3]> = self.poly.iter().map(|p| [p.0, 0.0, p.1]).collect();
            out.push(Poly { pts: pts.clone(), color: 0x7c5cffff, width: 2.0, closed: false });
            // A small cross at each corner; the first one is where the polygon closes.
            for (n, p) in pts.iter().enumerate() {
                let r = if n == 0 { 7.0 } else { 4.0 };
                out.push(line([p[0] - r, 0.0, p[2]], [p[0] + r, 0.0, p[2]], 0x7c5cffff, 2.0));
                out.push(line([p[0], 0.0, p[2] - r], [p[0], 0.0, p[2] + r], 0x7c5cffff, 2.0));
            }
        }
        out
    }

    pub fn overlay_element(&self) -> AnyElement {
        let Some(fig) = &self.fig else { return gpui::div().into_any_element() };
        let cam: IsoCamera = *fig.stage.scene.camera();
        let (w, h, ratio) = (fig.w, fig.h, fig.ratio);
        let polys = self.overlay_polys();
        canvas(
            |_, _, _| (),
            move |bounds: Bounds<Pixels>, _, window, _| {
                let (bw, bh) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                let s = (bw / w).min(bh / h);
                let ox = f32::from(bounds.origin.x) + (bw - w * s) / 2.0;
                let oy = f32::from(bounds.origin.y) + (bh - h * s) / 2.0;
                for p in &polys {
                    let mut pb = PathBuilder::stroke(px(p.width));
                    for (n, q) in p.pts.iter().enumerate() {
                        let c = cam.project(q[0], q[1], q[2]);
                        let pt = point(px(ox + c.x / ratio * s), px(oy + c.y / ratio * s));
                        if n == 0 { pb.move_to(pt) } else { pb.line_to(pt) }
                    }
                    if p.closed {
                        pb.close();
                    }
                    if let Ok(path) = pb.build() {
                        window.paint_path(path, rgba(p.color));
                    }
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .into_any_element()
    }
}
