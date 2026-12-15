//! Draw to shape (⇧X), after Excalidraw `App.drawshape.ts` and the
//! `autoshape` branches of `App.tsx` @ 3a317b5: the stroke is a trail
//! (`drawShapeTrail.ts`), the shape it is recognized as shows meanwhile at
//! 70% (core `convert_to_shape`), and the release inserts it: a line touching
//! a shape becomes an arrow, arrows bind. The tool stays on and the new
//! element isn't selected. Differs: the trail is a plain polyline at the
//! trail's width (upstream animates a tapered laser trail), and the preview
//! is drawn in the scene (upstream's `newElement`), taken out before the
//! release inserts the result.

use crate::editor::Editor;
use crate::canvas::{Gesture, Mods};
use board_model::convert_to_shape::{draw_shape_preview, finalize_draw_shape, is_draw_shape_preview_equal};
use board_model::history::CaptureUpdateAction;
use board_model::types::Element;
use crate::Hooks;

pub struct AutoshapeGesture { pub points: Vec<[f64; 2]>, pub preview: Option<Element> }

pub fn down(me: &mut Editor, p: [f64; 2], _: Mods) {
    me.multi = None;
    me.gesture = Some(Gesture::Autoshape(AutoshapeGesture { points: vec![p], preview: None }));
    
}

/// Takes the preview out of the scene (it never was a step).
fn remove_preview(me: &mut Editor, id: &str) {
    if me.scene.get_element(id).is_none() { return; }
    let els: Vec<_> = me.scene.elements_including_deleted().iter().filter(|x| x.id != id).cloned().collect();
    me.scene.replace_all_elements(els);
}

/// `convertToShapeHandlePointerMoveFromPointerDown`.
pub fn drag(me: &mut Editor, mut g: AutoshapeGesture, p: [f64; 2]) -> Option<Gesture> {
    if g.points.last() == Some(&p) { return Some(Gesture::Autoshape(g)); }
    g.points.push(p);
    let frames: Vec<Element> = me.scene.non_deleted_frame_likes().cloned().collect();
    let frames: Vec<&Element> = frames.iter().collect();
    let next = draw_shape_preview(&g.points, &me.app, &me.scene, &frames, g.preview.as_ref());
    match (&g.preview, &next) {
        (Some(a), Some(b)) if a.id == b.id => if !is_draw_shape_preview_equal(Some(a), b) { let b = b.clone(); me.scene.mutate_element(&a.id, true, |e| *e = b); },
        _ => {
            if let Some(a) = &g.preview { remove_preview(me, &a.id); }
            if let Some(b) = &next { me.insert_new_element(b.clone()); }
        }
    }
    g.preview = next;
    
    Some(Gesture::Autoshape(g))
}

/// `AppDrawShape.finalize` (through `actionFinalize`).
pub fn up(me: &mut Editor, g: AutoshapeGesture, p: [f64; 2]) {
    let mut points = g.points;
    if points.last() != Some(&p) { points.push(p); }
    if let Some(a) = &g.preview { remove_preview(me, &a.id); }
    let m = me.m.clone();
    let hooks = Hooks(&*m);
    let a = me.app.clone();
    let made = finalize_draw_shape(&mut me.scene, &points, g.preview.as_ref(), &a, &hooks).is_some();
    me.commit(Some(if made { CaptureUpdateAction::Immediately } else { CaptureUpdateAction::Never }));
}
