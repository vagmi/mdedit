//! Elements taken apart into segments and cubics for hit tests. Port of the
//! shape half of Excalidraw `element/src/utils.ts` @ 0d9da45
//! (`deconstructLinearOrFreeDrawElement`, `getLinearElementPathSegments`,
//! `deconstructRectanguloidElement`, `getDiamondBaseCorners`,
//! `deconstructDiamondElement`, `getAllMidpoints`). The midpoint snapping and
//! fixed-point projection of the same file need binding and come with it.
//! Upstream caches results per version; callers cache here.

use super::bounds::{element_center_point, get_diamond_points};
use super::math::*;
use super::shape::{Op, generate_linear_collision_shape};
use super::sticky::get_sticky_note_corner_radius;
use super::types::{Element, ElementType};
use super::utils::{ElementsMap, get_corner_radius};

/// Segments and cubics.
pub type ElementParts = (Vec<Segment>, Vec<Curve>);

/// A piece of a linear element's path.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LinearPathSegment { Line(Segment), Curve(Curve) }

impl LinearPathSegment {
    pub fn length(&self) -> f64 { match *self { LinearPathSegment::Line(s) => point_distance(s[0], s[1]), LinearPathSegment::Curve(c) => curve_length(c) } }
    /// Parameter (0-1) of the closest point and its distance.
    pub fn closest_parameter(&self, p: Point) -> (f64, f64) {
        match *self {
            LinearPathSegment::Curve(c) => { let t = curve_closest_parameter(c, p, 1e-3); (t, point_distance(p, bezier_equation(c, t))) }
            LinearPathSegment::Line(s) => { let t = line_segment_closest_parameter(p, s); (t, point_distance(p, line_segment_point_at(s, t))) }
        }
    }
    pub fn length_at_parameter(&self, t: f64, length: f64) -> f64 { match *self { LinearPathSegment::Curve(c) => curve_length_at_parameter(c, t), LinearPathSegment::Line(_) => t * length } }
    pub fn point_at_length(&self, fraction: f64, length: f64) -> Point {
        match *self { LinearPathSegment::Curve(c) => curve_point_at_length(c, fraction, Some(length)), LinearPathSegment::Line(s) => line_segment_point_at(s, fraction) }
    }
}

/// `deconstructLinearOrFreeDrawElement`: the **rotated** parts of a line,
/// arrow or freedraw outline, in scene coordinates.
pub fn deconstruct_linear_or_freedraw_element(e: &Element, map: &dyn ElementsMap) -> ElementParts {
    let ops = generate_linear_collision_shape(e, map);
    let (mut lines, mut curves) = (vec![], vec![]);
    let g = |p: Point| [e.x + p[0], e.y + p[1]];
    for i in 0..ops.len() {
        let Some(prev) = i.checked_sub(1).map(|j| ops[j].end()) else { continue };
        match ops[i] {
            Op::Move(_) => {}
            Op::LineTo(p) => lines.push([g(prev), g(p)]),
            Op::BCurveTo(a, b, c) => curves.push([g(prev), g(a), g(b), g(c)]),
        }
    }
    (lines, curves)
}

/// `getLinearElementPathSegments`: elbow arrows as their unrounded route.
pub fn get_linear_element_path_segments(e: &Element, map: &dyn ElementsMap) -> Vec<LinearPathSegment> {
    if e.is_elbow_arrow() {
        let p = e.points().unwrap_or(&[]);
        return p.windows(2).map(|w| LinearPathSegment::Line([[e.x + w[0][0], e.y + w[0][1]], [e.x + w[1][0], e.y + w[1][1]]])).collect();
    }
    let (lines, curves) = deconstruct_linear_or_freedraw_element(e, map);
    if !curves.is_empty() { curves.into_iter().map(LinearPathSegment::Curve).collect() } else { lines.into_iter().map(LinearPathSegment::Line).collect() }
}

fn offset_corners(base: [Curve; 4], offset: f64) -> Vec<Vec<Curve>> {
    if offset > 0. {
        base.iter().map(|&c| curve_catmull_rom_cubic_approx_points(&curve_offset_points(c, offset, 50), 0.5).unwrap_or_default()).collect()
    } else { base.iter().map(|&c| vec![c]).collect() }
}

fn sides_and_corners(corners: Vec<Vec<Curve>>) -> ElementParts {
    let last = |i: usize| corners[i][corners[i].len() - 1][3];
    let sides = vec![[last(0), corners[1][0][0]], [last(1), corners[2][0][0]], [last(2), corners[3][0][0]], [last(3), corners[0][0][0]]];
    (sides, corners.into_iter().flatten().collect())
}

/// `deconstructRectanguloidElement`: **unrotated** sides and corner cubics,
/// grown by `offset`.
pub fn deconstruct_rectanguloid_element(e: &Element, offset: f64) -> ElementParts {
    let mut radius = if e.ty() == ElementType::StickyNote { get_sticky_note_corner_radius(e) } else { get_corner_radius(e.width.min(e.height), e) };
    if radius == 0. { radius = 0.01; }
    let r = [[e.x, e.y], [e.x + e.width, e.y + e.height]];
    let top = [[r[0][0] + radius, r[0][1]], [r[1][0] - radius, r[0][1]]];
    let right = [[r[1][0], r[0][1] + radius], [r[1][0], r[1][1] - radius]];
    let bottom = [[r[0][0] + radius, r[1][1]], [r[1][0] - radius, r[1][1]]];
    let left = [[r[0][0], r[1][1] - radius], [r[0][0], r[0][1] + radius]];
    let k = |a: Point, cx: f64, cy: f64| [a[0] + 2. / 3. * (cx - a[0]), a[1] + 2. / 3. * (cy - a[1])];
    let base = [
        [left[1], k(left[1], r[0][0], r[0][1]), k(top[0], r[0][0], r[0][1]), top[0]],
        [top[1], k(top[1], r[1][0], r[0][1]), k(right[0], r[1][0], r[0][1]), right[0]],
        [right[1], k(right[1], r[1][0], r[1][1]), k(bottom[1], r[1][0], r[1][1]), bottom[1]],
        [bottom[0], k(bottom[0], r[0][0], r[1][1]), k(left[0], r[0][0], r[1][1]), left[0]],
    ];
    sides_and_corners(offset_corners(base, offset))
}

/// `getDiamondBaseCorners`: right, bottom, left, top corner cubics.
pub fn get_diamond_base_corners(e: &Element) -> [Curve; 4] {
    let [tx, ty, rx, ry, bx, by, lx, ly] = get_diamond_points(e);
    let v = if e.roundness.is_some() { get_corner_radius((tx - lx).abs(), e) } else { (tx - lx) * 0.01 };
    let h = if e.roundness.is_some() { get_corner_radius((ry - ty).abs(), e) } else { (ry - ty) * 0.01 };
    let (top, right, bottom, left) = ([e.x + tx, e.y + ty], [e.x + rx, e.y + ry], [e.x + bx, e.y + by], [e.x + lx, e.y + ly]);
    [
        [[right[0] - v, right[1] - h], right, right, [right[0] - v, right[1] + h]],
        [[bottom[0] + v, bottom[1] - h], bottom, bottom, [bottom[0] - v, bottom[1] - h]],
        [[left[0] + v, left[1] + h], left, left, [left[0] + v, left[1] - h]],
        [[top[0] - v, top[1] + h], top, top, [top[0] + v, top[1] + h]],
    ]
}

/// `deconstructDiamondElement`: **unrotated** sides and corner cubics.
pub fn deconstruct_diamond_element(e: &Element, offset: f64) -> ElementParts { sides_and_corners(offset_corners(get_diamond_base_corners(e), offset)) }

/// `deconstructEllipseArcElement` (upstream f50332d53): the outline of an
/// ellipse's wedge, **unrotated**: the two edges from the centre and the arc
/// as cubics (a cubic follows up to an eighth of an ellipse to within a few
/// millionths of its radius). With an `offset`, the outline that far outside
/// the wedge: the edges moved sideways, the arc on a larger ellipse, straight
/// joins between. (Upstream caches it per version; callers cache here.)
pub fn deconstruct_ellipse_arc_element(e: &Element, offset: f64) -> ElementParts {
    let Some(arc) = crate::ellipse_arc::arc_of(e) else { return (vec![], vec![]) };
    let (cx, cy, rx, ry) = (e.x + e.width / 2., e.y + e.height / 2., e.width / 2., e.height / 2.);
    let (start, sweep) = (arc.start, arc.sweep);
    let end = start + sweep;
    let point_at = |a: f64, extra: f64| [cx + (rx + extra) * a.cos(), cy + (ry + extra) * a.sin()];
    let pieces = ((sweep / (std::f64::consts::PI / 4.)).ceil() as usize).max(1);
    let step = sweep / pieces as f64;
    let handle = 4. / 3. * (step / 4.).tan();
    let curves: Vec<Curve> = (0..pieces).map(|i| {
        let from = start + i as f64 * step;
        let to = from + step;
        let [fx, fy] = point_at(from, offset);
        let [tx, ty] = point_at(to, offset);
        [[fx, fy], [fx - handle * (rx + offset) * from.sin(), fy + handle * (ry + offset) * from.cos()],
            [tx + handle * (rx + offset) * to.sin(), ty - handle * (ry + offset) * to.cos()], [tx, ty]]
    }).collect();
    let center = [cx, cy];
    let lines = if offset == 0. {
        vec![[center, point_at(start, 0.)], [point_at(end, 0.), center]]
    } else {
        // how far to move an edge sideways, away from the wedge: across the
        // edge, on the side the arc doesn't run to (for the end edge: runs from)
        let sideways = |angle: f64, away: f64| {
            let [x, y] = point_at(angle, 0.);
            let len = (x - cx).hypot(y - cy);
            let len = if len == 0. { 1. } else { len };
            let across = [-(y - cy) / len, (x - cx) / len];
            // the direction the arc runs in at this angle
            let along = [-rx * angle.sin(), ry * angle.cos()];
            let dot = across[0] * along[0] + across[1] * along[1];
            // (JS Math.sign: 0 for 0)
            let sign = if dot > 0. { 1. } else if dot < 0. { -1. } else { 0. } * away;
            [across[0] * sign * offset, across[1] * sign * offset]
        };
        let moved = |p: Point, by: [f64; 2]| [p[0] + by[0], p[1] + by[1]];
        let (ss, es) = (sideways(start, -1.), sideways(end, 1.));
        let (start_edge_end, end_edge_start) = (moved(point_at(start, 0.), ss), moved(point_at(end, 0.), es));
        let (start_center, end_center) = (moved(center, ss), moved(center, es));
        vec![[start_center, start_edge_end], [start_edge_end, point_at(start, offset)], [point_at(end, offset), end_edge_start],
            [end_edge_start, end_center], [end_center, start_center]]
    };
    (lines, curves)
}

/// `getClosestPointOnEllipseArcOutline`: the point of a wedge's outline
/// nearest to `p` (upstream f50332d53).
pub fn get_closest_point_on_ellipse_arc_outline(e: &Element, map: &dyn ElementsMap, p: Point) -> Point {
    let c = element_center_point(e, map, 0., 0.);
    // against the outline as it is before the element's rotation
    let r = point_rotate_rads(p, c, -e.angle);
    let (edges, curves) = deconstruct_ellipse_arc_element(e, 0.);
    let candidates = edges.iter().map(|&[from, to]| {
        let t = line_segment_closest_parameter(r, [from, to]);
        [from[0] + (to[0] - from[0]) * t, from[1] + (to[1] - from[1]) * t]
    }).chain(curves.iter().map(|&k| curve_closest_point(k, r, 1e-3)));
    let closest = candidates.fold(None::<Point>, |best, q| match best { Some(b) if point_distance(b, r) <= point_distance(q, r) => Some(b), _ => Some(q) });
    point_rotate_rads(closest.unwrap_or(c), c, e.angle)
}

/// `getAllMidpoints`: right, bottom, left, top midpoints of the outline.
/// (An ellipse's wedge has none upstream: the callers that snap to them
/// check `is_ellipse_arc_element` first.)
pub fn get_all_midpoints(e: &Element, map: &dyn ElementsMap) -> [Point; 4] {
    let c = element_center_point(e, map, 0., 0.);
    if e.ty() == ElementType::Diamond { return get_diamond_base_corners(e).map(|k| point_rotate_rads(bezier_equation(k, 0.5), c, e.angle)); }
    [[e.width, e.height / 2.], [e.width / 2., e.height], [0., e.height / 2.], [e.width / 2., 0.]].map(|[x, y]| point_rotate_rads([e.x + x, e.y + y], c, e.angle))
}
