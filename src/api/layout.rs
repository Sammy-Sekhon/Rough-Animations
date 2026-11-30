//! Placing things by screen pixel, and labelling other things: the layout helpers that every
//! script otherwise writes for itself.

use crate::api::shapes::{label, title};
use crate::api::{Group, Num, Pos, Stage};
use crate::world::arena::Id;
use crate::world::bounds::Aabb;
use crate::world::object::{Home, Object};
use crate::world::scene::Scene;

/// Which side of an object a [`Stage::tag`] goes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Above,
    Below,
    Left,
    Right,
}

/// Space between a tagged object and its tag, in pixels.
const TAG_GAP: f32 = 14.0;
/// A heading's title only gets the lively hand-drawn wobble at or above this size (in pixels); it
/// is hard to read when small.
const LIVELY_TITLE_MIN: f32 = 48.0;
/// Text size of a tag that is given as a plain string.
const TAG_SIZE: u32 = 28;

/// Configuration for a tag created by [`Stage::tag`]: wraps the label [`Object`] with
/// anchoring and placement options (`.offset(..)`, `.pinned()`, `.avoid_overlap()`).
pub struct Tag {
    object: Object,
    offset: (f32, f32),
    pinned: bool,
    avoid_overlap: bool,
}

/// Something that can be a tag: a string (a small default label), any text [`Object`] you
/// styled yourself (e.g. `label("hub").color("rose")`), or a [`Tag`] with `.offset(..)`,
/// `.pinned()`, or `.avoid_overlap()`.
pub trait IntoTag: Sized {
    fn into_tag(self) -> Tag;

    /// Nudge the tag by `(dx, dy)` screen pixels from its default [`Side`] position.
    fn offset<X: Num, Y: Num>(self, delta: (X, Y)) -> Tag {
        let mut tag = self.into_tag();
        tag.offset = (delta.0.f32(), delta.1.f32());
        tag
    }

    /// Keep the tag fixed where the object is *now* instead of following it when it moves,
    /// rotates, or fades.
    fn pinned(self) -> Tag {
        let mut tag = self.into_tag();
        tag.pinned = true;
        tag
    }

    /// Nudge the tag outward along its [`Side`] if it would overlap another visible object's
    /// screen bounding box.
    fn avoid_overlap(self) -> Tag {
        let mut tag = self.into_tag();
        tag.avoid_overlap = true;
        tag
    }
}

impl IntoTag for &str {
    fn into_tag(self) -> Tag {
        label(self).font_size(TAG_SIZE).into_tag()
    }
}

impl IntoTag for String {
    fn into_tag(self) -> Tag {
        self.as_str().into_tag()
    }
}

impl IntoTag for Object {
    fn into_tag(self) -> Tag {
        Tag {
            object: self,
            offset: (0.0, 0.0),
            pinned: false,
            avoid_overlap: false,
        }
    }
}

impl IntoTag for Tag {
    fn into_tag(self) -> Tag {
        self
    }
}

/// Anything that a [`Stage::tag`] can be anchored to: a single [`Id`], a [`Group`], or a slice
/// of [`Id`]s.
pub trait TagTarget {
    fn target_ids(self) -> Vec<Id>;
}

impl TagTarget for Id {
    fn target_ids(self) -> Vec<Id> {
        vec![self]
    }
}

impl TagTarget for &Group {
    fn target_ids(self) -> Vec<Id> {
        self.ids().to_vec()
    }
}

impl TagTarget for Group {
    fn target_ids(self) -> Vec<Id> {
        self.ids().to_vec()
    }
}

impl TagTarget for &[Id] {
    fn target_ids(self) -> Vec<Id> {
        self.to_vec()
    }
}

impl TagTarget for &Vec<Id> {
    fn target_ids(self) -> Vec<Id> {
        self.clone()
    }
}

/// An anchored tag tracked by [`Stage`] so it re-projects and fades with its target every frame.
pub(crate) struct TagAnchor {
    tag: Id,
    targets: Vec<Id>,
    side: Side,
    offset: (f32, f32),
    avoid_overlap: bool,
    own_opacity: f32,
    prev_target_opacity: f32,
    last_written_opacity: Option<f32>,
}

fn screen_rect_of(scene: &Scene, bounds: &Aabb) -> [f32; 4] {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for c in bounds.corners() {
        let p = scene.camera().project(c.x, c.y, c.z);
        (x0, y0, x1, y1) = (x0.min(p.x), y0.min(p.y), x1.max(p.x), y1.max(p.y));
    }
    [x0, y0, x1, y1]
}

fn rects_overlap(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

fn compute_tag_pixel(
    scene: &Scene,
    targets: &[Id],
    tag_dims: (f32, f32),
    side: Side,
    offset: (f32, f32),
    avoid_overlap: bool,
    tag_id: Option<Id>,
) -> Option<(f32, f32)> {
    let bounds = Aabb::from_points(
        targets
            .iter()
            .filter_map(|&id| scene.get(id))
            .map(Object::bounds)
            .flat_map(|b| [b.min, b.max]),
    )?;
    let [x0, y0, x1, y1] = screen_rect_of(scene, &bounds);
    let (w, h) = tag_dims;
    let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let (mut x, mut y) = match side {
        Side::Above => (cx, y0 - TAG_GAP - h / 2.0),
        Side::Below => (cx, y1 + TAG_GAP + h / 2.0),
        Side::Left => (x0 - TAG_GAP - w / 2.0, cy),
        Side::Right => (x1 + TAG_GAP + w / 2.0, cy),
    };

    if avoid_overlap {
        let obstacles: Vec<[f32; 4]> = scene
            .objects()
            .filter(|(id, o)| {
                Some(*id) != tag_id
                    && !targets.contains(id)
                    && o.visible
                    && o.style.opacity > 0.0
                    && o.style.reveal > 0.0
                    && o.geometry.bounds(&o.transform).is_some()
            })
            .map(|(_, o)| screen_rect_of(scene, &o.bounds()))
            .collect();

        for _ in 0..=obstacles.len() {
            let tag_rect = [x - w / 2.0, y - h / 2.0, x + w / 2.0, y + h / 2.0];
            let mut hit = false;
            match side {
                Side::Above => {
                    let mut min_y0 = y;
                    for ob in &obstacles {
                        if rects_overlap(tag_rect, *ob) {
                            min_y0 = min_y0.min(ob[1] - TAG_GAP - h / 2.0);
                            hit = true;
                        }
                    }
                    if hit {
                        y = min_y0;
                    }
                }
                Side::Below => {
                    let mut max_y1 = y;
                    for ob in &obstacles {
                        if rects_overlap(tag_rect, *ob) {
                            max_y1 = max_y1.max(ob[3] + TAG_GAP + h / 2.0);
                            hit = true;
                        }
                    }
                    if hit {
                        y = max_y1;
                    }
                }
                Side::Left => {
                    let mut min_x0 = x;
                    for ob in &obstacles {
                        if rects_overlap(tag_rect, *ob) {
                            min_x0 = min_x0.min(ob[0] - TAG_GAP - w / 2.0);
                            hit = true;
                        }
                    }
                    if hit {
                        x = min_x0;
                    }
                }
                Side::Right => {
                    let mut max_x1 = x;
                    for ob in &obstacles {
                        if rects_overlap(tag_rect, *ob) {
                            max_x1 = max_x1.max(ob[2] + TAG_GAP + w / 2.0);
                            hit = true;
                        }
                    }
                    if hit {
                        x = max_x1;
                    }
                }
            }
            if !hit {
                break;
            }
        }
    }

    Some((x + offset.0, y + offset.1))
}

impl Stage {
    /// Where a world point lands on screen, in pixels from the top-left. The inverse of
    /// [`pixel`](Self::pixel) for points on the floor.
    pub fn screen(&self, point: impl Pos) -> (f32, f32) {
        let p = point.pos();
        let q = self.scene.camera().project(p.x, p.y, p.z);
        (q.x, q.y)
    }

    /// Add `object` standing on screen pixel `(x, y)`: its bottom centre sits there, which for
    /// text and flat shapes means centred on the pixel. The way to lay a scene out in pixels:
    /// `s.put(title("Hello"), 640, 80)`.
    pub fn put(&mut self, object: impl Into<Object>, x: impl Num, y: impl Num) -> Id {
        let at = self.pixel(x, y);
        self.add(object.into().base_at(at))
    }

    /// Add a label next to an existing object or [`Group`], on the given side, spaced to fit the
    /// text: `s.tag(tower, "compute", Side::Above)` or `s.tag(&rover, "Terra", Side::Above)`.
    /// Pass a styled `label(..)` instead of a string to choose its look, and chain `.offset((dx,
    /// dy))`, `.avoid_overlap()`, or `.pinned()` as needed.
    ///
    /// By default the tag is anchored to its target and re-projected every frame so it moves,
    /// rotates in screen space, and fades with it; `.pinned()` keeps it fixed at placement time.
    pub fn tag(&mut self, target: impl TagTarget, content: impl IntoTag, side: Side) -> Id {
        let targets = target.target_ids();
        assert!(
            !targets.is_empty() && targets.iter().any(|id| self.scene.get(*id).is_some()),
            "tag(): that object is not in the scene"
        );
        let spec = content.into_tag();
        let dims = spec.object.dimensions().unwrap_or((0.0, 0.0));
        let (x, y) = compute_tag_pixel(
            &self.scene,
            &targets,
            dims,
            side,
            spec.offset,
            spec.avoid_overlap,
            None,
        )
        .expect("tag(): target has no bounds in the scene");
        let own_opacity = spec.object.style.opacity;
        let tag_id = self.put(spec.object, x, y);
        if !spec.pinned {
            let target_opacity = targets
                .iter()
                .filter_map(|&id| self.scene.get(id))
                .map(|o| o.style.opacity)
                .fold(0.0_f32, f32::max);
            self.tags.push(TagAnchor {
                tag: tag_id,
                targets,
                side,
                offset: spec.offset,
                avoid_overlap: spec.avoid_overlap,
                own_opacity,
                prev_target_opacity: target_opacity,
                last_written_opacity: None,
            });
            self.update_tags();
        }
        tag_id
    }

    /// Re-project anchored tags and sync their opacity with their target.
    pub(crate) fn update_tags(&mut self) {
        if self.tags.is_empty() {
            return;
        }
        for i in 0..self.tags.len() {
            let tag_id = self.tags[i].tag;
            let Some(dims) = self.scene.get(tag_id).map(|o| o.dimensions().unwrap_or((0.0, 0.0))) else {
                continue;
            };
            let Some((x, y)) = compute_tag_pixel(
                &self.scene,
                &self.tags[i].targets,
                dims,
                self.tags[i].side,
                self.tags[i].offset,
                self.tags[i].avoid_overlap,
                Some(tag_id),
            ) else {
                continue;
            };
            let target_opacity = self.tags[i]
                .targets
                .iter()
                .filter_map(|&id| self.scene.get(id))
                .map(|o| o.style.opacity)
                .fold(0.0_f32, f32::max);

            let at = self.pixel(x, y);
            let anchor = &mut self.tags[i];
            if let Some(tag_obj) = self.scene.get_mut(tag_id) {
                tag_obj.set_base_at(at);
                if let Some(written) = anchor.last_written_opacity
                    && (tag_obj.style.opacity - written).abs() > 1e-5
                {
                    anchor.own_opacity = if anchor.prev_target_opacity > 1e-5 {
                        (tag_obj.style.opacity / anchor.prev_target_opacity).clamp(0.0, 1.0)
                    } else {
                        tag_obj.style.opacity
                    };
                }
                let new_opacity = (anchor.own_opacity * target_opacity).clamp(0.0, 1.0);
                tag_obj.style.opacity = new_opacity;
                anchor.last_written_opacity = Some(new_opacity);
                anchor.prev_target_opacity = target_opacity;
            }
        }
    }

    /// A section header and a one-line caption centred near the top of the canvas, sized to
    /// it (the header gets the lively wobble only on canvases big enough for it): `s.heading("Boolean operations", "combine any flat shapes")`. Returns the ids, header
    /// first, ready for `write_all` and `clear`. Pass `""` as the caption for a header alone
    /// (then there is just one id).
    pub fn heading(&mut self, header: &str, caption: &str) -> Vec<Id> {
        let h = self.height as f32;
        let (title_at, caption_at) = (self.home_pixel(Home::Title), self.home_pixel(Home::Caption));
        let size = h / 12.0;
        let mut head = title(header).font_size(size);
        if size < LIVELY_TITLE_MIN {
            head = head.steady(); // too small to wobble legibly
        }
        let mut ids = vec![self.put(head, title_at.0, title_at.1)];
        if !caption.is_empty() {
            ids.push(self.put(label(caption).font_size(h * 0.044), caption_at.0, caption_at.1));
        }
        ids
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::IntoColor;
    use crate::api::shapes::*;

    fn stage() -> Stage {
        Stage::new(1280, 720)
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.5
    }

    #[test]
    fn screen_and_pixel_are_inverses_on_the_floor() {
        let s = stage().zoom(1.4);
        let w = s.pixel(300, 500);
        let (x, y) = s.screen(w);
        assert!(near(x, 300.0) && near(y, 500.0), "({x}, {y})");
        // Height moves a point up the screen.
        let (_, y_up) = s.screen((w.x, 100.0, w.z));
        assert!(y_up < y - 100.0);
    }

    #[test]
    fn put_centres_text_and_stands_solids_on_the_pixel() {
        let mut s = stage();
        let t = s.put(text("hi"), 200, 100);
        let (x, y) = s.screen(s.scene.get(t).unwrap().transform.position);
        assert!(near(x, 200.0) && near(y, 100.0));

        let c = s.put(cube(50).fill("mint"), 640, 500);
        let o = s.scene.get(c).unwrap();
        assert!((o.bounds().min.y).abs() < 1e-3, "the cube stands on the floor");
        let (x, y) = s.screen(o.transform.position);
        assert!(near(x, 640.0), "centred horizontally on the pixel: {x}");
        // Its bottom centre, not its middle, is at the pixel.
        let (_, base_y) = s.screen((o.transform.position.x, 0.0, o.transform.position.z));
        assert!(near(base_y, 500.0), "base at {base_y}, middle at {y}");
        // Accepts floats too.
        s.put(circle(10), 12.5, 99.5);
    }

    /// The screen rectangle covered by an object's bounds.
    fn rect(s: &Stage, id: Id) -> (f32, f32, f32, f32) {
        let b = s.scene.get(id).unwrap().bounds();
        let pts: Vec<_> = b.corners().iter().map(|&c| s.screen(c)).collect();
        (
            pts.iter().map(|p| p.0).fold(f32::MAX, f32::min),
            pts.iter().map(|p| p.1).fold(f32::MAX, f32::min),
            pts.iter().map(|p| p.0).fold(f32::MIN, f32::max),
            pts.iter().map(|p| p.1).fold(f32::MIN, f32::max),
        )
    }

    #[test]
    fn tags_sit_on_the_requested_side_without_touching() {
        let mut s = stage();
        let b = s.put(cuboid(80, 60, 80).fill("amber"), 640, 400);
        let (x0, y0, x1, y1) = rect(&s, b);
        let centre = |s: &Stage, id: Id| {
            let o = s.scene.get(id).unwrap();
            let (cx, cy) = s.screen(o.transform.position);
            let (w, h) = o.dimensions().unwrap();
            (cx, cy, w, h)
        };

        let above = s.tag(b, "top", Side::Above);
        let (cx, cy, _, h) = centre(&s, above);
        assert!(near(cx, (x0 + x1) / 2.0), "centred over the object");
        assert!(cy + h / 2.0 < y0, "entirely above: text bottom {} vs top {y0}", cy + h / 2.0);

        let below = s.tag(b, "bottom", Side::Below);
        let (_, cy, _, h) = centre(&s, below);
        assert!(cy - h / 2.0 > y1);

        let left = s.tag(b, "left", Side::Left);
        let (cx, _, w, _) = centre(&s, left);
        assert!(cx + w / 2.0 < x0, "text right edge {} vs object left {x0}", cx + w / 2.0);

        let right = s.tag(b, "a longer label", Side::Right);
        let (cx, _, w, _) = centre(&s, right);
        assert!(cx - w / 2.0 > x1, "text left edge {} vs object right {x1}", cx - w / 2.0);
        // The gap doesn't grow with a longer label: it's measured to the text's own edge.
        assert!(near(cx - w / 2.0 - x1, TAG_GAP));
    }

    #[test]
    fn a_styled_label_can_be_a_tag() {
        let mut s = stage();
        let b = s.put(cube(40), 640, 400);
        let t = s.tag(b, label("big").font_size(60).color("rose"), Side::Above);
        let o = s.scene.get(t).unwrap();
        assert_eq!(o.style.fill, Some("rose".into_color()));
        assert!(o.dimensions().unwrap().1 > 30.0);
    }

    #[test]
    #[should_panic(expected = "not in the scene")]
    fn tagging_a_missing_object_is_a_clear_error() {
        let mut s = stage();
        let b = s.add(cube(10));
        s.scene.remove(b);
        s.tag(b, "x", Side::Above);
    }

    #[test]
    fn heading_is_a_title_over_a_steady_caption_sized_to_the_canvas() {
        for (w, h) in [(1280, 720), (640, 360), (1920, 1080)] {
            let mut s = Stage::new(w, h);
            let ids = s.heading("Hello", "world");
            assert_eq!(ids.len(), 2);
            let (head, cap) = (s.scene.get(ids[0]).unwrap(), s.scene.get(ids[1]).unwrap());
            // The title wobbles only when it is big enough to stay readable; the caption never does.
            let lively = h as f32 / 12.0 >= LIVELY_TITLE_MIN;
            assert_eq!(head.geometry.wobbles(), lively, "{w}x{h}");
            assert!(!cap.geometry.wobbles());
            // Centred, near the top, caption below the title.
            let (hx, hy) = s.screen(head.transform.position);
            let (cx, cy) = s.screen(cap.transform.position);
            assert!(near(hx, w as f32 / 2.0) && near(cx, w as f32 / 2.0));
            assert!(hy < h as f32 * 0.15 && cy > hy && cy < h as f32 * 0.25, "{hy} {cy}");
            // The text scales with the canvas height (60 and 32 px at 720p).
            let ratio = head.dimensions().unwrap().1 / (h as f32 / 720.0);
            assert!(ratio > 30.0 && ratio < 60.0, "{ratio}");
        }
    }

    #[test]
    fn a_title_and_label_added_without_a_position_go_to_their_default_spots() {
        for (w, h) in [(1280, 720), (800, 600)] {
            let mut s = Stage::new(w, h);
            let (t, c) = (s.add(title("Hello")), s.add(label("caption")));
            let at = |s: &Stage, id: Id| s.screen(s.scene.get(id).unwrap().transform.position);
            let ((tx, ty), (cx, cy)) = (at(&s, t), at(&s, c));
            assert!(near(tx, w as f32 / 2.0) && near(cx, w as f32 / 2.0), "centred");
            assert!(near(ty, h as f32 * 0.097) && near(cy, h as f32 * 0.178), "{ty} {cy}");
            assert!(ty < cy, "the caption sits under the title");
        }
    }

    #[test]
    fn an_explicit_position_beats_the_default_spot() {
        let mut s = stage();
        let a = s.add(title("x").at(s.pixel(100, 400)));
        let b = s.add(label("y").base_at(s.pixel(900, 650)));
        let c = s.put(title("z"), 300, 300);
        let pos = |s: &Stage, id: Id| s.screen(s.scene.get(id).unwrap().transform.position);
        let ((ax, ay), (bx, by), (cx, cy)) = (pos(&s, a), pos(&s, b), pos(&s, c));
        assert!(near(ax, 100.0) && near(ay, 400.0));
        assert!(near(bx, 900.0) && near(by, 650.0));
        assert!(near(cx, 300.0) && near(cy, 300.0));
    }

    #[test]
    fn styling_a_title_keeps_its_default_spot_and_follows_zoom_and_origin() {
        let mut s = Stage::new(1280, 720).zoom(1.4).origin(300, 500);
        let t = s.add(title("big").font_size(120).color("rose"));
        let (x, y) = s.screen(s.scene.get(t).unwrap().transform.position);
        assert!(near(x, 640.0) && near(y, 720.0 * 0.097), "({x}, {y})");
    }

    #[test]
    fn a_heading_without_a_caption_is_just_the_header() {
        let mut s = stage();
        let ids = s.heading("Just a title", "");
        assert_eq!(ids.len(), 1);
        assert_eq!(s.scene.len(), 1, "no invisible empty caption was added");
    }

    #[test]
    fn heading_matches_the_hand_placed_intro_layout() {
        // At 1280x720 it is exactly where the intro video used to hand-place its headers.
        let mut s = stage();
        let ids = s.heading("T", "c");
        let (_, y1) = s.screen(s.scene.get(ids[0]).unwrap().transform.position);
        let (_, y2) = s.screen(s.scene.get(ids[1]).unwrap().transform.position);
        assert!((y1 - 70.0).abs() < 1.0 && (y2 - 128.0).abs() < 1.0, "{y1} {y2}");
    }

    #[test]
    fn anchored_tag_follows_move_rotate_and_fade() {
        use crate::animation::{fade_in, fade_out, move_by, rotate_by};
        use crate::api::deg;

        let mut s = stage();
        let b = s.put(cuboid(80, 60, 40).fill("amber"), 500, 400);
        let t = s.tag(b, "box", Side::Above);
        let tag_pos = |s: &Stage| s.screen(s.scene.get(t).unwrap().transform.position);
        let (_, _, _, _) = rect(&s, b);
        let initial = tag_pos(&s);

        s.play(move_by(b, (150, 0, 0)).duration(1.0));
        s.play(rotate_by(b, (0, deg(45), 0)).duration(1.0));
        s.play(fade_out(b).duration(1.0));
        s.play(fade_in(b).duration(1.0));

        s.seek(1.0);
        let (x0, y0, x1, _) = rect(&s, b);
        let (_, h) = s.scene.get(t).unwrap().dimensions().unwrap();
        let after_move = tag_pos(&s);
        assert!(after_move.0 > initial.0 + 50.0, "tag moved with object: {after_move:?} vs {initial:?}");
        assert!(near(after_move.0, (x0 + x1) / 2.0));
        assert!(near(after_move.1, y0 - TAG_GAP - h / 2.0));

        s.seek(2.0);
        let (rx0, ry0, rx1, _) = rect(&s, b);
        let after_rot = tag_pos(&s);
        assert!(near(after_rot.0, (rx0 + rx1) / 2.0));
        assert!(near(after_rot.1, ry0 - TAG_GAP - h / 2.0));

        s.seek(2.5);
        assert!(s.scene.get(t).unwrap().style.opacity < 0.9);
        s.seek(3.0);
        assert!(near(s.scene.get(t).unwrap().style.opacity, 0.0));

        s.seek(4.0);
        assert!(near(s.scene.get(t).unwrap().style.opacity, 1.0));
    }

    #[test]
    fn anchored_tag_follows_group_and_camera() {
        use crate::api::deg;

        let mut s = stage();
        let mut rover = Group::new();
        s.add_to(&mut rover, cuboid(100, 30, 60).base_at((0, 10, 0)));
        s.add_to(&mut rover, cylinder(12, 10).at((30, 12, 35)).rotated((deg(90), 0, 0)));
        let t = s.tag(&rover, "Terra", Side::Above);
        let initial = s.screen(s.scene.get(t).unwrap().transform.position);

        s.play(rover.move_by((180, 0, 0)).duration(1.0));
        s.play(rover.rotate_by((0, deg(90), 0)).duration(1.0));

        s.seek(1.0);
        let moved = s.screen(s.scene.get(t).unwrap().transform.position);
        assert!(moved.0 > initial.0 + 50.0);

        s.seek(2.0);
        let b = rover.bounds(&s.scene).unwrap();
        let [x0, y0, x1, _] = screen_rect_of(&s.scene, &b);
        let (_, h) = s.scene.get(t).unwrap().dimensions().unwrap();
        let rotated = s.screen(s.scene.get(t).unwrap().transform.position);
        assert!(near(rotated.0, (x0 + x1) / 2.0));
        assert!(near(rotated.1, y0 - TAG_GAP - h / 2.0));

        s.set_yaw(deg(30));
        let b2 = rover.bounds(&s.scene).unwrap();
        let [cx0, cy0, cx1, _] = screen_rect_of(&s.scene, &b2);
        let orbited = s.screen(s.scene.get(t).unwrap().transform.position);
        assert!(near(orbited.0, (cx0 + cx1) / 2.0));
        assert!(near(orbited.1, cy0 - TAG_GAP - h / 2.0));
    }

    #[test]
    fn pinned_tag_stays_fixed_when_target_moves_or_fades() {
        use crate::animation::{fade_out, move_by};

        let mut s = stage();
        let b = s.put(cube(50), 500, 400);
        let t = s.tag(b, "fixed".pinned(), Side::Above);
        let initial = s.screen(s.scene.get(t).unwrap().transform.position);

        s.play(move_by(b, (150, 0, 0)).duration(1.0));
        s.play(fade_out(b).duration(1.0));
        s.seek(2.0);

        let after = s.screen(s.scene.get(t).unwrap().transform.position);
        assert!(near(after.0, initial.0) && near(after.1, initial.1));
        assert!(near(s.scene.get(t).unwrap().style.opacity, 1.0));
    }

    #[test]
    fn tag_offset_shifts_screen_position_and_follows_motion() {
        use crate::animation::move_by;

        let mut s = stage();
        let b = s.put(cube(50), 500, 400);
        let plain = s.tag(b, "a", Side::Above);
        let shifted = s.tag(b, "a".offset((25, -15)), Side::Above);
        let pos = |s: &Stage, id: Id| s.screen(s.scene.get(id).unwrap().transform.position);
        let (p0, s0) = (pos(&s, plain), pos(&s, shifted));
        assert!(near(s0.0 - p0.0, 25.0) && near(s0.1 - p0.1, -15.0));

        s.play(move_by(b, (120, 0, 0)).duration(1.0));
        s.seek(1.0);
        let (p1, s1) = (pos(&s, plain), pos(&s, shifted));
        assert!(near(s1.0 - p1.0, 25.0) && near(s1.1 - p1.1, -15.0));
    }

    #[test]
    fn avoid_overlap_nudges_tag_clear_of_neighbor_aabb() {
        let mut s = stage();
        let target = s.put(cuboid(40, 40, 40).fill("mint"), 640, 450);
        let [tx0, ty0, tx1, _] = rect_arr(&s, target);
        // Place a neighbor directly above `target` where `Side::Above` would normally land.
        let neighbor = s.put(cuboid(80, 60, 40).fill("amber"), 640, ty0 - 20.0);
        let [_, ny0, _, ny1] = rect_arr(&s, neighbor);
        assert!(ny1 > ty0 - 60.0);

        let t = s.tag(target, "clear".avoid_overlap(), Side::Above);
        let (cx, cy) = s.screen(s.scene.get(t).unwrap().transform.position);
        let (_, h) = s.scene.get(t).unwrap().dimensions().unwrap();
        assert!(near(cx, (tx0 + tx1) / 2.0));
        assert!(cy + h / 2.0 < ny0, "tag bottom {} should clear neighbor top {ny0}", cy + h / 2.0);
    }

    fn rect_arr(s: &Stage, id: Id) -> [f32; 4] {
        let (x0, y0, x1, y1) = rect(s, id);
        [x0, y0, x1, y1]
    }
}
