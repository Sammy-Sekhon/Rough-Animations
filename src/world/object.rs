use crate::api::{IntoColor, Num, Pos, Theme};
use crate::planar::Region;
use crate::primitives::{Geometry, Plane};
use crate::world::bounds::Aabb;
use crate::world::style::{Role, Style, ink};
use crate::world::transform::{Transform, Vec3};
use roughr::core::FillStyle;

/// Where `Stage::add` puts an object that was never given a position of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Home {
    /// Top centre of the canvas, where a title goes.
    Title,
    /// Just under the title, where a caption goes.
    Caption,
}

/// A thing in the scene: a geometry plus the properties animations will drive.
pub struct Object {
    /// Which theme colour the lines use, until a stroke colour is chosen.
    pub(crate) stroke_role: Option<Role>,
    /// Which theme colour the fill (text) uses, until a fill colour is chosen.
    pub(crate) fill_role: Option<Role>,
    /// Cleared as soon as the object is given a position (`at`, `base_at`, `put`).
    pub(crate) home: Option<Home>,
    pub transform: Transform,
    pub style: Style,
    pub visible: bool,
    /// Draw layer; lower is drawn first, before depth is considered.
    pub layer: i32,
    /// A name for what this part does when someone clicks it (`"open"`, `"compose"`). The
    /// engine only carries it: [`Stage::pick`](crate::api::stage::Stage::pick) reports it.
    pub action: Option<String>,
    pub(crate) geometry: Box<dyn Geometry>,
}

impl Object {
    pub fn new(geometry: impl Geometry + 'static) -> Self {
        let style = geometry.default_style();
        Self {
            // Lines and text start out in the theme's ink, whatever the theme turns out to be.
            stroke_role: (style.stroke == ink()).then_some(Role::Ink),
            fill_role: (style.fill == Some(ink())).then_some(Role::Ink),
            home: None,
            transform: Transform::IDENTITY,
            style,
            visible: true,
            layer: geometry.layer(),
            action: None,
            geometry: Box::new(geometry),
        }
    }

    /// Place the object's centre at `position`.
    pub fn at(mut self, position: impl Pos) -> Self {
        self.transform.position = position.pos();
        self.home = None;
        self
    }

    /// Place the object so its lowest point is at `position`, e.g. to stand a solid on the
    /// floor: `cuboid(80, 110, 80).base_at((50, 20, 50))`. Call after `rotated`/`scaled`.
    pub fn base_at(mut self, position: impl Pos) -> Self {
        self.set_base_at(position.pos());
        self
    }

    pub(crate) fn set_base_at(&mut self, position: Vec3) {
        self.home = None;
        self.transform.position = position;
        let lowest = self.bounds().min.y;
        self.transform.position.y += position.y - lowest;
    }

    /// Euler rotation in radians (X, Y, Z order); use [`deg`](crate::api::num::deg) for degrees.
    pub fn rotated(mut self, rotation: impl Pos) -> Self {
        self.transform.rotation = rotation.pos();
        self
    }

    pub fn scaled(mut self, scale: impl Pos) -> Self {
        self.transform.scale = scale.pos();
        self
    }

    /// Fill colour: a name (`"purple"`), hex (`"#a882ff"`) or `(r, g, b)`.
    pub fn fill(mut self, color: impl IntoColor) -> Self {
        self.style.fill = Some(color.into_color());
        self.fill_role = None;
        self
    }

    /// Set fill and stroke to the same colour (handy for text and lines).
    pub fn color(mut self, color: impl IntoColor) -> Self {
        let c = color.into_color();
        self.style.fill = Some(c);
        self.style.stroke = c;
        self.fill_role = None;
        self.stroke_role = None;
        self
    }

    pub fn stroke(mut self, color: impl IntoColor) -> Self {
        self.style.stroke = color.into_color();
        self.stroke_role = None;
        self
    }

    pub fn stroke_width(mut self, width: impl Num) -> Self {
        self.style.stroke_width = width.f32();
        self
    }

    pub fn opacity(mut self, opacity: impl Num) -> Self {
        self.style.opacity = opacity.f32().clamp(0.0, 1.0);
        self
    }

    /// Override the draw layer (lower is drawn first).
    pub fn layer(mut self, layer: i32) -> Self {
        self.layer = layer;
        self
    }

    /// Mark this object as an interactive part that reports `name` when picked.
    pub fn action(mut self, name: &str) -> Self {
        self.action = Some(name.to_string());
        self
    }

    pub fn hidden(mut self) -> Self {
        self.visible = false;
        self
    }

    /// Lay a flat shape or text in a plane of the scene instead of its default.
    ///
    /// # Panics
    /// If the object is not a flat shape or text.
    pub fn on(mut self, plane: Plane) -> Self {
        assert!(
            self.geometry.set_plane(plane),
            "on(): only flat shapes (circle, rect, ...) and text can be placed on a plane"
        );
        self
    }

    /// Text size (one em), in pixels for upright labels. No effect on other objects.
    pub fn font_size(mut self, size: impl Num) -> Self {
        self.geometry.set_font_size(size.f32());
        self
    }

    /// Letter spacing of plain text, in ems (default 0.06; 0 is the font's own spacing).
    /// No effect on other objects or on LaTeX.
    pub fn tracking(mut self, tracking: impl Num) -> Self {
        self.geometry.set_tracking(tracking.f32());
        self
    }

    /// Which point of plain text sits at the object's position. The default centres the ink;
    /// [`TextAnchor::Baseline`] and [`TextAnchor::BaselineLeft`] put the first line's baseline
    /// there, so separate words placed at the same `y` line up like a sentence:
    ///
    /// ```
    /// use rough_animations::prelude::*;
    /// let word = text("say").anchor(TextAnchor::Baseline).at((0, 0, 0));
    /// ```
    ///
    /// No effect on other objects or on LaTeX.
    pub fn anchor(mut self, anchor: crate::text::TextAnchor) -> Self {
        self.geometry.set_text_anchor(anchor);
        self
    }

    /// Give text the lively hand-drawn look: a wobbling outline and fill that are written with a
    /// pen stroke, redrawn with the stage's `wobble`. It is lovely on a big title and harder to
    /// read at small sizes, so text is crisp and steady unless you ask. No effect on other
    /// objects.
    pub fn animate(mut self) -> Self {
        self.geometry.set_lively(true);
        self
    }

    /// Make text or a LaTeX formula look handwritten: letters are slightly wobbly, each turned
    /// and sized a little differently, the line drifts, and a pen's thickness is added. It is
    /// steady (nothing flickers) and stays readable. Works on `text(..)`, `math(..)` and
    /// `latex(..)`; no effect on other objects.
    pub fn handwritten(mut self) -> Self {
        self.geometry.set_handwritten(1.0);
        self
    }

    /// The opposite of [`animate`](Self::animate): crisp and steady text. This is already how
    /// plain text behaves; use it to calm a `title(..)` that is too small to wobble legibly.
    pub fn steady(mut self) -> Self {
        self.geometry.set_lively(false);
        self
    }

    /// Fill with flat colour (the default for text).
    pub fn solid(mut self) -> Self {
        self.style.fill_style = Some(FillStyle::Solid);
        self
    }

    /// Fill with sketchy hatching, as shapes do by default.
    pub fn hatched(mut self) -> Self {
        self.style.fill_style = None;
        self
    }

    /// Slide a flat shape's outline by `(dx, dy)` within its plane. Use it to arrange shapes
    /// before combining them with `union`, `minus`, ...
    ///
    /// # Panics
    /// If the object is not a flat shape.
    pub fn shift(mut self, dx: impl Num, dy: impl Num) -> Self {
        let (dx, dy) = (dx.f32(), dy.f32());
        let region = self
            .geometry
            .region_mut()
            .expect("shift(): only flat shapes can be shifted");
        *region = std::mem::take(region).translated(dx, dy);
        self
    }

    /// Everything covered by either shape. Combine shapes before placing them with `at`; the
    /// other shape's outline is used as it is, its position is ignored.
    pub fn union(self, other: Object) -> Self {
        self.combine(&other, |a, b| a.union(b))
    }

    /// Only what both shapes cover.
    pub fn intersect(self, other: Object) -> Self {
        self.combine(&other, |a, b| a.intersection(b))
    }

    /// This shape with `other` cut out of it.
    pub fn minus(self, other: Object) -> Self {
        self.combine(&other, |a, b| a.difference(b))
    }

    /// What exactly one of the two shapes covers.
    pub fn xor(self, other: Object) -> Self {
        self.combine(&other, |a, b| a.xor(b))
    }

    fn combine(mut self, other: &Object, op: impl Fn(&Region, &Region) -> Region) -> Self {
        let b = other
            .geometry
            .region()
            .expect("boolean operations need flat shapes (circle, rect, text, ...)");
        let a = self
            .geometry
            .region_mut()
            .expect("boolean operations need flat shapes (circle, rect, text, ...)");
        *a = op(a, b);
        self
    }

    /// Colour fill and stroke from a theme role (the default look of titles and captions). A
    /// colour chosen afterwards with `.fill`, `.stroke` or `.color` takes over.
    pub(crate) fn role(mut self, role: Role) -> Self {
        let c = Theme::light().color(role);
        self.style.fill = Some(c);
        self.style.stroke = c;
        self.fill_role = Some(role);
        self.stroke_role = Some(role);
        self
    }

    /// Recolour whatever still uses a theme colour; explicit colours are left alone.
    pub(crate) fn apply_theme(&mut self, theme: &Theme) {
        if let Some(role) = self.stroke_role {
            self.style.stroke = theme.color(role);
        }
        if let Some(role) = self.fill_role {
            self.style.fill = Some(theme.color(role));
        }
    }

    /// Give the object a default home that `Stage::add` uses unless it is positioned first.
    pub(crate) fn homed(mut self, home: Home) -> Self {
        self.home = Some(home);
        self
    }

    /// `(width, height)` of text at its current size (pixels, for an upright label), or `None`
    /// for anything that isn't text. Handy for placing things next to a label.
    pub fn dimensions(&self) -> Option<(f32, f32)> {
        self.geometry.dimensions()
    }

    /// World-space bounds used for front-to-back ordering (a point at the position if the
    /// geometry doesn't report any).
    pub fn bounds(&self) -> Aabb {
        self.geometry
            .bounds(&self.transform)
            .unwrap_or_else(|| Aabb::point(self.transform.position))
    }

    pub(crate) fn depth(&self, toward_viewer: [f32; 3]) -> f32 {
        self.geometry.depth(&self.transform, toward_viewer)
    }
}

impl<G: Geometry + 'static> From<G> for Object {
    fn from(g: G) -> Self {
        Object::new(g)
    }
}
