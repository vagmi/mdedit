//! The laser pointer, after Excalidraw `App.tsx`'s laser branches (pointer
//! down `laserTrails.startPath`, move `addPointToPath`, up `endPath`; the
//! tool stays on) and `animatedTrail.ts`'s animation (from quiet-md's
//! `tools/laser.rs`): while a trail is drawn or fading, each frame
//! (`Editor::frame`) works out its outline (the model's `laser.rs`) into
//! `Editor::laser_paths`, for the host to paint in `DEFAULT_LASER_COLOR`; it
//! never enters the scene, the history or the file. Times are the inputs'.

use crate::editor::Editor;
use crate::canvas::Gesture;

pub fn down(me: &mut Editor, p: [f64; 2]) {
    me.laser.start_path(p[0], p[1], me.now);
    me.gesture = Some(Gesture::Laser);
}

pub fn drag(me: &mut Editor, p: [f64; 2]) -> Option<Gesture> {
    me.laser.add_point_to_path(p[0], p[1], me.now);
    Some(Gesture::Laser)
}

pub fn up(me: &mut Editor, _at: [f64; 2]) {
    me.laser.end_path();
}

/// A frame at `now`: the trails' outlines (`onFrame`).
pub(crate) fn tick(me: &mut Editor, now: f64) {
    if !me.laser.is_active() { me.laser_paths.clear(); return; }
    me.laser_paths = me.laser.frame(now, me.app.zoom).into_iter().flatten().filter(|o| !o.is_empty()).collect();
}
