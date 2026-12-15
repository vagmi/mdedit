//! Ellipse arcs (pie wedges). Port of Excalidraw
//! `packages/element/src/ellipseArc.ts` @ 0d9da45 (added by f50332d53).
//!
//! An ellipse may draw only the wedge between its centre and an arc. The
//! angles are the ellipse's parametric ones (as `CanvasRenderingContext2D.
//! ellipse` takes them), clockwise from 3 o'clock, so a wedge keeps its share
//! of the area whatever the ellipse's proportions. The element's box stays
//! the whole ellipse's.

use crate::math::{Point, point_rotate_rads};
use crate::types::{Element, Kind};
use serde_json::{Value, json};
use std::f64::consts::PI;

const FULL_TURN: f64 = PI * 2.;
/// A sweep this close to a full turn would draw as a slit in the ellipse.
const TOLERANCE: f64 = 1e-6;

/// `EllipseArc`: `start` in [0, 2π), `sweep` in (0, 2π]; at 2π the whole
/// ellipse is drawn and the arc is only kept for its start.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EllipseArc { pub start: f64, pub sweep: f64 }

/// `DEFAULT_ELLIPSE_ARC_START`: 12 o'clock, from where a sweep runs as a pie
/// chart's or a clock's does.
pub const DEFAULT_ELLIPSE_ARC_START: f64 = PI * 3. / 2.;

/// The element's arc, if it's an ellipse that has one.
pub fn arc_of(e: &Element) -> Option<EllipseArc> { if let Kind::Ellipse { arc } = &e.kind { *arc } else { None } }

/// `getEllipseArc`: the arc an ellipse draws, all of it from the default
/// start when it has none set.
pub fn get_ellipse_arc(e: &Element) -> EllipseArc { arc_of(e).unwrap_or(EllipseArc { start: DEFAULT_ELLIPSE_ARC_START, sweep: FULL_TURN }) }

/// `getEllipseArcPoint`: the point of the ellipse at an angle of its arc,
/// where the element's rotation has it.
pub fn get_ellipse_arc_point(e: &Element, angle: f64) -> Point {
    let (rx, ry) = (e.width / 2., e.height / 2.);
    let center = [e.x + rx, e.y + ry];
    point_rotate_rads([center[0] + rx * angle.cos(), center[1] + ry * angle.sin()], center, e.angle)
}

/// `isPartialEllipseArc`: the arc leaves some of its ellipse out, making it a
/// wedge.
pub fn is_partial_ellipse_arc(arc: Option<EllipseArc>) -> bool { arc.is_some_and(|a| a.sweep < FULL_TURN - TOLERANCE) }

/// `isEllipseArcElement`: an ellipse of which only a wedge is drawn.
pub fn is_ellipse_arc_element(e: &Element) -> bool { is_partial_ellipse_arc(arc_of(e)) }

/// `normalizeEllipseArc`: the start within a turn and the sweep within a
/// full one, or None when it says nothing: anything malformed, an empty
/// sweep, and the whole ellipse from the default start. (The whole ellipse
/// from another start stays, so the start isn't lost while the sweep changes.)
pub fn normalize_ellipse_arc(start: f64, sweep: f64) -> Option<EllipseArc> {
    if !start.is_finite() || sweep.is_nan() || sweep <= 0. { return None; }
    let start = ((start % FULL_TURN) + FULL_TURN) % FULL_TURN;
    if sweep < FULL_TURN - TOLERANCE { return Some(EllipseArc { start, sweep }); }
    ((start - DEFAULT_ELLIPSE_ARC_START).abs() >= TOLERANCE).then_some(EllipseArc { start, sweep: FULL_TURN })
}

/// `normalizeEllipseArc` of a JSON value (`{start, sweep}` numbers).
pub fn normalize_ellipse_arc_value(v: Option<&Value>) -> Option<EllipseArc> {
    let o = v?.as_object()?;
    normalize_ellipse_arc(o.get("start")?.as_f64()?, o.get("sweep")?.as_f64()?)
}

/// The arc as a file writes it.
pub fn ellipse_arc_value(arc: Option<EllipseArc>) -> Value { arc.map_or(Value::Null, |a| json!({"start": a.start, "sweep": a.sweep})) }

/// `flipEllipseArc`: the arc mirrored along the x and/or the y axis.
pub fn flip_ellipse_arc(arc: EllipseArc, flip_x: bool, flip_y: bool) -> Option<EllipseArc> {
    let mut start = arc.start;
    // an angle mirrors to π - angle, which turns the arc's end into its start
    if flip_x { start = PI - start - arc.sweep; }
    if flip_y { start = -start - arc.sweep; }
    normalize_ellipse_arc(start, arc.sweep)
}

/// `ellipseArcIncludesAngle`: the arc takes in the angle (as the arc's
/// angles: clockwise from 3 o'clock, parametric).
pub fn ellipse_arc_includes_angle(arc: EllipseArc, angle: f64, tolerance: f64) -> bool {
    let from_start = (((angle - arc.start) % FULL_TURN) + FULL_TURN) % FULL_TURN;
    from_start <= arc.sweep + tolerance || from_start >= FULL_TURN - tolerance
}
