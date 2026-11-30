//! Variation B shell: full-height left Layers sidebar, edge-to-edge 3D viewport with
//! floating camera/workspace/tool docks, slim transport bar, and right full-height inspector.

use crate::sketch::{Tool, is_flat};
use crate::ui::alert::{Alert, AlertVariant};
use crate::ui::badge::{Badge, BadgeVariant};
use crate::ui::button::{Button, ButtonSize, ButtonVariant, style_button};
use crate::ui::input::Input;
use crate::ui::menu::Menu;
use crate::ui::scroll_area::ScrollArea;
use crate::ui::separator::Separator;
use crate::ui::theme::UiTheme;
use crate::ui::toggle::{Toggle, ToggleSize, ToggleVariant};
use crate::ui::toggle_group::{ToggleGroup, ToggleGroupItem};
use crate::ui::tooltip::{AnchoredTooltip as _, text_tooltip};
use crate::*;
use gpui::{AnyElement, ScrollEvent};
use gpui_icons::{LucideIcon, lucide};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Bench {
    Model,
    Sketch,
    Animate,
    Script,
}

impl Bench {
    pub const ALL: [(Bench, &'static str); 4] = [
        (Bench::Model, "Model"),
        (Bench::Sketch, "Sketch"),
        (Bench::Animate, "Animate"),
        (Bench::Script, "Script"),
    ];

    pub fn key(self) -> &'static str {
        match self {
            Bench::Model => "model",
            Bench::Sketch => "sketch",
            Bench::Animate => "animate",
            Bench::Script => "script",
        }
    }

    pub fn from_key(k: &str) -> Option<Self> {
        match k {
            "model" => Some(Bench::Model),
            "sketch" => Some(Bench::Sketch),
            "animate" => Some(Bench::Animate),
            "script" => Some(Bench::Script),
            _ => None,
        }
    }

    fn icon(self) -> LucideIcon {
        match self {
            Bench::Model => LucideIcon::Box,
            Bench::Sketch => LucideIcon::PenTool,
            Bench::Animate => LucideIcon::Film,
            Bench::Script => LucideIcon::Code,
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Bench::Model => "Drag part to move · Drag empty space to orbit · Shift-drag pan · Scroll zoom",
            Bench::Sketch => "Sketching on floor plane · Click Finish Sketch when done",
            Bench::Animate => "Move playhead, then edit a property or drag a part to set a keyframe",
            Bench::Script => "Write a Rhai script on the right and press Run (Cmd-Enter)",
        }
    }
}

fn kind_of(o: &Value) -> &str {
    o["kind"].as_str().unwrap_or("")
}

fn kind_icon(kind: &str) -> LucideIcon {
    match kind {
        "text" | "label" | "title" => LucideIcon::Type,
        "line" | "arrow" => LucideIcon::Spline,
        "circle" | "ellipse" => LucideIcon::Circle,
        "rect" => LucideIcon::Square,
        "ngon" => LucideIcon::Hexagon,
        "star" => LucideIcon::Star,
        "sphere" => LucideIcon::Circle,
        "cone" => LucideIcon::Triangle,
        "cylinder" => LucideIcon::Cylinder,
        _ => LucideIcon::Box,
    }
}

impl Studio {
    pub fn set_bench(&mut self, b: Bench) {
        if b == self.bench {
            return;
        }
        self.bench = b;
        self.edit = None;
        self.animate_edit = None;
        self.pending_bool = None;
        self.poly.clear();
        self.tool = if b == Bench::Sketch { Tool::Rect } else { Tool::Select };
        self.status = if b == Bench::Sketch {
            Tool::Rect.hint().to_string()
        } else {
            b.hint().to_string()
        };
    }

    fn active_cam_preset(&self) -> Option<&'static str> {
        let yaw = self.camera_f("yaw", 0.0);
        let tilt = self.camera_f("tilt", 35.264);
        let near = |a: f64, b: f64| (a - b).abs() < 0.5;
        if near(yaw, 0.0) && near(tilt, 35.264) {
            Some("iso")
        } else if near(yaw, 0.0) && near(tilt, 85.0) {
            Some("top")
        } else if near(yaw, 45.0) && near(tilt, 5.0) {
            Some("front")
        } else if near(yaw, 315.0) && near(tilt, 5.0) {
            Some("side")
        } else {
            None
        }
    }

    /// Full-height left sidebar: document header, search filter, and Layers tree.
    pub fn browser(&self, cx: &mut Context<Self>) -> Div {
        let name = self
            .path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "untitled.json".into());
        let stem = self
            .path
            .file_stem()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "untitled".into());

        let theme = UiTheme::read(cx).clone();
        let c = theme.colors;
        let header = div()
            .h(px(46.0))
            .flex_none()
            .px_3()
            .border_b_1()
            .border_color(c.sidebar_border)
            .flex()
            .items_center()
            .justify_between()
            .gap_1()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_xs()
                            .truncate()
                            .child(name),
                    )
                    .when(self.dirty, |d| {
                        d.child(div().size(px(7.0)).flex_none().rounded_full().bg(c.primary))
                    }),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_0p5()
                    .child(
                        Button::new("sb-undo")
                            .size(ButtonSize::IconXs)
                            .variant(ButtonVariant::Ghost)
                            .disabled(self.undo.is_empty())
                            .aria_label("Undo")
                            .child(lucide(LucideIcon::Undo2).size(px(13.)))
                            .anchored_tooltip(|_, cx| text_tooltip("Undo (Cmd-Z)".into(), cx))
                            .on_click(self.click(cx, |s| s.undo())),
                    )
                    .child(
                        Button::new("sb-redo")
                            .size(ButtonSize::IconXs)
                            .variant(ButtonVariant::Ghost)
                            .disabled(self.redo.is_empty())
                            .aria_label("Redo")
                            .child(lucide(LucideIcon::Redo2).size(px(13.)))
                            .anchored_tooltip(|_, cx| text_tooltip("Redo (Shift-Cmd-Z)".into(), cx))
                            .on_click(self.click(cx, |s| s.redo())),
                    )
                    .child(
                        Button::new("sb-reload")
                            .size(ButtonSize::IconXs)
                            .variant(ButtonVariant::Ghost)
                            .aria_label("Reload")
                            .child(lucide(LucideIcon::RotateCw).size(px(13.)))
                            .anchored_tooltip(|_, cx| text_tooltip("Reload from disk (Cmd-R)".into(), cx))
                            .on_click(self.click(cx, |s| s.reload())),
                    )
                    .child(
                        Button::new("sb-save")
                            .size(ButtonSize::Xs)
                            .variant(if self.dirty {
                                ButtonVariant::Default
                            } else {
                                ButtonVariant::Secondary
                            })
                            .aria_label("Save")
                            .child(lucide(LucideIcon::Save).size(px(12.)))
                            .label("Save")
                            .anchored_tooltip(|_, cx| text_tooltip("Save file (Cmd-S)".into(), cx))
                            .on_click(self.click(cx, |s| s.save())),
                    ),
            );

        let search_bar = div().px_2p5().pt_2().pb_1().child(
            Input::new(&self.search_input)
                .aria_label("Search objects")
                .w_full(),
        );

        let query = self.search_input.read(cx).value().trim().to_lowercase();
        let mut sketches = vec![];
        let mut bodies = vec![];
        let mut notes = vec![];
        for (i, o) in self.doc["objects"].as_array().into_iter().flatten().enumerate() {
            let id = o["id"].as_str().unwrap_or("");
            let kind = kind_of(o);
            if !query.is_empty()
                && !id.to_lowercase().contains(&query)
                && !kind.to_lowercase().contains(&query)
            {
                continue;
            }
            match kind {
                k if FLAT_KINDS_LOCAL.contains(&k) => sketches.push(i),
                "text" | "label" | "title" | "line" | "arrow" => notes.push(i),
                _ => bodies.push(i),
            }
        }

        let item = |i: usize, cx: &mut Context<Self>| {
            let o = &self.doc["objects"][i];
            let id = o["id"].as_str().unwrap_or("(unnamed)").to_string();
            let kind = kind_of(o).to_string();
            let sw = o["fill"].as_str().and_then(color_hex);
            let on = self.sel_obj == Some(i);
            let fg = if on { c.primary_foreground } else { c.sidebar_foreground };
            let muted = if on { c.primary_foreground.opacity(0.75) } else { c.muted_foreground };
            let lead: AnyElement = match sw {
                Some(hex) => div()
                    .size(px(10.0))
                    .flex_none()
                    .rounded(px(3.0))
                    .bg(rgb(hex))
                    .border_1()
                    .border_color(if on { c.primary_foreground } else { c.border })
                    .into_any_element(),
                None => lucide(kind_icon(&kind))
                    .size(px(13.))
                    .flex_none()
                    .text_color(if on { c.primary_foreground } else { c.muted_foreground })
                    .into_any_element(),
            };
            div()
                .id(sid(format!("obj-{i}")))
                .h(px(30.0))
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .rounded_md()
                .cursor_pointer()
                .bg(if on { c.primary } else { c.sidebar.opacity(0.) })
                .text_color(fg)
                .when(!on, |d| d.hover(move |s| s.bg(c.sidebar_accent)))
                .on_click(self.click(cx, move |s| {
                    s.sel_obj = Some(i);
                    s.inspector_tab = "object";
                }))
                .child(lead)
                .child(div().flex_1().min_w_0().text_xs().truncate().child(id))
                .child(div().text_size(px(10.5)).text_color(muted).child(kind))
        };

        let section = |title: &str, idx: &[usize], cx: &mut Context<Self>| {
            let mut d = div().flex().flex_col().gap_0p5().pt_2().child(
                div()
                    .px_1()
                    .pb_1()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(11.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(c.muted_foreground)
                            .child(title.to_uppercase()),
                    )
                    .child(Badge::count(idx.len(), 99).variant(BadgeVariant::Secondary)),
            );
            for &i in idx {
                d = d.child(item(i, cx));
            }
            d
        };

        let theme_for_add = theme.clone();
        let layers_header = div()
            .px_2p5()
            .pt_1p5()
            .pb_1()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(px(11.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(c.muted_foreground)
                    .child("LAYERS"),
            )
            .child(
                Menu::new(&self.add_menu, "Add object")
                    .trigger(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(lucide(LucideIcon::Plus).size(px(13.))),
                    )
                    .trigger_style_with(move |b| {
                        style_button(b, false, ButtonVariant::Ghost, ButtonSize::IconXs, &theme_for_add)
                    }),
            );

        let scene_active = self.inspector_tab == "scene" && self.sel_obj.is_none();
        let mut tree = div().flex().flex_col().px_2().pb_2().gap_0p5().child(
            div()
                .id("doc-root")
                .h(px(28.0))
                .px_2()
                .rounded_md()
                .flex()
                .items_center()
                .gap_1p5()
                .text_xs()
                .cursor_pointer()
                .bg(if scene_active { c.primary } else { c.sidebar_accent.opacity(0.6) })
                .text_color(if scene_active { c.primary_foreground } else { c.sidebar_foreground })
                .when(!scene_active, |d| d.hover(move |s| s.bg(c.sidebar_accent)))
                .on_click(self.click(cx, |s| {
                    s.sel_obj = None;
                    s.inspector_tab = "scene";
                }))
                .child(
                    lucide(LucideIcon::SlidersHorizontal)
                        .size(px(12.))
                        .text_color(if scene_active { c.primary_foreground } else { c.muted_foreground }),
                )
                .child(div().flex_1().truncate().child(format!("{stem} · Scene settings"))),
        );

        if !sketches.is_empty() {
            tree = tree.child(section("Sketches", &sketches, cx));
        }
        if !bodies.is_empty() {
            tree = tree.child(section("Bodies", &bodies, cx));
        }
        if !notes.is_empty() {
            tree = tree.child(section("Annotations", &notes, cx));
        }
        if sketches.is_empty() && bodies.is_empty() && notes.is_empty() {
            let empty_msg = if query.is_empty() {
                "No objects yet. Add a shape from the dock below."
            } else {
                "No matching objects."
            };
            tree = tree.child(div().px_2().py_3().text_xs().text_color(c.muted_foreground).child(empty_msg));
        }

        div()
            .w(px(248.0))
            .flex_none()
            .bg(c.sidebar)
            .text_color(c.sidebar_foreground)
            .border_r_1()
            .border_color(c.sidebar_border)
            .flex()
            .flex_col()
            .child(header)
            .child(search_bar)
            .child(layers_header)
            .child(ScrollArea::new("browser-scroll").flex_1().child(tree))
    }

    fn floating_hud_container(cx: &App) -> Div {
        let theme = UiTheme::read(cx);
        let c = theme.colors;
        div()
            .bg(c.popover)
            .text_color(c.popover_foreground)
            .border_1()
            .border_color(c.border)
            .rounded_xl()
            .shadow(theme.shadows.lg.to_vec())
            .p_1()
            .flex()
            .items_center()
            .gap_1()
    }

    fn camera_hud(&self, cx: &mut Context<Self>) -> Div {
        let mut cam_group = ToggleGroup::new("cam-presets")
            .segmented(true)
            .aria_label("Camera view presets");
        if let Some(active) = self.active_cam_preset() {
            cam_group = cam_group.value([active]);
        }
        for (val, lbl) in [
            ("iso", "Iso"),
            ("top", "Top"),
            ("front", "Front"),
            ("side", "Side"),
        ] {
            cam_group = cam_group.item(ToggleGroupItem::new(sid(format!("cam-{val}")), val).child(lbl));
        }
        cam_group = cam_group.on_change(cx.listener(|s, vals: &[SharedString], _, cx| {
            if let Some(first) = vals.first() {
                match first.as_ref() {
                    "iso" => s.view_preset(0.0, 35.264),
                    "top" => s.view_preset(0.0, 85.0),
                    "front" => s.view_preset(45.0, 5.0),
                    "side" => s.view_preset(315.0, 5.0),
                    _ => {}
                }
                cx.notify();
            }
        }));

        Self::floating_hud_container(cx)
            .child(cam_group)
            .child(Separator::new("cam-sep").vertical().h(px(18.)).mx_0p5())
            .child(
                Toggle::new("cam-grid")
                    .size(ToggleSize::Sm)
                    .variant(ToggleVariant::Outline)
                    .pressed(self.show_grid)
                    .aria_label("Toggle floor grid")
                    .child(lucide(LucideIcon::Grid3x3).size(px(13.)))
                    .child("Grid")
                    .anchored_tooltip(|_, cx| text_tooltip("Toggle isometric floor grid".into(), cx))
                    .on_change(cx.listener(|s, v: &bool, _, cx| {
                        s.show_grid = *v;
                        cx.notify();
                    })),
            )
    }

    fn workspace_hud(&self, cx: &mut Context<Self>) -> Div {
        let mut ws_group = ToggleGroup::new("bench-switch")
            .segmented(true)
            .aria_label("Workspace mode")
            .value([self.bench.key()]);
        for (b, label) in Bench::ALL {
            ws_group = ws_group.item(
                ToggleGroupItem::new(sid(format!("ws-{}", b.key())), b.key())
                    .aria_label(label)
                    .child(lucide(b.icon()).size(px(13.)))
                    .child(label),
            );
        }
        ws_group = ws_group.on_change(cx.listener(|s, vals: &[SharedString], _, cx| {
            if let Some(first) = vals.first()
                && let Some(b) = Bench::from_key(first.as_ref())
            {
                s.set_bench(b);
                cx.notify();
            }
        }));

        Self::floating_hud_container(cx).child(ws_group)
    }

    fn bottom_dock(&self, cx: &mut Context<Self>) -> Div {
        let c = UiTheme::read(cx).colors;
        let sel = self.sel_obj;
        let sel_flat = sel.is_some_and(|i| is_flat(&self.doc["objects"][i]));
        let sel_prism = sel.is_some_and(|i| kind_of(&self.doc["objects"][i]) == "prism");
        let has_sel = sel.is_some();
        let zoom_pct = format!("{:.0}%", self.camera_f("zoom", 1.0) * 100.0);

        let mut dock = Self::floating_hud_container(cx).px_2().py_1().flex_wrap();
        match self.bench {
            Bench::Model => {
                let i = sel.unwrap_or(0);
                dock = dock
                    .child(
                        Button::new("dock-select")
                            .size(ButtonSize::IconSm)
                            .variant(if self.tool == Tool::Select {
                                ButtonVariant::Default
                            } else {
                                ButtonVariant::Ghost
                            })
                            .aria_label("Select tool")
                            .child(lucide(LucideIcon::MousePointer).size(px(14.)))
                            .anchored_tooltip(|_, cx| text_tooltip("Select and drag parts".into(), cx))
                            .on_click(self.click(cx, |s| s.set_tool(Tool::Select))),
                    )
                    .child(
                        Button::new("dock-sketch")
                            .size(ButtonSize::Sm)
                            .variant(ButtonVariant::Ghost)
                            .child(lucide(LucideIcon::PenTool).size(px(13.)))
                            .label("Sketch")
                            .anchored_tooltip(|_, cx| text_tooltip("Draw a 2D sketch on the floor".into(), cx))
                            .on_click(self.click(cx, |s| s.set_bench(Bench::Sketch))),
                    )
                    .child(Separator::new("dock-m-sep1").vertical().h(px(18.)).mx_0p5());

                for (kind, label, icon) in [
                    ("cuboid", "Box", LucideIcon::Box),
                    ("cube", "Cube", LucideIcon::Square),
                    ("cylinder", "Cylinder", LucideIcon::Cylinder),
                    ("cone", "Cone", LucideIcon::Triangle),
                    ("sphere", "Sphere", LucideIcon::Circle),
                    ("text", "Text", LucideIcon::Type),
                ] {
                    dock = dock.child(
                        Button::new(sid(format!("dock-add-{kind}")))
                            .size(ButtonSize::Sm)
                            .variant(ButtonVariant::Ghost)
                            .child(lucide(icon).size(px(13.)))
                            .label(label)
                            .anchored_tooltip(move |_, cx| {
                                text_tooltip(format!("Add {label} to scene").into(), cx)
                            })
                            .on_click(self.click(cx, move |s| {
                                s.add_object(kind);
                                s.inspector_tab = "object";
                            })),
                    );
                }

                if has_sel {
                    dock = dock.child(Separator::new("dock-m-sep2").vertical().h(px(18.)).mx_0p5());
                    if sel_flat {
                        let pend = self.pending_bool;
                        dock = dock
                            .child(
                                Button::new("dock-ext")
                                    .size(ButtonSize::Sm)
                                    .variant(ButtonVariant::Secondary)
                                    .child(lucide(LucideIcon::ArrowUp).size(px(13.)))
                                    .label("Extrude")
                                    .on_click(self.click(cx, move |s| s.extrude(i, 60.0))),
                            )
                            .child(
                                Button::new("dock-union")
                                    .size(ButtonSize::IconSm)
                                    .variant(if pend == Some((i, "union")) {
                                        ButtonVariant::Default
                                    } else {
                                        ButtonVariant::Ghost
                                    })
                                    .aria_label("Union with sketch")
                                    .child(lucide(LucideIcon::Combine).size(px(14.)))
                                    .anchored_tooltip(|_, cx| text_tooltip("Union with another flat sketch".into(), cx))
                                    .on_click(self.click(cx, move |s| s.begin_boolean(i, "union"))),
                            )
                            .child(
                                Button::new("dock-cut")
                                    .size(ButtonSize::IconSm)
                                    .variant(if pend == Some((i, "minus")) {
                                        ButtonVariant::Default
                                    } else {
                                        ButtonVariant::Ghost
                                    })
                                    .aria_label("Cut with sketch")
                                    .child(lucide(LucideIcon::Scissors).size(px(14.)))
                                    .anchored_tooltip(|_, cx| text_tooltip("Cut with another flat sketch".into(), cx))
                                    .on_click(self.click(cx, move |s| s.begin_boolean(i, "minus"))),
                            )
                            .child(
                                Button::new("dock-int")
                                    .size(ButtonSize::Sm)
                                    .variant(if pend == Some((i, "intersect")) {
                                        ButtonVariant::Default
                                    } else {
                                        ButtonVariant::Ghost
                                    })
                                    .label("Intersect")
                                    .on_click(self.click(cx, move |s| s.begin_boolean(i, "intersect"))),
                            );
                    } else if sel_prism {
                        dock = dock.child(
                            Button::new("dock-edit-sk")
                                .size(ButtonSize::Sm)
                                .variant(ButtonVariant::Secondary)
                                .child(lucide(LucideIcon::PenTool).size(px(13.)))
                                .label("Edit sketch")
                                .on_click(self.click(cx, move |s| s.edit_sketch(i))),
                        );
                    }
                    dock = dock
                        .child(
                            Button::new("dock-dup")
                                .size(ButtonSize::IconSm)
                                .variant(ButtonVariant::Ghost)
                                .aria_label("Duplicate object")
                                .child(lucide(LucideIcon::Copy).size(px(13.)))
                                .anchored_tooltip(|_, cx| text_tooltip("Duplicate selected object".into(), cx))
                                .on_click(self.click(cx, move |s| s.duplicate_object(i))),
                        )
                        .child(
                            Button::new("dock-del")
                                .size(ButtonSize::IconSm)
                                .variant(ButtonVariant::Ghost)
                                .aria_label("Delete object")
                                .child(lucide(LucideIcon::Trash2).size(px(13.)).text_color(c.destructive))
                                .anchored_tooltip(|_, cx| text_tooltip("Delete selected object".into(), cx))
                                .on_click(self.click(cx, move |s| s.delete_object(i))),
                        );
                }
            }
            Bench::Sketch => {
                for (t, icon, label) in [
                    (Tool::Select, LucideIcon::MousePointer, "Select"),
                    (Tool::Rect, LucideIcon::Square, "Rect"),
                    (Tool::Circle, LucideIcon::Circle, "Circle"),
                    (Tool::Ngon, LucideIcon::Hexagon, "Polygon"),
                    (Tool::Star, LucideIcon::Star, "Star"),
                    (Tool::Polygon, LucideIcon::Spline, "Free shape"),
                ] {
                    dock = dock.child(
                        Button::new(sid(format!("dock-sk-{label}")))
                            .size(ButtonSize::Sm)
                            .variant(if self.tool == t {
                                ButtonVariant::Default
                            } else {
                                ButtonVariant::Ghost
                            })
                            .child(lucide(icon).size(px(13.)))
                            .label(label)
                            .on_click(self.click(cx, move |s| s.set_tool(t))),
                    );
                }
                let snap_label = match self.snap as i32 {
                    0 => "Snap off",
                    5 => "Snap 5",
                    10 => "Snap 10",
                    25 => "Snap 25",
                    _ => "Snap 50",
                };
                dock = dock
                    .child(Separator::new("dock-sk-sep").vertical().h(px(18.)).mx_0p5())
                    .child(
                        Toggle::new("dock-snap")
                            .size(ToggleSize::Sm)
                            .variant(ToggleVariant::Outline)
                            .pressed(self.snap > 0.0)
                            .child(snap_label)
                            .anchored_tooltip(|_, cx| text_tooltip("Cycle floor snap grid size".into(), cx))
                            .on_change(cx.listener(|s, _, _, cx| {
                                s.snap = match s.snap as i32 {
                                    0 => 5.0,
                                    5 => 10.0,
                                    10 => 25.0,
                                    25 => 50.0,
                                    _ => 0.0,
                                };
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("dock-finish")
                            .size(ButtonSize::Sm)
                            .variant(ButtonVariant::Default)
                            .label("Finish Sketch")
                            .on_click(self.click(cx, |s| s.set_bench(Bench::Model))),
                    );
            }
            Bench::Animate => {
                dock = dock.child(self.animate_dock_items(cx));
            }
            Bench::Script => {
                dock = dock.child(self.script_dock_items(cx));
            }
        }

        dock = dock
            .child(Separator::new("dock-zoom-sep").vertical().h(px(18.)).mx_0p5())
            .child(
                Button::new("dock-zoom-reset")
                    .size(ButtonSize::Xs)
                    .variant(ButtonVariant::Ghost)
                    .label(zoom_pct)
                    .anchored_tooltip(|_, cx| text_tooltip("Reset camera zoom to 100%".into(), cx))
                    .on_click(self.click(cx, |s| s.set_camera("zoom", json!(1)))),
            );

        dock
    }

    pub fn viewport(&self, cx: &mut Context<Self>) -> Div {
        let c = UiTheme::read(cx).colors;
        let preview = match &self.image {
            Some(im) => img(im.clone()).size_full().object_fit(ObjectFit::Contain).into_any_element(),
            None => div().text_xs().text_color(c.muted_foreground).child("nothing to show yet").into_any_element(),
        };

        let mut stage = div()
            .id("canvas")
            .relative()
            .flex_1()
            .min_h(px(0.0))
            .min_w(px(240.0))
            .bg(c.background)
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                window.focus(&this.focus, cx);
                this.canvas_down(ev);
                cx.notify();
            }))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                if this.sketching.is_some() {
                    this.sketch_move(ev);
                    cx.notify();
                } else if this.drag.is_some() {
                    this.canvas_move(ev);
                    cx.notify();
                } else if this.nav.is_some() {
                    this.nav_move(ev);
                    cx.notify();
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, ev: &MouseUpEvent, _, cx| {
                if this.sketching.is_some() {
                    this.sketch_up(ev);
                }
                this.drag = None;
                this.nav = None;
                cx.notify();
            }))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, ev: &MouseUpEvent, _, cx| {
                if this.sketching.is_some() {
                    this.sketch_up(ev);
                }
                this.drag = None;
                this.nav = None;
                cx.notify();
            }))
            .on_scroll(cx.listener(|this, ev: &ScrollEvent, _, cx| {
                this.zoom_by(f32::from(ev.delta.pixel_delta(px(16.0)).y));
                cx.notify();
            }))
            .child(probe(self.canvas_bounds.clone()))
            .child(preview)
            .child(self.overlay_element())
            .child(
                div()
                    .absolute()
                    .top_3()
                    .left_3()
                    .right_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(self.camera_hud(cx))
                    .child(div().flex_1())
                    .child(self.workspace_hud(cx))
                    .child(div().flex_1()),
            )
            .child(
                div()
                    .absolute()
                    .bottom_3()
                    .left_3()
                    .right_3()
                    .flex()
                    .justify_center()
                    .child(self.bottom_dock(cx)),
            );

        if let Some(err) = &self.error {
            stage = stage.child(
                div()
                    .absolute()
                    .top(px(58.0))
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .child(
                        div().max_w(px(480.0)).child(
                            Alert::new("vp-err")
                                .variant(AlertVariant::Destructive)
                                .title("Scene error")
                                .description(err.clone()),
                        ),
                    ),
            );
        } else if let Some((_, op)) = self.pending_bool {
            stage = stage.child(
                div()
                    .absolute()
                    .top(px(58.0))
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .child(
                        div().max_w(px(460.0)).child(
                            Alert::new("vp-bool")
                                .variant(AlertVariant::Info)
                                .title(format!("Boolean {op}"))
                                .description("Click another flat sketch on the canvas to combine, or Esc to cancel."),
                        ),
                    ),
            );
        }

        let mut col = div()
            .flex_1()
            .min_w(px(240.0))
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .child(stage)
            .child(self.transport(cx));
        if self.bench == Bench::Animate {
            col = col.child(self.dopesheet(cx));
        }
        col
    }

    /// Play / rewind, the time read-out, interactive scrubber, and status readout.
    fn transport(&self, cx: &mut Context<Self>) -> Div {
        let c = UiTheme::read(cx).colors;
        let dur = self.fig.as_ref().map_or(0.0, |f| f.duration);
        let hint = if self.bench == Bench::Sketch {
            self.tool.hint().to_string()
        } else {
            self.status.clone()
        };
        div()
            .flex_none()
            .h(px(38.0))
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .bg(c.card)
            .text_color(c.card_foreground)
            .border_t_1()
            .border_color(c.border)
            .child(
                Button::new("rewind")
                    .size(ButtonSize::IconXs)
                    .variant(ButtonVariant::Ghost)
                    .aria_label("Rewind to start")
                    .child(lucide(LucideIcon::SkipBack).size(px(13.)))
                    .anchored_tooltip(|_, cx| text_tooltip("Rewind (Home)".into(), cx))
                    .on_click(self.click(cx, |s| {
                        s.time = 0.0;
                        s.playing = false;
                    })),
            )
            .child(
                Button::new("play")
                    .size(ButtonSize::Xs)
                    .variant(if self.playing {
                        ButtonVariant::Default
                    } else {
                        ButtonVariant::Secondary
                    })
                    .child(
                        lucide(if self.playing {
                            LucideIcon::Pause
                        } else {
                            LucideIcon::Play
                        })
                        .size(px(12.)),
                    )
                    .label(if self.playing { "Pause" } else { "Play" })
                    .anchored_tooltip(|_, cx| text_tooltip("Play / Pause (Space)".into(), cx))
                    .on_click(self.click(cx, |s| s.toggle_play())),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(c.muted_foreground)
                    .w(px(90.0))
                    .flex_none()
                    .child(format!("{:.2} / {:.2} s", self.time, dur)),
            )
            .child(div().flex_1().child(self.scrubber(cx)))
            .child(
                div()
                    .max_w(px(210.0))
                    .text_size(px(11.0))
                    .text_color(c.muted_foreground)
                    .truncate()
                    .child(hint),
            )
    }

    /// Full-height right panel: top Preview + Export header and workspace-specific body.
    pub fn right_panel(&self, cx: &mut Context<Self>) -> Div {
        let w = if self.bench == Bench::Script { 520.0 } else { 310.0 };
        let theme = UiTheme::read(cx).clone();
        let c = theme.colors;
        let theme_for_menu = theme.clone();
        let header = div()
            .h(px(46.0))
            .flex_none()
            .px_3()
            .border_b_1()
            .border_color(c.border)
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                Button::new("hdr-preview")
                    .size(ButtonSize::Sm)
                    .variant(if self.playing {
                        ButtonVariant::Default
                    } else {
                        ButtonVariant::Secondary
                    })
                    .child(
                        lucide(if self.playing {
                            LucideIcon::Pause
                        } else {
                            LucideIcon::Play
                        })
                        .size(px(13.)),
                    )
                    .label(if self.playing { "Pause" } else { "Preview" })
                    .on_click(self.click(cx, |s| s.toggle_play())),
            )
            .child(
                Menu::new(&self.export_menu, "Export")
                    .trigger(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(lucide(LucideIcon::Download).size(px(13.)))
                            .child("Export")
                            .child(lucide(LucideIcon::ChevronDown).size(px(12.))),
                    )
                    .trigger_style_with(move |b| {
                        style_button(b, false, ButtonVariant::Default, ButtonSize::Sm, &theme_for_menu)
                    }),
            );

        let body: AnyElement = match self.bench {
            Bench::Script => self.script_panel(cx).into_any_element(),
            Bench::Animate => ScrollArea::new("anim-scroll")
                .flex_1()
                .p_3()
                .child(self.animate_panel(cx))
                .into_any_element(),
            _ => self.inspector(cx).into_any_element(),
        };

        div()
            .w(px(w))
            .flex_none()
            .bg(c.card)
            .text_color(c.card_foreground)
            .border_l_1()
            .border_color(c.border)
            .flex()
            .flex_col()
            .child(header)
            .child(body)
    }
}

const FLAT_KINDS_LOCAL: &[&str] = crate::sketch::FLAT_KINDS;
