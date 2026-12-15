//! The pen, after Excalidraw `App.tsx` @ 3a317b5
//! (`handleFreeDrawElementOnPointerDown`, the freedraw branches of the
//! pointer move / up handlers, `actionFinalize`). A mouse has no pressure:
//! `simulatePressure` is set and the outline (core `freehand.rs`) thins the
//! stroke by speed. A Force Touch trackpad does (GPUI's `MousePressureEvent`,
//! macOS only): once it reports one the stroke records `pressures`, one per
//! point, as upstream does with `event.pressure` (the points so far take the
//! first; the force-click stage counts as full pressure). Pens and tablets
//! report none through GPUI, and the pointer counts as a mouse, so the
//! streamline stays `DEFAULT_STROKE_STREAMLINE`. The tool stays on after a stroke.

use crate::editor::Editor;
use crate::canvas::{Gesture, Mods};
use board_model::history::CaptureUpdateAction;
use board_model::linear::{FinalizeElement, finalize_element};
use board_model::new_element::new_free_draw_element;
use board_model::types::{ElementType, StrokeOptions};
use crate::Hooks;
use std::collections::BTreeSet;

pub struct FreeDrawGesture { pub id: String }

pub fn down(me: &mut Editor, p: [f64; 2], _: Mods) {
    let frame = me.top_frame_at(p, &BTreeSet::new());
    let mut o = me.current_opts(ElementType::FreeDraw, p[0], p[1]);
    o.frame_id = frame;
    let opts = StrokeOptions { variability: me.app.current_item_stroke_variability, streamline: board_model::consts::DEFAULT_STROKE_STREAMLINE };
    // `simulatePressure = event.pressure === 0.5`: a trackpad pressing already gives one
    let p0 = me.pressure.map(|p| p as f64);
    let e = new_free_draw_element(o, vec![[0., 0.]], p0.into_iter().collect(), p0.is_none(), Some(opts));
    let id = e.id.clone();
    me.insert_new_element(e);
    me.gesture = Some(Gesture::FreeDraw(FreeDrawGesture { id }));
    
}

pub fn drag(me: &mut Editor, g: FreeDrawGesture, p: [f64; 2]) -> Option<Gesture> {
    if let Some(e) = me.scene.get_element(&g.id) {
        let d = [p[0] - e.x, p[1] - e.y];
        if e.points().and_then(|q| q.last()) != Some(&d) {
            let p = me.pressure;
            me.scene.mutate_element(&g.id, true, |e| push(e, d, p));
        }
    }
    
    Some(Gesture::FreeDraw(g))
}

pub fn up(me: &mut Editor, g: FreeDrawGesture, p: [f64; 2]) {
    let Some(e) = me.scene.get_element(&g.id).cloned() else { return };
    let pts = e.points().unwrap_or(&[]);
    let mut d = [p[0] - e.x, p[1] - e.y];
    // a dot: two points apart
    if pts.first() == Some(&d) { d[0] += 0.0001; d[1] += 0.0001; }
    let pr = me.pressure;
    me.scene.mutate_element(&g.id, true, |e| push(e, d, pr));
    let m = me.m.clone();
    let hooks = Hooks(&*m);
    let ctx = crate::lctx(&me.app, &hooks, true);
    let _ = finalize_element(&g.id, None, &FinalizeElement::default(), &mut me.scene, &ctx);
    me.commit(Some(CaptureUpdateAction::Immediately));
}

/// A point, and its pressure unless simulated.
fn push(e: &mut board_model::types::Element, d: [f64; 2], p: Option<f32>) {
    if let board_model::types::Kind::FreeDraw(f) = &mut e.kind {
        f.points.push(d);
        if !f.simulate_pressure { f.pressures.push(p.map_or(f.pressures.last().copied().unwrap_or(0.5), |p| p as f64)); }
    }
}

/// The pen's or trackpad's pressure changed (0 to 1; 0: none): kept for the
/// next point; the first while a stroke simulates it turns that stroke to
/// real pressure.
pub fn pressure(me: &mut Editor, pressure: f32) {
    let p = (pressure.is_finite() && pressure > 0.).then(|| pressure.clamp(0., 1.));
    me.pressure = p;
    let (Some(p), Some(Gesture::FreeDraw(g))) = (p, &me.gesture) else { return };
    let id = g.id.clone();
    me.scene.mutate_element(&id, false, |e| if let board_model::types::Kind::FreeDraw(f) = &mut e.kind && f.simulate_pressure {
        f.simulate_pressure = false;
        f.pressures = vec![p as f64; f.points.len()];
    });
}
