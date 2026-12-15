//! The interactive layer over the scene, after Excalidraw
//! `renderer/interactiveScene.ts` and `renderSnaps.ts` (from quiet-md's
//! `overlay.rs`, made headless): selection borders (per element, groups
//! dashed, the multi-selection box), transform and rotation handles, the
//! line editor's points and midpoints, the binding highlight, snap lines,
//! the box selection, the lasso and eraser trails, the frame a drag drops
//! into, the crop handles, the text tool's hover, the box around a
//! fixed-width text being edited and its auto-resize handle, the laser's
//! trails, and frame names (upstream's screen-size DOM labels).
//!
//! Built as primitives in canvas px (sizes in screen px, as upstream
//! divides by the zoom), colors as drawn (the theme applied), for any
//! painter. The selection color is `--color-selection` (#6965db, dark
//! #b4b0ff); other UI colors go through the dark-mode filter as upstream's
//! `getThemedColor`. Differs: no focus-point indicators, remote selections
//! or scroll bars; the lasso trail is the path itself (dashed 7 / 7), the
//! eraser trail a 5px line without the fade.

use crate::canvas::Gesture;
use crate::editor::Editor;
use crate::picture::View;
use board_model::bounds::{POINT_HANDLE_SIZE, get_common_bounds, get_element_absolute_coords, get_element_line_segments, get_points_global_coordinates};
use board_model::color::{Rgba, apply_dark_mode_filter};
use board_model::consts::{DEFAULT_TRANSFORM_HANDLE_SPACING, FrameStyle};
use board_model::groups::{get_elements_in_group, get_selected_group_ids, is_selected_via_group};
use board_model::handles::{HandleType, OMIT_SIDES_FOR_FRAME, PointerType, TransformHandles, get_omit_sides_for_editor, get_transform_handles, get_transform_handles_from_coords, has_bounding_box};
use board_model::linear::get_editor_mid_points;
use board_model::math::point_rotate_rads;
use board_model::shape::PathCmd;
use board_model::snapping::{LineDirection, SnapLine};
use board_model::types::Element;

/// A color as drawn, with its alpha (0..1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color { pub rgb: Rgba, pub alpha: f32 }

#[derive(Clone, Debug, PartialEq)]
pub struct StrokeStyle { pub color: Color, pub width: f32, pub dash: Option<[f32; 2]> }

/// One overlay shape, canvas px.
#[derive(Clone, Debug, PartialEq)]
pub enum Prim {
    Poly { pts: Vec<[f64; 2]>, closed: bool, stroke: Option<StrokeStyle>, fill: Option<Color> },
    Circle { c: [f64; 2], r: f64, fill: Option<Color>, stroke: Option<StrokeStyle> },
    /// A filled path (the laser's trail).
    Fill { cmds: Vec<PathCmd>, color: Color },
    /// A screen-size label: one line from its top-left, `size` px, in
    /// `family` (a frame's name).
    Label { text: String, at: [f64; 2], size: f64, family: u32, color: Color },
}

#[derive(Default, Debug)]
pub struct Overlay { pub prims: Vec<Prim> }

const POINT: f64 = POINT_HANDLE_SIZE;

struct Theme { dark: bool }
impl Theme {
    /// `renderConfig.selectionColor`.
    fn accent(&self) -> Color { Color { rgb: if self.dark { Rgba::rgb(0xb4, 0xb0, 0xff) } else { Rgba::rgb(0x69, 0x65, 0xdb) }, alpha: 1. } }
    /// `getThemedColor`.
    fn themed(&self, r: u8, g: u8, b: u8, a: f32) -> Color {
        let c = Rgba::rgb(r, g, b);
        Color { rgb: if self.dark { apply_dark_mode_filter(c) } else { c }, alpha: a }
    }
    fn handle_fill(&self) -> Color { self.themed(255, 255, 255, 1.) }
    /// `BINDING_HIGHLIGHT_RGB`.
    fn binding(&self) -> Color { Color { rgb: if self.dark { Rgba::rgb(0x68, 0xb6, 0xf0) } else { Rgba::rgb(0x6a, 0xbd, 0xfc) }, alpha: 1. } }
    fn faint(&self) -> Color { Color { rgb: if self.dark { Rgba::rgb(255, 255, 255) } else { Rgba::rgb(0, 0, 0) }, alpha: 0.2 } }
}

fn half(mut c: Color) -> Color { c.alpha *= 0.5; c }

impl Overlay {
    fn line(&mut self, pts: Vec<[f64; 2]>, closed: bool, color: Color, width: f32, dash: Option<[f32; 2]>) {
        self.prims.push(Prim::Poly { pts, closed, stroke: Some(StrokeStyle { color, width, dash }), fill: None });
    }
    fn circle(&mut self, c: [f64; 2], r: f64, fill: Option<Color>, stroke: Option<(Color, f32)>) {
        self.prims.push(Prim::Circle { c, r, fill, stroke: stroke.map(|(color, width)| StrokeStyle { color, width, dash: None }) });
    }
    /// A scene rectangle `[x1, y1, x2, y2]` rotated about `c`, padded by `pad` screen px.
    fn rect(&mut self, v: &View, r: [f64; 4], c: [f64; 2], angle: f64, pad: f64, color: Color, dash: Option<[f32; 2]>) {
        let p = pad / v.zoom;
        let corners = [[r[0] - p, r[1] - p], [r[2] + p, r[1] - p], [r[2] + p, r[3] + p], [r[0] - p, r[3] + p]];
        let pts = corners.iter().map(|q| v.to_screen(point_rotate_rads(*q, c, angle))).collect();
        self.line(pts, true, color, 1., dash);
    }
}

/// `roundRect` as a polygon.
fn round_rect(a: [f64; 2], b: [f64; 2], r: f64) -> Vec<[f64; 2]> {
    let (x0, y0, x1, y1) = (a[0], a[1], b[0], b[1]);
    let r = r.min((x1 - x0) / 2.).min((y1 - y0) / 2.).max(0.);
    let mut pts = vec![];
    for (cx, cy, start) in [(x1 - r, y0 + r, -90f64), (x1 - r, y1 - r, 0.), (x0 + r, y1 - r, 90.), (x0 + r, y0 + r, 180.)] {
        for i in 0..=4 { let t = (start + i as f64 * 22.5).to_radians(); pts.push([cx + r * t.cos(), cy + r * t.sin()]); }
    }
    pts
}

/// `renderBindingHighlightForBindableElement_simple`'s outline.
fn binding_outline(o: &mut Overlay, t: &Theme, v: &View, e: &Element, me: &Editor) {
    let w = if e.is_frame_like() { FrameStyle::STROKE_WIDTH as f32 } else { e.stroke_width.clamp(1.75, 4.) as f32 };
    for seg in get_element_line_segments(e, &me.scene) { o.line(vec![v.to_screen(seg[0]), v.to_screen(seg[1])], false, t.binding(), w, None); }
}

/// `renderTextBox`: dashed 6 / 4, the selection color at 50%.
fn text_box(o: &mut Overlay, t: &Theme, v: &View, e: &Element) {
    o.rect(v, [e.x, e.y, e.x + e.width, e.y + e.height], [e.x + e.width / 2., e.y + e.height / 2.], e.angle, DEFAULT_TRANSFORM_HANDLE_SPACING * 2., half(t.accent()), Some([6., 4.]));
}

/// `renderTransformHandles`: white boxes with 2px corners, the rotation knob round.
fn handles(o: &mut Overlay, t: &Theme, v: &View, hs: &TransformHandles) {
    for (ty, h) in &hs.0 {
        let a = v.to_screen([h[0], h[1]]);
        let b = v.to_screen([h[0] + h[2], h[1] + h[3]]);
        if *ty == HandleType::Rotation {
            o.circle([(a[0] + b[0]) / 2., (a[1] + b[1]) / 2.], (b[0] - a[0]) / 2., Some(t.handle_fill()), Some((t.accent(), 1.)));
        } else {
            o.prims.push(Prim::Poly { pts: round_rect(a, b, 2.), closed: true, stroke: Some(StrokeStyle { color: t.accent(), width: 1., dash: None }), fill: Some(t.handle_fill()) });
        }
    }
}

/// `renderCropHandles`: an L at each corner, 3px wide, 20px long.
fn crop_handles(o: &mut Overlay, t: &Theme, v: &View, e: &Element, me: &Editor) {
    let [x1, y1, _, _, cx, cy] = get_element_absolute_coords(e, &me.scene, false);
    let z = v.zoom;
    let (lw, len) = (3. / z, 20. / z);
    let (hw, hh) = (cx - x1 + lw, cy - y1 + lw);
    let (lx, ly) = (len.min(hw), len.min(hh));
    let h = lw / 2.;
    let corners: [([f64; 2], [[f64; 2]; 4]); 4] = [
        ([-hw, -hh], [[0., h], [lx, h], [h, 0.], [h, ly]]),
        ([hw - h, -hh], [[h, h], [-lx + h, h], [0., 0.], [0., ly]]),
        ([-hw, hh], [[0., -h], [lx, -h], [h, 0.], [h, -ly]]),
        ([hw - h, hh], [[h, -h], [-lx + h, -h], [0., 0.], [0., -ly]]),
    ];
    let at = |q: [f64; 2]| v.to_screen(point_rotate_rads([cx + q[0], cy + q[1]], [cx, cy], e.angle));
    for ([x, y], s) in corners {
        o.line(vec![at([x + s[0][0], y + s[0][1]]), at([x + s[1][0], y + s[1][1]])], false, t.accent(), 3., None);
        o.line(vec![at([x + s[2][0], y + s[2][1]]), at([x + s[3][0], y + s[3][1]])], false, t.accent(), 3., None);
    }
}

impl Editor {
    /// The interactive layer as it is now, under `v`, for the `dark` theme
    /// or not. `canvas` is the canvas's size (px): what's off it isn't built.
    pub fn overlay(&self, dark: bool) -> Overlay {
        let t = Theme { dark };
        let v = View::of(self.viewport());
        let mut o = Overlay::default();
        let z = self.app.zoom;
        let scene = &self.scene;
        // frame names: screen-size labels above each frame
        if self.app.frame_rendering.enabled && self.app.frame_rendering.name {
            let (ca, cb) = (v.to_scene([0., 0.]), v.to_scene(self.size));
            for f in scene.non_deleted_elements().filter(|e| e.is_frame_like()) {
                if f.x > cb[0] || f.y > cb[1] + 40. / z || f.x + f.width < ca[0] || f.y < ca[1] { continue; }
                if self.app.editing_frame.as_deref() == Some(f.id.as_str()) { continue; }
                let (text, [x, _, _, h]) = board_model::display::frame_label(f, &*self.m);
                let at = v.to_screen([x, f.y]);
                let col = if dark { Rgba::rgb(0xce, 0xd4, 0xda) } else { Rgba::rgb(0x80, 0x80, 0x80) };
                o.prims.push(Prim::Label { text, at: [at[0], at[1] - FrameStyle::NAME_OFFSET_Y - h], size: FrameStyle::NAME_FONT_SIZE, family: board_model::consts::font_family::HELVETICA, color: Color { rgb: col, alpha: 1. } });
            }
        }
        // the frame a drag drops into (`renderFrameHighlight`)
        if let Some(f) = self.app.frame_to_highlight.as_deref().and_then(|f| scene.get_non_deleted_element(f)) {
            let [x1, y1, x2, y2, cx, cy] = get_element_absolute_coords(f, scene, false);
            let (a, b) = (v.to_screen([x1, y1]), v.to_screen([x2, y2]));
            let r = FrameStyle::RADIUS.min((b[0] - a[0]) / 2.);
            let pts = round_rect(a, b, r).into_iter().map(|p| v.to_screen(point_rotate_rads(v.to_scene(p), [cx, cy], f.angle))).collect();
            o.line(pts, true, t.themed(0, 118, 255, 1.), FrameStyle::STROKE_WIDTH as f32, None);
        }
        // what an arrow end would bind to
        if let Some(s) = &self.suggested && let Some(e) = scene.get_non_deleted_element(&s.element) {
            binding_outline(&mut o, &t, &v, e, self);
            if let Some(m) = s.mid_point.filter(|_| !s.inside) { o.circle(v.to_screen(m), 4., Some(t.binding()), None); }
        }
        // the text tool's hover (`renderTextToolHover`)
        if let Some(h) = &self.text_tool_hover && let Some(e) = scene.get_non_deleted_element(h.element_id()) {
            use board_model::text_tool::{ArrowAnchor, TextToolHover};
            match h {
                TextToolHover::Text(_) if e.is_text() => {
                    let a = board_model::bounds::get_text_element_with_accurate_position(e, scene);
                    text_box(&mut o, &t, &v, a.as_ref().unwrap_or(e));
                }
                TextToolHover::Container(_) if e.is_bindable(false) => binding_outline(&mut o, &t, &v, e, self),
                TextToolHover::Arrow(_, a) if e.is_arrow() => {
                    let p = match a {
                        ArrowAnchor::Label => board_model::bounds::get_bound_text_element_center(e, scene),
                        ArrowAnchor::Start => board_model::bounds::get_point_at_index_global_coordinates(e, 0, scene),
                        ArrowAnchor::End => board_model::bounds::get_point_at_index_global_coordinates(e, -1, scene),
                    };
                    o.circle(v.to_screen(p), POINT, Some(t.themed(105, 101, 219, 0.4)), None);
                }
                _ => {}
            }
        }
        // a fixed-width text: its box while edited, the handle that unwraps it
        if let Some(e) = self.app.editing_text_element.as_deref().and_then(|id| scene.get_non_deleted_element(id)).filter(|e| e.text().is_some_and(|d| !d.auto_resize)) {
            text_box(&mut o, &t, &v, e);
        }
        if let Some(e) = crate::tools::text::fixed_width_text(self) && let Some(h) = board_model::text_tool::get_text_auto_resize_handle(&e, z) {
            o.line(vec![v.to_screen(h.start), v.to_screen(h.end)], false, half(t.accent()), 1.5, None);
        }
        let creating = matches!(self.gesture, Some(Gesture::Shape(_)) | Some(Gesture::Linear(_)) | Some(Gesture::FreeDraw(_))) || self.multi.is_some();
        let editing_line = self.linear.as_ref().is_some_and(|l| l.is_editing);
        let sel: Vec<&Element> = self.selected_elements();
        // the line editor's points (`renderLinearPointHandles`)
        if !creating && let [e] = sel.as_slice() && e.is_linear() && !e.locked && let Some(le) = self.linear.as_ref().filter(|l| l.element_id == e.id) {
            let pts = get_points_global_coordinates(e, scene);
            let r = if le.is_editing { POINT } else { POINT / 2. };
            let n = pts.len();
            let ring = t.themed(0x5e, 0x5a, 0xd8, 1.);
            for (i, p) in pts.iter().enumerate() {
                if e.is_elbow_arrow() && i != 0 && i != n - 1 { continue; }
                let selected = le.is_editing && le.selected_points_indices.as_ref().is_some_and(|s| s.contains(&i));
                let fill = if selected { t.themed(134, 131, 226, 0.9) } else { t.themed(255, 255, 255, 0.9) };
                o.circle(v.to_screen(*p), r, Some(fill), Some((ring, 1.)));
            }
            if le.is_editing || n == 2 {
                for m in get_editor_mid_points(e, scene, z, le.is_editing).into_iter().flatten() {
                    o.circle(v.to_screen(m), POINT / 2., Some(t.themed(177, 151, 252, 0.7)), None);
                }
            }
            if !le.is_dragging {
                let hi = t.themed(105, 101, 219, 0.4);
                let hp = le.hover_point_index;
                if let Some(m) = le.segment_mid_point_hovered_coords {
                    o.circle(v.to_screen(m), POINT, Some(hi), None);
                } else if hp >= 0 && (hp as usize) < n && (!e.is_elbow_arrow() || hp == 0 || hp as usize == n - 1)
                    && !(le.is_editing && le.selected_points_indices.as_ref().is_some_and(|s| s.contains(&(hp as usize)))) {
                    o.circle(v.to_screen(pts[hp as usize]), POINT, Some(hi), None);
                }
            }
        }
        if !creating && !editing_line && self.text.is_none() {
            let show_box = has_bounding_box(&sel, self.linear_editing(), false);
            // `renderSelectionBorder`: 1px; dashed 8 / 4 for locked elements and groups
            let dashed = Some([8., 4.]);
            let locked_col = t.themed(0xce, 0xd4, 0xda, 1.);
            if show_box {
                let (ca, cb) = (v.to_scene([0., 0.]), v.to_scene(self.size));
                let margin = 64. / z;
                let off = |e: &Element| !e.is_linear() && !e.is_freedraw() && {
                    let (mx, my, r) = (e.x + e.width / 2., e.y + e.height / 2., e.width.hypot(e.height) / 2. + margin);
                    mx + r < ca[0] || mx - r > cb[0] || my + r < ca[1] || my - r > cb[1]
                };
                for e in &sel {
                    if off(e) || is_selected_via_group(&self.app.selected_group_ids, self.app.editing_group_id.as_deref(), e) { continue; }
                    if sel.len() == 1 && e.is_elbow_arrow() && e.is_arrow_bound() { continue; }
                    let [x1, y1, x2, y2, cx, cy] = get_element_absolute_coords(e, scene, true);
                    let pad = if e.is_image() || self.app.cropping_element_id.as_deref() == Some(e.id.as_str()) { 0. } else { DEFAULT_TRANSFORM_HANDLE_SPACING * 2. };
                    let (col, dash) = if e.locked { (locked_col, dashed) } else { (t.accent(), None) };
                    o.rect(&v, [x1, y1, x2, y2], [cx, cy], e.angle, pad, col, dash);
                }
                let els = scene.elements_including_deleted();
                let mut groups = get_selected_group_ids(&self.app.selected_group_ids);
                if let Some(g) = &self.app.editing_group_id { groups.push(g.clone()); }
                for g in groups {
                    let members: Vec<&Element> = get_elements_in_group(els, &g).into_iter().filter(|e| !e.is_deleted).collect();
                    if members.is_empty() { continue; }
                    let [x1, y1, x2, y2] = get_common_bounds(members.iter().copied(), scene);
                    let col = if members.iter().any(|e| e.locked) { locked_col } else { t.themed(0, 0, 0, 1.) };
                    o.rect(&v, [x1, y1, x2, y2], [(x1 + x2) / 2., (y1 + y2) / 2.], 0., DEFAULT_TRANSFORM_HANDLE_SPACING * 2., col, dashed);
                }
            }
            let rotating = matches!(&self.gesture, Some(Gesture::Select(s)) if s.resize.as_ref().is_some_and(|r| r.handle == HandleType::Rotation && r.started));
            if let Some(e) = self.app.cropping_element_id.as_deref().and_then(|c| scene.get_non_deleted_element(c)).filter(|e| e.is_image()) {
                if !self.app.is_cropping { crop_handles(&mut o, &t, &v, e, self); }
            } else if sel.len() == 1 && show_box {
                let hs = get_transform_handles(sel[0], z, scene, PointerType::Mouse, get_omit_sides_for_editor(true));
                handles(&mut o, &t, &v, &hs);
            } else if sel.len() > 1 && !rotating && !sel.iter().any(|e| e.locked) {
                let [x1, y1, x2, y2] = get_common_bounds(sel.iter().copied(), scene);
                o.rect(&v, [x1, y1, x2, y2], [(x1 + x2) / 2., (y1 + y2) / 2.], 0., DEFAULT_TRANSFORM_HANDLE_SPACING * 2., t.accent(), Some([2., 2.]));
                let omit = if sel.iter().any(|e| e.is_frame_like()) { OMIT_SIDES_FOR_FRAME } else { get_omit_sides_for_editor(true) };
                let hs = get_transform_handles_from_coords([x1, y1, x2, y2, (x1 + x2) / 2., (y1 + y2) / 2.], 0., z, PointerType::Mouse, omit, 4., DEFAULT_TRANSFORM_HANDLE_SPACING);
                handles(&mut o, &t, &v, &hs);
            }
        }
        // snap lines (`renderSnaps`: #ff6b6b, dark #ff9090)
        let snap = Color { rgb: if dark { Rgba::rgb(0xff, 0x90, 0x90) } else { Rgba::rgb(0xff, 0x6b, 0x6b) }, alpha: 1. };
        let cross = |o: &mut Overlay, c: [f64; 2]| {
            o.line(vec![[c[0] - 2., c[1] - 2.], [c[0] + 2., c[1] + 2.]], false, snap, 1., None);
            o.line(vec![[c[0] + 2., c[1] - 2.], [c[0] - 2., c[1] + 2.]], false, snap, 1., None);
        };
        for l in &self.snap_lines {
            match l {
                SnapLine::Points(ps) => {
                    if ps.len() > 1 { o.line(vec![v.to_screen(ps[0]), v.to_screen(ps[ps.len() - 1])], false, snap, 1., None); }
                    for p in ps { cross(&mut o, v.to_screen(*p)); }
                }
                SnapLine::Pointer { points, .. } => {
                    cross(&mut o, v.to_screen(points[0]));
                    o.line(vec![v.to_screen(points[0]), v.to_screen(points[1])], false, snap, 1., None);
                }
                SnapLine::Gap { direction, points } => {
                    let (a, b) = (v.to_screen(points[0]), v.to_screen(points[1]));
                    let horizontal = matches!(direction, LineDirection::Horizontal);
                    let mid = [(a[0] + b[0]) / 2., (a[1] + b[1]) / 2.];
                    let tick = |o: &mut Overlay, c: [f64; 2], len: f64| if horizontal {
                        o.line(vec![[c[0], c[1] - len], [c[0], c[1] + len]], false, snap, 1., None)
                    } else {
                        o.line(vec![[c[0] - len, c[1]], [c[0] + len, c[1]]], false, snap, 1., None)
                    };
                    tick(&mut o, a, 8.);
                    if horizontal { tick(&mut o, [mid[0] - 2., mid[1]], 4.); tick(&mut o, [mid[0] + 2., mid[1]], 4.); }
                    else { tick(&mut o, [mid[0], mid[1] - 2.], 4.); tick(&mut o, [mid[0], mid[1] + 2.], 4.); }
                    tick(&mut o, b, 8.);
                    o.line(vec![a, b], false, snap, 1., None);
                }
            }
        }
        match &self.gesture {
            // the box selection (`renderSelectionElement`)
            Some(Gesture::Select(s)) => if let Some(r) = s.rect {
                let (a, b) = (v.to_screen([r[0], r[1]]), v.to_screen([r[2], r[3]]));
                o.prims.push(Prim::Poly { pts: vec![a, [b[0], a[1]], b, [a[0], b[1]]], closed: true, stroke: Some(StrokeStyle { color: t.accent(), width: 1., dash: None }), fill: Some(t.themed(0, 0, 200, 0.04)) });
            },
            // `LassoTrail`
            Some(Gesture::Lasso(l)) => {
                let pts: Vec<_> = l.trail.points.iter().map(|p| v.to_screen(*p)).collect();
                let mut f = t.accent();
                f.alpha = 0.05;
                o.prims.push(Prim::Poly { pts, closed: false, stroke: Some(StrokeStyle { color: t.accent(), width: 1., dash: Some([7., 7.]) }), fill: Some(f) });
            }
            // `DrawShapeTrail`
            Some(Gesture::Autoshape(g)) => {
                let pts: Vec<_> = g.points.iter().map(|p| v.to_screen(*p)).collect();
                let w = (self.app.current_item_stroke_width(false) * 0.65 * z).clamp(1.25, 4.) as f32;
                o.line(pts, false, t.faint(), w, None);
            }
            // `EraserTrail`
            Some(Gesture::Eraser(e)) => {
                let pts: Vec<_> = e.points().iter().rev().take(24).rev().map(|p| v.to_screen(*p)).collect();
                o.line(pts, false, t.faint(), 5., None);
            }
            _ => {}
        }
        // the laser's trails (`DEFAULT_LASER_COLOR`, no theme filter)
        for tr in &self.laser_paths {
            let pts: Vec<[f64; 2]> = tr.iter().map(|p| v.to_screen(*p)).collect();
            let cmds = board_model::laser::get_svg_path_from_stroke(&pts, true);
            if !cmds.is_empty() { o.prims.push(Prim::Fill { cmds, color: Color { rgb: Rgba::rgb(255, 0, 0), alpha: 1. } }); }
        }
        // the eraser's ring
        if let Some(r) = self.eraser_ring() {
            o.circle(self.pointer, r, None, Some((t.faint(), 1.)));
        }
        o
    }
}
