//! Rough Animations Studio: a GPU-rendered (GPUI / Metal) editor and viewer for scene specs.
//!
//! ```sh
//! cargo run --release --features studio --bin studio [figure.json]
//! ```
//!
//! The file is the same JSON a browser figure uses (`src/spec.rs`). The window shows the scene
//! at any moment of its timeline; you can play it, scrub it, click or drag parts on the canvas,
//! edit every property in the inspector, add and reorder timeline steps, and export PNG / MP4.
//! Edits are undoable and written back to the file with Cmd-S.

mod bench;
mod doc;
mod keyframes;
mod overlay;
mod script;
mod sketch;
#[allow(dead_code, unused_imports)]
mod ui;

use bench::Bench;
use doc::*;
use gpui::{
    AnyElement, App, Bounds, ClickEvent, Context, Div, ElementId, Entity, FocusHandle,
    Focusable as _, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ObjectFit, Pixels, Point, RenderImage, SharedString, Stateful, Window,
    WindowBounds, WindowOptions, canvas, div, img, prelude::*, px, rgb, size,
};
use gpui_icons::{LucideAssetSource, LucideIcon, lucide};
use rough_animations::api::Stage;
use rough_animations::spec::{Built, Spec};
use rough_animations::world::arena::Id;
use serde_json::{Value, json};
use sketch::{Sketching, Tool, is_flat};
use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;
use ui::app::AppConfig;
use ui::badge::{Badge, BadgeVariant};
use ui::button::{Button, ButtonSize, ButtonVariant};
use ui::input::{InputEvent, InputState};
use ui::menu::{MenuItem, MenuState};
use ui::scroll_area::ScrollArea;
use ui::separator::Separator;
use ui::switch::Switch;
use ui::tabs::{Tab, Tabs, TabsSize};
use ui::theme::{UiTheme, follow_system};
use ui::tooltip::{AnchoredTooltip as _, text_tooltip};

// ---- editing model ----------------------------------------------------------------------

/// Which part of the document a field lives in.
#[derive(Clone, PartialEq, Debug)]
enum Where {
    Root,
    Obj(usize),
    Step(usize),
}

#[derive(Clone, PartialEq, Debug)]
enum Seg {
    K(String),
    I(usize),
}

type Path = Vec<Seg>;

fn locate<'a>(doc: &'a mut Value, w: &Where, path: &[Seg]) -> Option<&'a mut Value> {
    let mut cur = match w {
        Where::Root => doc,
        Where::Obj(i) => doc.get_mut("objects")?.get_mut(*i)?,
        Where::Step(i) => doc.get_mut("timeline")?.get_mut(*i)?,
    };
    for s in path {
        cur = match s {
            Seg::K(k) => cur.get_mut(k.as_str())?,
            Seg::I(i) => cur.get_mut(*i)?,
        };
    }
    Some(cur)
}

fn path_key(w: &Where, path: &[Seg]) -> String {
    let mut s = match w {
        Where::Root => "r".to_string(),
        Where::Obj(i) => format!("o{i}"),
        Where::Step(i) => format!("s{i}"),
    };
    for p in path {
        match p {
            Seg::K(k) => s.push_str(&format!(".{k}")),
            Seg::I(i) => s.push_str(&format!("[{i}]")),
        }
    }
    s
}

struct Edit {
    w: Where,
    path: Path,
    buf: String,
    numeric: bool,
}

struct Drag {
    last: (f32, f32),
}

/// Moving the camera: orbit (turn and tilt) or pan, from the last pointer position.
struct Nav {
    pan: bool,
    last: Point<Pixels>,
}

/// A built stage plus what we need to draw and pick on it.
struct Fig {
    stage: Stage,
    names: Vec<(Id, String)>,
    ratio: f32,
    duration: f32,
    w: f32,
    h: f32,
}

/// A file as the studio edits it: the sequential steps stay in `timeline`, the script text moves
/// out of the document into the editor.
fn from_file(mut v: Value) -> (Value, String) {
    let script = v["studio"]["script"].as_str().unwrap_or("").to_string();
    if let Some(steps) = v["studio"].as_object_mut().and_then(|s| s.remove("steps")) {
        v["timeline"] = steps;
    }
    if let Some(s) = v["studio"].as_object_mut() {
        s.remove("script");
    }
    (v, script)
}

fn build_fig(doc: &Value, ratio: f32) -> Result<Fig, String> {
    let text = keyframes::for_engine(doc).to_string();
    catch_unwind(AssertUnwindSafe(|| {
        let spec = Spec::parse(&text)?;
        let Built { stage, names } = spec.build_at(ratio)?;
        let duration = stage.duration();
        Ok(Fig { stage, names, ratio, duration, w: spec.width, h: spec.height })
    }))
    .unwrap_or_else(|_| Err("the engine could not draw this scene".to_string()))
}

struct Studio {
    doc: Value,
    path: PathBuf,
    undo: Vec<Value>,
    redo: Vec<Value>,
    dirty: bool,
    version: u64,

    sel_obj: Option<usize>,
    sel_step: Option<usize>,
    edit: Option<Edit>,
    animate_edit: Option<(String, &'static str, Option<usize>, String)>,
    inspector_tab: &'static str,
    palette_open: Option<String>,

    time: f32,
    playing: bool,
    scrubbing: bool,
    last_tick: Option<Instant>,

    fig: Option<Fig>,
    built_version: Option<u64>,
    shown: Option<(u64, u32, u32)>,
    image: Option<Arc<RenderImage>>,
    first_build: bool,
    error: Option<String>,
    status: String,

    drag: Option<Drag>,
    nav: Option<Nav>,
    tool: Tool,
    sketching: Option<Sketching>,
    poly: Vec<(f32, f32)>,
    snap: f64,
    show_grid: bool,
    pending_bool: Option<(usize, &'static str)>,
    canvas_bounds: Rc<Cell<Bounds<Pixels>>>,
    track_bounds: Rc<Cell<Bounds<Pixels>>>,
    focus: FocusHandle,
    search_input: Entity<InputState>,
    export_menu: Entity<MenuState>,
    add_menu: Entity<MenuState>,

    bench: Bench,
    autokey: bool,
    sel_key: Option<usize>,
    script: String,
    cursor: usize,
    script_scroll: usize,
    script_out: Vec<(String, bool)>,
    script_bounds: Rc<Cell<Bounds<Pixels>>>,
    script_focused: bool,
    script_dirty: bool,
}

// ---- small UI helpers -------------------------------------------------------------------

fn heading(text: &str, cx: &App) -> Div {
    let c = UiTheme::read(cx).colors;
    div()
        .text_size(px(11.0))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(c.muted_foreground)
        .pt_1p5()
        .pb_0p5()
        .child(text.to_uppercase())
}

fn sid(s: String) -> ElementId {
    ElementId::Name(SharedString::from(s))
}

fn fmt_num(v: f64) -> String {
    if v.fract() == 0.0 {
        format!("{}", v as i64)
    } else {
        format!("{v:.3}").trim_end_matches('0').to_string()
    }
}

fn probe(cell: Rc<Cell<Bounds<Pixels>>>) -> impl IntoElement {
    canvas(move |b, _, _| cell.set(b), |_, _, _, _| {})
        .absolute()
        .top_0()
        .left_0()
        .size_full()
}

impl Studio {
    fn new(path: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (doc, status) = match std::fs::read_to_string(&path) {
            Ok(s) => match serde_json::from_str::<Value>(&s) {
                Ok(v) => (v, format!("opened {}", path.display())),
                Err(e) => (
                    default_doc(),
                    format!("{} is not valid JSON ({e}); starting fresh", path.display()),
                ),
            },
            Err(_) => (default_doc(), format!("new figure; Cmd-S saves {}", path.display())),
        };
        let (doc, script) = from_file(doc);

        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder("Search objects..."));
        cx.subscribe(&search_input, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();

        let weak_exp = cx.weak_entity();
        let weak_mp4 = cx.weak_entity();
        let export_menu = cx.new(|cx| {
            MenuState::new(
                [
                    MenuItem::new("exp-png", "Export PNG")
                        .icon(LucideIcon::Download)
                        .description("Render current figure as PNG")
                        .on_click(move |_, _, cx| {
                            weak_exp
                                .update(cx, |s, cx| {
                                    s.export("png", cx);
                                    cx.notify();
                                })
                                .ok();
                        }),
                    MenuItem::new("exp-mp4", "Export MP4")
                        .icon(LucideIcon::Film)
                        .description("Render animation timeline to video")
                        .on_click(move |_, _, cx| {
                            weak_mp4
                                .update(cx, |s, cx| {
                                    s.export("mp4", cx);
                                    cx.notify();
                                })
                                .ok();
                        }),
                ],
                cx,
            )
        });

        let weak_studio = cx.weak_entity();
        let add_menu = cx.new(|cx| {
            let mut items = Vec::new();
            for (kind, label, icon) in [
                ("cuboid", "Box", LucideIcon::Box),
                ("cube", "Cube", LucideIcon::Square),
                ("cylinder", "Cylinder", LucideIcon::Cylinder),
                ("cone", "Cone", LucideIcon::Triangle),
                ("sphere", "Sphere", LucideIcon::Circle),
                ("text", "Text", LucideIcon::Type),
            ] {
                let w = weak_studio.clone();
                items.push(
                    MenuItem::new(sid(format!("m-add-{kind}")), label)
                        .icon(icon)
                        .on_click(move |_, _, cx| {
                            w.update(cx, |s, cx| {
                                s.add_object(kind);
                                s.inspector_tab = "object";
                                cx.notify();
                            })
                            .ok();
                        }),
                );
            }
            let w_sk = weak_studio.clone();
            items.push(MenuItem::separator());
            items.push(
                MenuItem::new("m-add-sketch", "Draw 2D Sketch")
                    .icon(LucideIcon::PenTool)
                    .on_click(move |_, _, cx| {
                        w_sk.update(cx, |s, cx| {
                            s.set_bench(Bench::Sketch);
                            cx.notify();
                        })
                        .ok();
                    }),
            );
            MenuState::new(items, cx)
        });

        let sel_obj = doc["objects"].as_array().and_then(|a| (!a.is_empty()).then_some(0));

        Studio {
            doc,
            path,
            undo: vec![],
            redo: vec![],
            dirty: false,
            version: 0,
            sel_obj,
            sel_step: None,
            edit: None,
            animate_edit: None,
            inspector_tab: if sel_obj.is_some() { "object" } else { "scene" },
            palette_open: None,
            time: 0.0,
            playing: false,
            scrubbing: false,
            last_tick: None,
            fig: None,
            built_version: None,
            shown: None,
            image: None,
            first_build: true,
            error: None,
            status,
            drag: None,
            nav: None,
            tool: Tool::Select,
            sketching: None,
            poly: vec![],
            snap: 10.0,
            show_grid: true,
            pending_bool: None,
            canvas_bounds: Rc::new(Cell::new(Bounds::default())),
            track_bounds: Rc::new(Cell::new(Bounds::default())),
            focus: cx.focus_handle(),
            search_input,
            export_menu,
            add_menu,
            bench: Bench::Model,
            autokey: true,
            sel_key: None,
            script,
            cursor: 0,
            script_scroll: 0,
            script_out: vec![],
            script_bounds: Rc::new(Cell::new(Bounds::default())),
            script_focused: false,
            script_dirty: false,
        }
    }

    // ---- document mutation ----

    fn mutate_with<R>(&mut self, record: bool, f: impl FnOnce(&mut Value) -> R) -> R {
        if record {
            self.undo.push(self.doc.clone());
            if self.undo.len() > 200 {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
        let r = f(&mut self.doc);
        self.version += 1;
        self.dirty = true;
        r
    }

    fn mutate<R>(&mut self, f: impl FnOnce(&mut Value) -> R) -> R {
        self.mutate_with(true, f)
    }

    fn set_value(&mut self, w: &Where, path: &[Seg], v: Value) {
        self.mutate(|d| {
            if let Some(slot) = locate(d, w, path) {
                *slot = v;
            }
        });
    }

    fn remove_key(&mut self, w: &Where, key: &str) {
        self.mutate(|d| {
            if let Some(m) = locate(d, w, &[]).and_then(Value::as_object_mut) {
                m.shift_remove(key);
            }
        });
    }

    fn add_key(&mut self, w: &Where, key: &str, v: Value) {
        self.mutate(|d| {
            if let Some(m) = locate(d, w, &[]).and_then(Value::as_object_mut) {
                m.insert(key.to_string(), v);
            }
        });
    }

    fn nudge(&mut self, w: &Where, path: &[Seg], key: &str, op: &str, dir: f64) {
        let step = step_size(key, op) * dir;
        let unit = key == "opacity" || (key == "to" && op == "opacity_to");
        self.mutate(|d| {
            if let Some(slot) = locate(d, w, path) {
                if let Some(x) = slot.as_f64() {
                    let mut n = x + step;
                    if !signed(key) && !(key == "to" && matches!(op, "move_to" | "rotate_to")) {
                        n = n.max(0.0);
                    }
                    if unit {
                        n = n.clamp(0.0, 1.0);
                    }
                    *slot = num(n);
                }
            }
        });
    }

    fn undo(&mut self) {
        if let Some(prev) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.doc, prev));
            self.after_history();
        }
    }

    fn redo(&mut self) {
        if let Some(next) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.doc, next));
            self.after_history();
        }
    }

    fn after_history(&mut self) {
        self.version += 1;
        self.dirty = true;
        self.edit = None;
        self.animate_edit = None;
        let n = self.doc["objects"].as_array().map_or(0, Vec::len);
        let s = self.doc["timeline"].as_array().map_or(0, Vec::len);
        self.sel_obj = self.sel_obj.filter(|i| *i < n);
        self.sel_step = self.sel_step.filter(|i| *i < s);
    }

    /// The document as written to disk: a plain figure (the merged timeline) that the browser
    /// components can play, with what only the studio understands kept under `studio`.
    fn file_doc(&self) -> Value {
        let mut d = keyframes::for_engine(&self.doc);
        if !d["studio"].is_object() {
            d["studio"] = json!({});
        }
        d["studio"]["steps"] = self.doc["timeline"].clone();
        if !self.script.is_empty() {
            d["studio"]["script"] = json!(self.script);
        }
        if d["studio"].as_object().is_some_and(|m| m.is_empty()) {
            d.as_object_mut().map(|m| m.shift_remove("studio"));
        }
        d
    }

    fn save(&mut self) {
        let text = serde_json::to_string_pretty(&self.file_doc()).unwrap_or_default();
        match std::fs::write(&self.path, text + "\n") {
            Ok(()) => {
                self.dirty = false;
                self.status = format!("saved {}", self.path.display());
            }
            Err(e) => self.status = format!("could not save: {e}"),
        }
    }

    fn reload(&mut self) {
        match std::fs::read_to_string(&self.path)
            .map_err(|e| e.to_string())
            .and_then(|s| serde_json::from_str::<Value>(&s).map_err(|e| e.to_string()))
        {
            Ok(v) => {
                let (v, script) = from_file(v);
                self.script = script;
                self.cursor = 0;
                self.mutate(|d| *d = v);
                self.dirty = false;
                self.after_history();
                self.status = format!("reloaded {}", self.path.display());
            }
            Err(e) => self.status = format!("could not reload: {e}"),
        }
    }

    // ---- objects and steps ----

    fn add_object(&mut self, kind: &str) {
        let id = unique_id(&self.doc, kind);
        let oi = self.mutate(|d| {
            let a = d["objects"].as_array_mut().unwrap();
            a.push(template(kind, &id));
            a.len() - 1
        });
        self.sel_obj = Some(oi);
        self.inspector_tab = "object";
        self.after_new_object(&id);
        self.status = format!("added {id}");
    }

    /// Give a freshly added object its appear event (staggered so a model builds up one part
    /// after another) and select it.
    fn after_new_object(&mut self, id: &str) {
        let kind = self.doc["objects"]
            .as_array()
            .and_then(|a| a.iter().find(|o| o["id"].as_str() == Some(id)))
            .and_then(|o| o["kind"].as_str())
            .unwrap_or("")
            .to_string();
        let op = if matches!(kind.as_str(), "text" | "label" | "title") {
            "write"
        } else {
            "create"
        };
        let events = keyframes::keys(&self.doc).iter().filter(|k| k["prop"] == "event").count();
        let t = (events as f64 * 0.3).min(6.0);
        let k = self.mutate_with(false, |d| keyframes::set_event(d, id, op, t));
        self.sel_key = Some(k);
    }

    /// Forget every timeline step that refers to the object `id`.
    fn drop_steps_for(&mut self, id: &str) {
        self.mutate_with(false, |d| {
            if let Some(keys) = d["studio"]["keys"].as_array_mut() {
                keys.retain(|k| k["id"].as_str() != Some(id));
            }
            if let Some(steps) = d["timeline"].as_array_mut() {
                steps.retain(|s| s["target"].as_str() != Some(id));
                for s in steps.iter_mut() {
                    if let Some(t) = s["targets"].as_array_mut() {
                        t.retain(|x| x.as_str() != Some(id));
                    }
                }
            }
        });
    }

    fn delete_object(&mut self, i: usize) {
        let Some(id) = self.doc["objects"][i]["id"].as_str().map(String::from) else { return };
        self.mutate(|d| {
            if let Some(a) = d["objects"].as_array_mut() {
                a.remove(i);
            }
        });
        self.drop_steps_for(&id);
        self.sel_obj = None;
        self.sel_step = None;
        self.status = format!("deleted {id}");
    }

    fn duplicate_object(&mut self, i: usize) {
        let Some(mut o) = self.doc["objects"].get(i).cloned() else { return };
        let kind = o["kind"].as_str().unwrap_or("obj").to_string();
        let id = unique_id(&self.doc, &kind);
        o["id"] = json!(id);
        for key in ["at", "base_at"] {
            if let Some(x) = o[key][0].as_f64() {
                o[key][0] = num(x + 40.0);
            }
        }
        let oi = self.mutate(|d| {
            let a = d["objects"].as_array_mut().unwrap();
            a.push(o);
            a.len() - 1
        });
        self.sel_obj = Some(oi);
        self.inspector_tab = "object";
        self.after_new_object(&id);
    }

    fn add_step(&mut self, op: &str) {
        let ids = object_ids(&self.doc);
        let target = self
            .sel_obj
            .and_then(|i| ids.get(i).cloned())
            .or_else(|| ids.first().cloned())
            .unwrap_or_default();
        let at = self.sel_step.map(|i| i + 1);
        let new_idx = self.mutate(|d| {
            let steps = d["timeline"].as_array_mut().unwrap();
            let idx = at.unwrap_or(steps.len()).min(steps.len());
            steps.insert(idx, step_template(op, &target));
            idx
        });
        self.sel_step = Some(new_idx);
    }

    fn set_op(&mut self, i: usize, op: &str) {
        let old = self.doc["timeline"][i].clone();
        let target = old["target"].as_str().unwrap_or("").to_string();
        let mut new = step_template(op, &target);
        for k in ["duration", "delay", "ease"] {
            if old.get(k).is_some() && op != "wait" {
                new[k] = old[k].clone();
            }
        }
        self.set_value(&Where::Step(i), &[], new);
    }

    fn move_step(&mut self, i: usize, dir: isize) {
        let n = self.doc["timeline"].as_array().map_or(0, Vec::len) as isize;
        let j = i as isize + dir;
        if j < 0 || j >= n {
            return;
        }
        self.mutate(|d| d["timeline"].as_array_mut().unwrap().swap(i, j as usize));
        self.sel_step = Some(j as usize);
    }

    fn delete_step(&mut self, i: usize) {
        self.mutate(|d| {
            d["timeline"].as_array_mut().unwrap().remove(i);
        });
        self.sel_step = None;
    }

    fn duplicate_step(&mut self, i: usize) {
        if let Some(s) = self.doc["timeline"].get(i).cloned() {
            self.mutate(|d| d["timeline"].as_array_mut().unwrap().insert(i + 1, s));
            self.sel_step = Some(i + 1);
        }
    }

    fn select_obj_by_name(&mut self, name: &str) {
        self.sel_obj = self.doc["objects"]
            .as_array()
            .and_then(|a| a.iter().position(|o| o["id"].as_str() == Some(name)));
    }

    // ---- text/number entry ----

    fn begin_edit(&mut self, w: Where, path: Path, current: &Value) {
        let (buf, numeric) = match current {
            Value::Number(n) => (fmt_num(n.as_f64().unwrap_or(0.0)), true),
            Value::String(s) => (s.clone(), false),
            _ => return,
        };
        self.edit = Some(Edit { w, path, buf, numeric });
    }

    fn commit_edit(&mut self) {
        let Some(e) = self.edit.take() else { return };
        if e.numeric {
            match e.buf.trim().parse::<f64>() {
                Ok(v) => self.set_value(&e.w, &e.path, num(v)),
                Err(_) => self.status = format!("{:?} is not a number", e.buf),
            }
        } else {
            self.set_value(&e.w, &e.path, json!(e.buf));
        }
    }

    fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &ev.keystroke;
        if self.search_input.read(cx).focus_handle(cx).is_focused(window) {
            if ks.key == "escape" {
                window.focus(&self.focus, cx);
            }
            return;
        }
        if self.bench == Bench::Script && self.edit.is_none() && self.animate_edit.is_none() {
            if self.script_focused && self.script_key(ev, cx) {
                return;
            }
            if ks.modifiers.platform && ks.key == "enter" {
                self.run_script();
                return;
            }
        }
        if ks.modifiers.platform {
            match ks.key.as_str() {
                "s" => self.save(),
                "z" if ks.modifiers.shift => self.redo(),
                "z" => self.undo(),
                "r" => self.reload(),
                _ => {}
            }
            return;
        }
        if let Some((_, _, _, buf)) = &mut self.animate_edit {
            match ks.key.as_str() {
                "enter" => self.commit_animate_edit(),
                "escape" => self.animate_edit = None,
                "backspace" => {
                    buf.pop();
                }
                _ => {
                    if let Some(c) = &ks.key_char
                        && !ks.modifiers.control
                    {
                        buf.push_str(c);
                    }
                }
            }
            return;
        }
        if let Some(e) = &mut self.edit {
            match ks.key.as_str() {
                "enter" => self.commit_edit(),
                "escape" => self.edit = None,
                "backspace" => {
                    e.buf.pop();
                }
                _ => {
                    if let Some(c) = &ks.key_char
                        && !ks.modifiers.control
                    {
                        e.buf.push_str(c);
                    }
                }
            }
            return;
        }
        let dur = self.fig.as_ref().map_or(0.0, |f| f.duration);
        if self.sketch_key(ks.key.as_str()) {
            return;
        }
        match ks.key.as_str() {
            "space" => self.toggle_play(),
            "left" => self.time = (self.time - 0.1).max(0.0),
            "right" => self.time = (self.time + 0.1).min(dur),
            "home" => self.time = 0.0,
            "end" => self.time = dur,
            "escape" => {
                self.sel_obj = None;
                self.sel_step = None;
                self.pending_bool = None;
            }
            _ => {}
        }
    }

    fn toggle_play(&mut self) {
        let dur = self.fig.as_ref().map_or(0.0, |f| f.duration);
        if !self.playing && self.time >= dur {
            self.time = 0.0;
        }
        self.playing = !self.playing;
        self.last_tick = None;
    }

    // ---- canvas interaction ----

    /// Window position to figure pixels (the canvas shows the figure scaled to fit).
    fn to_fig(&self, p: Point<Pixels>) -> Option<(f32, f32)> {
        let fig = self.fig.as_ref()?;
        let b = self.canvas_bounds.get();
        let (bw, bh) = (f32::from(b.size.width), f32::from(b.size.height));
        let s = (bw / fig.w).min(bh / fig.h);
        if !(s.is_finite() && s > 0.0) {
            return None;
        }
        let ox = f32::from(b.origin.x) + (bw - fig.w * s) / 2.0;
        let oy = f32::from(b.origin.y) + (bh - fig.h * s) / 2.0;
        Some(((f32::from(p.x) - ox) / s, (f32::from(p.y) - oy) / s))
    }

    fn canvas_down(&mut self, ev: &MouseDownEvent) {
        self.script_focused = false;
        if self.sketch_down(ev) {
            return;
        }
        let Some((x, y)) = self.to_fig(ev.position) else { return };
        let hit = self.fig.as_ref().and_then(|f| {
            let r = f.ratio;
            let (id, _) = f.stage.pick(x * r, y * r)?;
            f.names.iter().find(|(i, _)| *i == id).map(|(_, n)| n.clone())
        });
        if self.pending_bool.is_some() {
            self.finish_boolean(hit.as_deref());
            return;
        }
        match hit {
            Some(name) => {
                self.select_obj_by_name(&name);
                self.inspector_tab = "object";
                self.drag = Some(Drag { last: (x, y) });
                self.undo.push(self.doc.clone());
                self.redo.clear();
                self.status = format!("selected {name}; drag to move it on the floor");
            }
            None => {
                self.sel_obj = None;
                self.nav = Some(Nav {
                    pan: ev.modifiers.shift || ev.modifiers.alt || ev.button != MouseButton::Left,
                    last: ev.position,
                });
            }
        }
    }

    /// Set a camera field of the scene. It is part of the file but not an undoable edit.
    fn set_camera(&mut self, key: &str, v: Value) {
        self.mutate_with(false, |d| d[key] = v);
        self.dirty = true;
    }

    fn camera_f(&self, key: &str, default: f64) -> f64 {
        self.doc[key].as_f64().unwrap_or(default)
    }

    fn nav_move(&mut self, ev: &MouseMoveEvent) {
        let Some(nav) = &self.nav else { return };
        if ev.pressed_button.is_none() {
            self.nav = None;
            return;
        }
        let (dx, dy) = (
            f32::from(ev.position.x - nav.last.x),
            f32::from(ev.position.y - nav.last.y),
        );
        let pan = nav.pan;
        self.nav = Some(Nav { pan, last: ev.position });
        if pan {
            let (w, h) = self.fig.as_ref().map_or((900.0, 600.0), |f| (f.w, f.h));
            let b = self.canvas_bounds.get();
            let s = (f32::from(b.size.width) / w).min(f32::from(b.size.height) / h).max(0.01);
            let o = self.doc["origin"]
                .as_array()
                .map(|a| (a[0].as_f64().unwrap_or(0.0), a[1].as_f64().unwrap_or(0.0)));
            let (ox, oy) = o.unwrap_or((f64::from(w) / 2.0, f64::from(h) * 0.6));
            self.set_camera("origin", json!([num(ox + f64::from(dx / s)), num(oy + f64::from(dy / s))]));
        } else {
            let yaw = self.camera_f("yaw", 0.0) - f64::from(dx) * 0.4;
            let tilt = (self.camera_f("tilt", 35.264) + f64::from(dy) * 0.3).clamp(5.0, 85.0);
            self.set_camera("yaw", num(yaw.rem_euclid(360.0)));
            self.set_camera("tilt", num(tilt));
        }
    }

    fn zoom_by(&mut self, scroll_y: f32) {
        let z = (self.camera_f("zoom", 1.0) * f64::from(1.0015_f32.powf(scroll_y))).clamp(0.1, 10.0);
        self.set_camera("zoom", json!((z * 1000.0).round() / 1000.0));
    }

    fn view_preset(&mut self, yaw: f64, tilt: f64) {
        self.set_camera("yaw", num(yaw));
        self.set_camera("tilt", num(tilt));
        self.set_camera("zoom", json!(1));
        self.mutate_with(false, |d| {
            d.as_object_mut().map(|m| m.shift_remove("origin"));
        });
    }

    fn canvas_move(&mut self, ev: &MouseMoveEvent) {
        if ev.pressed_button != Some(MouseButton::Left) {
            return;
        }
        let (Some(drag), Some(i)) = (&self.drag, self.sel_obj) else { return };
        let Some((x, y)) = self.to_fig(ev.position) else { return };
        let Some(fig) = &self.fig else { return };
        let r = fig.ratio;
        let a = fig.stage.pixel(drag.last.0 * r, drag.last.1 * r);
        let b = fig.stage.pixel(x * r, y * r);
        let (dx, dz) = (f64::from(b.x - a.x), f64::from(b.z - a.z));
        if dx.abs() + dz.abs() < 0.01 {
            return;
        }
        self.drag = Some(Drag { last: (x, y) });
        if self.bench == Bench::Animate && self.autokey && self.time > 0.02 {
            if let Some(id) = self.selected_id() {
                let t = f64::from(self.time);
                let cur = keyframes::value_at(&self.doc, &id, "pos", t);
                let c = |k: usize| cur[k].as_f64().unwrap_or(0.0);
                let nv = json!([num(c(0) + dx), num(c(1)), num(c(2) + dz)]);
                let k = self.mutate_with(false, |d| keyframes::set_key(d, &id, "pos", t, nv));
                self.sel_key = Some(k);
                return;
            }
        }
        self.mutate_with(false, |d| {
            let Some(o) = d["objects"].get_mut(i) else { return };
            let keys: Vec<&str> = if o.get("from").is_some() {
                vec!["from", "to"]
            } else if o.get("at").is_some() {
                vec!["at"]
            } else {
                vec!["base_at"]
            };
            for k in keys {
                if o.get(k).is_none() {
                    o[k] = json!([0, 0, 0]);
                }
                let (cx, cz) = (o[k][0].as_f64().unwrap_or(0.0), o[k][2].as_f64().unwrap_or(0.0));
                o[k][0] = num(cx + dx);
                o[k][2] = num(cz + dz);
            }
        });
    }

    fn scrub_to(&mut self, p: Point<Pixels>) {
        let b = self.track_bounds.get();
        let w = f32::from(b.size.width).max(1.0);
        let f = ((f32::from(p.x) - f32::from(b.origin.x)) / w).clamp(0.0, 1.0);
        let dur = self.fig.as_ref().map_or(0.0, |f| f.duration);
        self.time = f * dur;
        self.playing = false;
    }

    // ---- export ----

    fn export(&mut self, ext: &'static str, cx: &mut Context<Self>) {
        let out = self.path.with_extension(ext);
        let text = keyframes::for_engine(&self.doc).to_string();
        self.status = format!("exporting {} ...", out.display());
        let shown = out.clone();
        let task = cx.background_executor().spawn(async move {
            catch_unwind(AssertUnwindSafe(|| {
                let spec = Spec::parse(&text)?;
                let Built { mut stage, .. } = spec.build()?;
                stage.render(&out).map_err(|e| e.to_string())
            }))
            .unwrap_or_else(|_| Err("the engine could not draw this scene".into()))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |s, cx| {
                s.status = match result {
                    Ok(()) => format!("wrote {}", shown.display()),
                    Err(e) => format!("export failed: {e}"),
                };
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    // ---- drawing the frame ----

    fn refresh(&mut self, window: &mut Window) {
        let busy = self.playing || self.scrubbing || self.drag.is_some() || self.nav.is_some();
        let ratio = if busy { 1.0 } else { 2.0 };

        if self.playing {
            let now = Instant::now();
            if let Some(last) = self.last_tick {
                self.time += (now - last).as_secs_f32();
            }
            self.last_tick = Some(now);
        }

        let need_build = self.built_version != Some(self.version)
            || self.fig.as_ref().is_none_or(|f| f.ratio != ratio)
            || self.fig.as_ref().is_some_and(|f| self.time < f.stage.time());
        if need_build {
            self.built_version = Some(self.version);
            match build_fig(&self.doc, ratio) {
                Ok(f) => {
                    self.error = None;
                    if self.first_build {
                        self.first_build = false;
                        self.time = f.duration;
                    }
                    self.fig = Some(f);
                }
                Err(e) => {
                    // Keep showing the last good frame; the message says what to fix.
                    self.error = Some(e);
                    if let Some(old) = &self.fig {
                        // The old stage may be ahead of `time`; rebuild only if it is not.
                        if self.time < old.stage.time() {
                            self.fig = None;
                        }
                    }
                }
            }
        }
        let Some(fig) = &mut self.fig else { return };
        if self.time >= fig.duration {
            self.time = fig.duration;
            if self.playing {
                self.playing = false;
                self.last_tick = None;
            }
        }
        self.time = self.time.max(0.0);

        let key = (
            self.version * 4 + u64::from(self.error.is_some()),
            (self.time * 1000.0) as u32,
            (ratio * 10.0) as u32,
        );
        let sel_name = self.sel_obj.and_then(|i| self.doc["objects"][i]["id"].as_str().map(String::from));
        let key = (key.0 ^ (self.sel_obj.map_or(0, |i| i as u64 + 1) << 40), key.1, key.2);
        if self.shown == Some(key) && self.image.is_some() {
            return;
        }
        self.shown = Some(key);

        let t = self.time;
        let lifted = sel_name
            .and_then(|n| fig.names.iter().find(|(_, x)| *x == n).map(|(i, _)| *i))
            .and_then(|id| {
                let o = fig.stage.scene.get_mut(id)?;
                let before = o.style.stroke_width;
                o.style.stroke_width = before * 2.0 + 1.0;
                Some((id, before))
            });
        let drawn = catch_unwind(AssertUnwindSafe(|| {
            fig.stage.seek(t);
            (fig.stage.redraw().take(), fig.stage.width, fig.stage.height)
        }));
        if let Some((id, before)) = lifted {
            if let Some(o) = fig.stage.scene.get_mut(id) {
                o.style.stroke_width = before;
            }
        }
        let Ok((mut data, w, h)) = drawn else {
            self.error = Some("the engine could not draw this frame".into());
            return;
        };
        for px in data.chunks_exact_mut(4) {
            px.swap(0, 2); // gpui wants BGRA
        }
        if let Some(buf) = image::RgbaImage::from_raw(w, h, data) {
            let frame = image::Frame::new(buf);
            let new = Arc::new(RenderImage::new(smallvec::smallvec![frame]));
            if let Some(old) = self.image.replace(new) {
                window.drop_image(old).ok();
            }
        }
    }
}

// ---- views ------------------------------------------------------------------------------

impl Studio {
    fn click<F>(&self, cx: &mut Context<Self>, f: F) -> Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>
    where
        F: Fn(&mut Self) + 'static,
    {
        Box::new(cx.listener(move |this, _: &ClickEvent, _, cx| {
            f(this);
            cx.notify();
        }))
    }

    // -- inspector pieces --

    fn stepper(&self, w: &Where, path: &[Seg], key: &str, op: &str, v: f64, cx: &mut Context<Self>) -> Div {
        let base = path_key(w, path);
        let editing = self.edit.as_ref().is_some_and(|e| e.w == *w && e.path == path);
        let shown = if editing {
            format!("{}▏", self.edit.as_ref().unwrap().buf)
        } else {
            fmt_num(v)
        };
        let (w1, p1, k1, o1) = (w.clone(), path.to_vec(), key.to_string(), op.to_string());
        let (w2, p2, k2, o2) = (w.clone(), path.to_vec(), key.to_string(), op.to_string());
        let (w3, p3) = (w.clone(), path.to_vec());
        let cur = json!(v);
        div()
            .flex()
            .items_center()
            .gap_0p5()
            .child(
                Button::new(sid(format!("{base}-")))
                    .size(ButtonSize::IconXs)
                    .variant(ButtonVariant::Secondary)
                    .aria_label(format!("Decrease {key}"))
                    .child(lucide(LucideIcon::Minus).size(px(11.)))
                    .on_click(self.click(cx, move |s| s.nudge(&w1, &p1, &k1, &o1, -1.0))),
            )
            .child(
                div()
                    .id(sid(format!("{base}=")))
                    .min_w(px(42.0))
                    .h(px(24.0))
                    .px_1p5()
                    .rounded_md()
                    .text_xs()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_text()
                    .bg(UiTheme::read(cx).colors.background)
                    .text_color(UiTheme::read(cx).colors.foreground)
                    .border_1()
                    .border_color(if editing {
                        UiTheme::read(cx).colors.ring
                    } else {
                        UiTheme::read(cx).colors.input
                    })
                    .on_click(self.click(cx, move |s| {
                        s.commit_edit();
                        s.commit_animate_edit();
                        s.begin_edit(w3.clone(), p3.clone(), &cur);
                    }))
                    .child(shown),
            )
            .child(
                Button::new(sid(format!("{base}+")))
                    .size(ButtonSize::IconXs)
                    .variant(ButtonVariant::Secondary)
                    .aria_label(format!("Increase {key}"))
                    .child(lucide(LucideIcon::Plus).size(px(11.)))
                    .on_click(self.click(cx, move |s| s.nudge(&w2, &p2, &k2, &o2, 1.0))),
            )
    }

    fn text_ctrl(&self, w: &Where, path: &[Seg], s: &str, cx: &mut Context<Self>) -> Div {
        let c = UiTheme::read(cx).colors;
        let base = path_key(w, path);
        let editing = self.edit.as_ref().is_some_and(|e| e.w == *w && e.path == path);
        let shown = if editing {
            format!("{}▏", self.edit.as_ref().unwrap().buf)
        } else {
            s.to_string()
        };
        let (w1, p1, cur) = (w.clone(), path.to_vec(), json!(s));
        div().flex_1().child(
            div()
                .id(sid(format!("{base}=")))
                .px_2()
                .py_1()
                .rounded_md()
                .text_xs()
                .cursor_text()
                .min_h(px(26.0))
                .flex()
                .items_center()
                .bg(c.background)
                .text_color(c.foreground)
                .border_1()
                .border_color(if editing { c.ring } else { c.input })
                .on_click(self.click(cx, move |st| {
                    st.commit_edit();
                    st.commit_animate_edit();
                    st.begin_edit(w1.clone(), p1.clone(), &cur);
                }))
                .child(shown),
        )
    }

    fn options_ctrl(&self, w: &Where, path: &[Seg], options: &[&str], cur: &str, cx: &mut Context<Self>) -> Div {
        let base = path_key(w, path);
        let mut row = div().flex().flex_wrap().gap_1();
        for opt in options {
            let (w1, p1, val) = (w.clone(), path.to_vec(), json!(opt));
            row = row.child(
                Button::new(sid(format!("{base}:{opt}")))
                    .size(ButtonSize::Xs)
                    .variant(if *opt == cur {
                        ButtonVariant::Default
                    } else {
                        ButtonVariant::Secondary
                    })
                    .label(opt.to_string())
                    .on_click(self.click(cx, move |s| s.set_value(&w1, &p1, val.clone()))),
            );
        }
        row
    }

    fn color_ctrl(&self, w: &Where, path: &[Seg], cur: &str, cx: &mut Context<Self>) -> Div {
        let c = UiTheme::read(cx).colors;
        let base = path_key(w, path);
        let open = self.palette_open.as_deref() == Some(base.as_str());
        let sw_hex = color_hex(cur).unwrap_or(0x555566);
        let toggle_key = base.clone();
        let top_row = div()
            .flex()
            .items_center()
            .gap_1p5()
            .child(
                div()
                    .id(sid(format!("{base}:sw-toggle")))
                    .size(px(24.0))
                    .flex_none()
                    .rounded_md()
                    .cursor_pointer()
                    .bg(rgb(sw_hex))
                    .border_2()
                    .border_color(if open { c.ring } else { c.border })
                    .on_click(self.click(cx, move |s| {
                        if s.palette_open.as_deref() == Some(toggle_key.as_str()) {
                            s.palette_open = None;
                        } else {
                            s.palette_open = Some(toggle_key.clone());
                        }
                    })),
            )
            .child(self.text_ctrl(w, path, cur, cx));

        let mut col = div().flex().flex_col().gap_1p5().child(top_row);
        if open {
            let mut sw = div()
                .flex()
                .flex_wrap()
                .gap_1()
                .p_1p5()
                .rounded_md()
                .bg(c.background)
                .border_1()
                .border_color(c.border);
            for (name, hex) in COLORS {
                let (w1, p1, val) = (w.clone(), path.to_vec(), json!(name));
                sw = sw.child(
                    div()
                        .id(sid(format!("{base}:c{name}")))
                        .size(px(18.0))
                        .rounded_sm()
                        .cursor_pointer()
                        .bg(rgb(*hex))
                        .border_2()
                        .border_color(if *name == cur { c.foreground } else { c.border })
                        .on_click(self.click(cx, move |s| s.set_value(&w1, &p1, val.clone()))),
                );
            }
            col = col.child(sw);
        }
        col
    }

    fn row(&self, w: &Where, key: &str, removable: bool, ctrl: impl IntoElement, cx: &mut Context<Self>) -> Div {
        let c = UiTheme::read(cx).colors;
        let (w1, k1) = (w.clone(), key.to_string());
        let mut r = div()
            .flex()
            .items_start()
            .gap_2()
            .py_0p5()
            .child(
                div()
                    .w(px(72.0))
                    .flex_none()
                    .pt_1()
                    .text_xs()
                    .text_color(c.muted_foreground)
                    .child(key.to_string()),
            )
            .child(div().flex_1().min_w_0().child(ctrl));
        if removable {
            r = r.child(
                Button::new(sid(format!("rm-{}", path_key(w, &[Seg::K(key.to_string())]))))
                    .size(ButtonSize::IconXs)
                    .variant(ButtonVariant::Ghost)
                    .aria_label(format!("Remove {key}"))
                    .child(lucide(LucideIcon::X).size(px(11.)).text_color(c.muted_foreground))
                    .on_click(self.click(cx, move |s| s.remove_key(&w1, &k1))),
            );
        }
        r
    }

    /// Render a single field key from `val` if present and editable.
    fn field_row(&self, w: &Where, val: &Value, key: &str, op: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        let c = UiTheme::read(cx).colors;
        let v = val.get(key)?;
        let path = vec![Seg::K(key.to_string())];
        let ctrl: AnyElement = match v {
            Value::Number(n) => self.stepper(w, &path, key, op, n.as_f64().unwrap_or(0.0), cx).into_any_element(),
            Value::Array(a) if !a.is_empty() && a.iter().all(Value::is_number) => {
                let axes = if a.len() == 3 { ["x", "y", "z"] } else { ["x", "y", ""] };
                let mut r = div().flex().flex_wrap().gap_x_1p5().gap_y_1();
                for (i, comp) in a.iter().enumerate() {
                    let mut p = path.clone();
                    p.push(Seg::I(i));
                    let label = if matches!(key, "size") && a.len() == 3 {
                        ["w", "h", "d"][i]
                    } else {
                        axes.get(i).copied().unwrap_or("")
                    };
                    r = r.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(div().text_xs().text_color(c.muted_foreground).child(label))
                            .child(self.stepper(w, &p, key, op, comp.as_f64().unwrap_or(0.0), cx)),
                    );
                }
                r.into_any_element()
            }
            Value::Bool(b) => {
                let (w1, p1, nb) = (w.clone(), path.clone(), json!(!b));
                Switch::new(sid(format!("{}:b", path_key(w, &path))))
                    .checked(*b)
                    .aria_label(key.to_string())
                    .on_change(cx.listener(move |s, _, _, cx| {
                        s.set_value(&w1, &p1, nb.clone());
                        cx.notify();
                    }))
                    .into_any_element()
            }
            Value::String(s) => match key {
                "fill" | "stroke" | "color" | "background" => self.color_ctrl(w, &path, s, cx).into_any_element(),
                "to" if matches!(op, "fill_to" | "stroke_to") => self.color_ctrl(w, &path, s, cx).into_any_element(),
                "ease" => self.options_ctrl(w, &path, EASES, s, cx).into_any_element(),
                "theme" => self.options_ctrl(w, &path, THEMES, s, cx).into_any_element(),
                "look" => self.options_ctrl(w, &path, &["sketch", "clean"], s, cx).into_any_element(),
                "plane" => self.options_ctrl(w, &path, PLANES, s, cx).into_any_element(),
                _ => self.text_ctrl(w, &path, s, cx).into_any_element(),
            },
            _ => return None,
        };
        Some(
            self.row(w, key, !matches!(key, "width" | "height"), ctrl, cx)
                .into_any_element(),
        )
    }

    fn fields(&self, w: &Where, val: &Value, op: &str, cx: &mut Context<Self>) -> Vec<AnyElement> {
        const SKIP: &[&str] = &[
            "id", "kind", "op", "target", "anims", "shape", "union", "minus", "intersect", "xor", "targets", "objects", "timeline",
        ];
        let mut out = vec![];
        let Some(map) = val.as_object() else { return out };
        for (key, _) in map {
            if SKIP.contains(&key.as_str()) {
                continue;
            }
            if let Some(el) = self.field_row(w, val, key, op, cx) {
                out.push(el);
            }
        }
        out
    }

    fn add_props(&self, w: &Where, val: &Value, options: Vec<(&'static str, Value)>, cx: &mut Context<Self>) -> Option<Div> {
        let have = val.as_object()?;
        let mut r = div().flex().flex_wrap().gap_1().pt_1();
        let mut any = false;
        for (key, def) in options {
            if have.contains_key(key) {
                continue;
            }
            any = true;
            let w1 = w.clone();
            r = r.child(
                Button::new(sid(format!("addp-{}-{key}", path_key(w, &[]))))
                    .size(ButtonSize::Xs)
                    .variant(ButtonVariant::Outline)
                    .label(format!("+ {key}"))
                    .on_click(self.click(cx, move |s| s.add_key(&w1, key, def.clone()))),
            );
        }
        any.then_some(r)
    }

    fn object_section(&self, w: &Where, o: &Value, title: &str, keys: &[&str], cx: &mut Context<Self>) -> Option<Div> {
        let mut rows = Vec::new();
        for k in keys {
            if let Some(el) = self.field_row(w, o, k, "", cx) {
                rows.push(el);
            }
        }
        if rows.is_empty() {
            return None;
        }
        Some(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(heading(title, cx))
                .children(rows),
        )
    }

    fn inspector(&self, cx: &mut Context<Self>) -> Div {
        let c = UiTheme::read(cx).colors;
        let tabs = div().px_3().py_2().border_b_1().border_color(c.border).child(
            Tabs::new("insp-tabs")
                .size(TabsSize::Sm)
                .selected(self.inspector_tab)
                .w_full()
                .item(Tab::new("tab-obj", "object", "Object"))
                .item(Tab::new("tab-scene", "scene", "Scene"))
                .on_change(cx.listener(|s, val: &SharedString, _, cx| {
                    s.inspector_tab = if val.as_ref() == "scene" { "scene" } else { "object" };
                    cx.notify();
                })),
        );

        let mut col = div().flex().flex_col().gap_2().p_3();
        if self.inspector_tab == "object" {
            if let Some(i) = self.sel_obj
                && let Some(o) = self.doc["objects"].get(i)
            {
                let w = Where::Obj(i);
                let kind = o["kind"].as_str().unwrap_or("").to_string();
                let id_str = o["id"].as_str().unwrap_or("?").to_string();
                let sw = o["fill"].as_str().and_then(color_hex).unwrap_or(0x555566);

                col = col.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_1p5()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .child(div().size(px(12.)).flex_none().rounded(px(3.)).bg(rgb(sw)))
                                .child(div().font_weight(gpui::FontWeight::SEMIBOLD).text_xs().truncate().child(id_str))
                                .child(Badge::new(kind.clone()).variant(BadgeVariant::Secondary)),
                        )
                        .child(
                            div()
                                .flex_none()
                                .flex()
                                .items_center()
                                .gap_0p5()
                                .child(
                                    Button::new("obj-dup")
                                        .size(ButtonSize::IconXs)
                                        .variant(ButtonVariant::Ghost)
                                        .aria_label("Duplicate object")
                                        .child(lucide(LucideIcon::Copy).size(px(13.)))
                                        .anchored_tooltip(|_, cx| text_tooltip("Duplicate".into(), cx))
                                        .on_click(self.click(cx, move |s| s.duplicate_object(i))),
                                )
                                .child(
                                    Button::new("obj-del")
                                        .size(ButtonSize::IconXs)
                                        .variant(ButtonVariant::Ghost)
                                        .aria_label("Delete object")
                                        .child(lucide(LucideIcon::Trash2).size(px(13.)).text_color(c.destructive))
                                        .anchored_tooltip(|_, cx| text_tooltip("Delete".into(), cx))
                                        .on_click(self.click(cx, move |s| s.delete_object(i))),
                                ),
                        ),
                );

                if is_flat(o) || kind == "prism" {
                    col = col.child(self.solid_tools(i, cx));
                }

                let transform_keys = [
                    "size", "width", "height", "radius", "rx", "ry", "outer", "inner", "sides",
                    "points", "at", "base_at", "from", "to", "rotated", "scaled", "shift", "plane",
                ];
                let appearance_keys = [
                    "fill", "stroke", "color", "opacity", "stroke_width", "solid", "hatched", "hidden",
                ];
                let text_keys = ["text", "font_size", "handwritten", "animate", "tracking", "layer", "action"];

                if let Some(sec) = self.object_section(&w, o, "Transform", &transform_keys, cx) {
                    col = col.child(Separator::new("insp-s1")).child(sec);
                }
                if let Some(sec) = self.object_section(&w, o, "Appearance", &appearance_keys, cx) {
                    col = col.child(Separator::new("insp-s2")).child(sec);
                }
                if let Some(sec) = self.object_section(&w, o, "Content & Behavior", &text_keys, cx) {
                    col = col.child(Separator::new("insp-s3")).child(sec);
                }

                // Any remaining numeric/string/bool keys not covered above.
                let known: Vec<&str> = transform_keys
                    .iter()
                    .chain(appearance_keys.iter())
                    .chain(text_keys.iter())
                    .copied()
                    .chain(["id", "kind", "shape", "union", "minus", "intersect", "xor"])
                    .collect();
                if let Some(map) = o.as_object() {
                    let mut extra = Vec::new();
                    for k in map.keys() {
                        if !known.contains(&k.as_str())
                            && let Some(el) = self.field_row(&w, o, k, "", cx)
                        {
                            extra.push(el);
                        }
                    }
                    if !extra.is_empty() {
                        col = col
                            .child(Separator::new("insp-s4"))
                            .child(heading("Other", cx))
                            .children(extra);
                    }
                }

                if let Some(a) = self.add_props(&w, o, addable_object(&kind), cx) {
                    col = col
                        .child(Separator::new("insp-s5"))
                        .child(heading("Add property", cx))
                        .child(a);
                }
            } else {
                col = col.child(
                    div()
                        .py_6()
                        .px_2()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().text_xs().font_weight(gpui::FontWeight::SEMIBOLD).child("No object selected"))
                        .child(div().text_xs().text_color(c.muted_foreground).child("Click an object on the canvas or in Layers, or add a shape from the bottom dock.")),
                );
            }

            if let Some(i) = self.sel_step
                && let Some(s) = self.doc["timeline"].get(i)
            {
                let w = Where::Step(i);
                let op = s["op"].as_str().unwrap_or("").to_string();
                col = col
                    .child(Separator::new("insp-step-sep"))
                    .child(heading(&format!("Step {} · {op}", i + 1), cx))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_1()
                            .child(
                                Button::new("st-up")
                                    .size(ButtonSize::Xs)
                                    .variant(ButtonVariant::Secondary)
                                    .label("◀ Earlier")
                                    .on_click(self.click(cx, move |s| s.move_step(i, -1))),
                            )
                            .child(
                                Button::new("st-dn")
                                    .size(ButtonSize::Xs)
                                    .variant(ButtonVariant::Secondary)
                                    .label("Later ▶")
                                    .on_click(self.click(cx, move |s| s.move_step(i, 1))),
                            )
                            .child(
                                Button::new("st-dup")
                                    .size(ButtonSize::Xs)
                                    .variant(ButtonVariant::Secondary)
                                    .label("Duplicate")
                                    .on_click(self.click(cx, move |s| s.duplicate_step(i))),
                            )
                            .child(
                                Button::new("st-del")
                                    .size(ButtonSize::Xs)
                                    .variant(ButtonVariant::Destructive)
                                    .label("Delete")
                                    .on_click(self.click(cx, move |s| s.delete_step(i))),
                            ),
                    );
                let mut ops = div().flex().flex_wrap().gap_1();
                for o in OPS {
                    let o = *o;
                    ops = ops.child(
                        Button::new(sid(format!("op-{o}")))
                            .size(ButtonSize::Xs)
                            .variant(if o == op {
                                ButtonVariant::Default
                            } else {
                                ButtonVariant::Secondary
                            })
                            .label(o)
                            .on_click(self.click(cx, move |s| s.set_op(i, o))),
                    );
                }
                col = col.child(self.row(&w, "op", false, ops, cx));
                if s.get("target").is_some() {
                    let cur = s["target"].as_str().unwrap_or("").to_string();
                    let ids: Vec<String> = object_ids(&self.doc);
                    let mut t = div().flex().flex_wrap().gap_1();
                    for id in ids {
                        let (w1, val) = (w.clone(), json!(id));
                        t = t.child(
                            Button::new(sid(format!("tg-{id}")))
                                .size(ButtonSize::Xs)
                                .variant(if id == cur {
                                    ButtonVariant::Default
                                } else {
                                    ButtonVariant::Secondary
                                })
                                .label(id.clone())
                                .on_click(self.click(cx, move |s| {
                                    s.set_value(&w1, &[Seg::K("target".into())], val.clone())
                                })),
                        );
                    }
                    col = col.child(self.row(&w, "target", false, t, cx));
                }
                col = col.children(self.fields(&w, s, &op, cx));
                if let Some(a) = self.add_props(&w, s, addable_step(), cx) {
                    col = col.child(a);
                }
            }
        } else {
            let w = Where::Root;
            if let Some(sec) = self.object_section(&w, &self.doc, "Canvas", &["width", "height"], cx) {
                col = col.child(sec);
            }
            if let Some(sec) = self.object_section(&w, &self.doc, "Appearance", &["theme", "look", "background"], cx) {
                col = col.child(Separator::new("sc-s1")).child(sec);
            }
            if let Some(sec) = self.object_section(&w, &self.doc, "Camera & Render", &["zoom", "yaw", "tilt", "fps", "wobble", "roughness"], cx) {
                col = col.child(Separator::new("sc-s2")).child(sec);
            }
            if let Some(a) = self.add_props(&w, &self.doc, addable_root(), cx) {
                col = col
                    .child(Separator::new("sc-s3"))
                    .child(heading("Add scene setting", cx))
                    .child(a);
            }
        }

        div()
            .flex_1()
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .child(tabs)
            .child(ScrollArea::new("inspector-scroll").flex_1().child(col))
    }

    fn scrubber(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let c = UiTheme::read(cx).colors;
        let dur = self.fig.as_ref().map_or(0.0, |f| f.duration).max(0.001);
        let frac = (self.time / dur).clamp(0.0, 1.0);
        let secs = dur.floor() as usize;
        let mut ticks = div()
            .relative()
            .size_full()
            .px_2()
            .flex()
            .items_center()
            .justify_between()
            .text_size(px(10.5))
            .text_color(c.muted_foreground);
        if secs >= 1 && secs <= 12 {
            for s in 0..=secs {
                ticks = ticks.child(format!("{s}s"));
            }
        }

        div()
            .id("track")
            .relative()
            .h(px(22.0))
            .w_full()
            .rounded_md()
            .bg(c.muted)
            .border_1()
            .border_color(c.border)
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                this.scrubbing = true;
                this.scrub_to(ev.position);
                cx.notify();
            }))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                if this.scrubbing && ev.pressed_button == Some(MouseButton::Left) {
                    this.scrub_to(ev.position);
                    cx.notify();
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, cx| {
                this.scrubbing = false;
                cx.notify();
            }))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, cx| {
                this.scrubbing = false;
                cx.notify();
            }))
            .child(probe(self.track_bounds.clone()))
            .child(div().absolute().left_0().top_0().h_full().w(gpui::relative(frac)).rounded_md().bg(c.primary.opacity(0.22)))
            .child(ticks)
            .child(div().absolute().top_0().h_full().w(px(3.0)).left(gpui::relative(frac)).bg(c.primary))
    }

    fn timeline_panel(&self, cx: &mut Context<Self>) -> Div {
        let mut steps = div().flex().flex_wrap().gap_1();
        for (i, s) in self.doc["timeline"].as_array().into_iter().flatten().enumerate() {
            let op = s["op"].as_str().unwrap_or("?");
            let target = s["target"].as_str().unwrap_or("");
            let on = self.sel_step == Some(i);
            let target_owned = target.to_string();
            steps = steps.child(
                Button::new(sid(format!("step-{i}")))
                    .size(ButtonSize::Xs)
                    .variant(if on {
                        ButtonVariant::Default
                    } else {
                        ButtonVariant::Secondary
                    })
                    .label(format!("{}  {op} {target}", i + 1))
                    .on_click(self.click(cx, move |st| {
                        st.sel_step = Some(i);
                        st.inspector_tab = "object";
                        if !target_owned.is_empty() {
                            st.select_obj_by_name(&target_owned);
                        }
                    })),
            );
        }
        let mut add = div().flex().flex_wrap().gap_1();
        for op in OPS {
            let op = *op;
            add = add.child(
                Button::new(sid(format!("addop-{op}")))
                    .size(ButtonSize::Xs)
                    .variant(ButtonVariant::Outline)
                    .label(format!("+ {op}"))
                    .on_click(self.click(cx, move |s| s.add_step(op))),
            );
        }

        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap_1()
            .pt_1()
            .child(Separator::new("tl-sep"))
            .child(heading("Timeline steps (run in order)", cx))
            .child(ScrollArea::new("steps-scroll").max_h(px(76.0)).child(steps))
            .child(heading("Add step (after the selected one)", cx))
            .child(add)
    }
}

impl Render for Studio {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.refresh(window);
        if self.playing || self.scrubbing || self.drag.is_some() || self.nav.is_some() {
            window.request_animation_frame();
        }

        let theme = UiTheme::read(cx).clone();
        div()
            .id("root")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                this.on_key(ev, window, cx);
                cx.notify();
            }))
            .size_full()
            .flex()
            .bg(theme.colors.background)
            .text_color(theme.colors.foreground)
            .font_family(theme.fonts.body)
            .text_sm()
            .child(self.browser(cx))
            .child(self.viewport(cx))
            .child(self.right_panel(cx))
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let bench = args.iter().position(|a| a == "--bench").and_then(|i| args.get(i + 1)).and_then(|n| {
        Bench::ALL.iter().find(|(_, l)| l.eq_ignore_ascii_case(n)).map(|(b, _)| *b)
    });
    let path = args
        .iter()
        .find(|a| !a.starts_with("--") && Some(*a) != args.iter().position(|x| x == "--bench").and_then(|i| args.get(i + 1)))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("untitled.json"));

    let config = AppConfig::new("Rough Animations Studio");

    gpui_kit::platform::application()
        .with_assets(LucideAssetSource)
        .run(move |cx: &mut App| {
            let mut options: WindowOptions = config.install(cx);
            let bounds = Bounds::centered(None, size(px(1480.0), px(900.0)), cx);
            options.window_bounds = Some(WindowBounds::Windowed(bounds));
            cx.open_window(options, move |window, cx| {
                follow_system(window, cx).detach();
                let view = cx.new(|cx| {
                    let mut s = Studio::new(path, window, cx);
                    if let Some(b) = bench {
                        s.set_bench(b);
                    }
                    s
                });
                window.focus(&view.read(cx).focus.clone(), cx);
                view
            })
            .expect("open studio window");
            cx.activate(true);
        });
}
