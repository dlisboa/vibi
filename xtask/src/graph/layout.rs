//! A two-level force layout.
//!
//! First the groups are placed as circles. They repel each other, and an edge
//! between two groups pulls them together. Then the nodes of each group are
//! placed inside the circle of their group. A node is also pulled towards the
//! groups that it is connected to, so the edges between groups are short.
//! No random numbers are used: the same input gives the same picture.

use std::collections::BTreeMap;
use std::f64::consts::PI;

/// The golden angle. It spreads points evenly on a spiral.
const GOLDEN: f64 = 2.399_963_229_728_653;
/// Space between two nodes of one group.
const GAP: f64 = 5.0;
/// Space between the nodes and the rim of their group.
const PAD: f64 = 14.0;
/// Space between two groups.
const MARGIN: f64 = 30.0;
/// Space for the name on the top of a group.
const LABEL: f64 = 12.0;
/// The part of a group circle that nodes fill.
const DENSITY: f64 = 0.5;

/// A position.
pub type Point = (f64, f64);

/// An edge between two circles: `(from, to, weight)`.
pub type Link = (usize, usize, f64);

/// A circle around the nodes of one group.
#[derive(Clone, Copy, Debug)]
pub struct Bubble {
    /// The center.
    pub center: Point,
    /// The radius.
    pub radius: f64,
}

/// The result of [`place`].
#[derive(Debug, Default)]
pub struct Placed {
    /// The center of each node.
    pub pos: Vec<Point>,
    /// The circle of each group. A group of one node has none.
    pub bubbles: Vec<Option<Bubble>>,
    /// The width and height of the picture, without a margin.
    pub size: Point,
}

/// Settings of one force simulation.
struct Params {
    iterations: usize,
    /// The longest move of one step, at the start.
    step: f64,
    /// The strength of the pull of an edge.
    attract: f64,
    /// The strength of the pull to the center.
    gravity: f64,
    /// The strength of the push between nodes that do not touch.
    far: f64,
    /// The space between two circles.
    gap: f64,
}

/// A pull of a node to a point: `(x, y, strength from 0 to 1)`.
type Pull = Option<(f64, f64, f64)>;

/// Place nodes. `group[i]` is the group of node `i` and `radius[i]` its
/// radius.
pub fn place(group: &[usize], radius: &[f64], edges: &[Link]) -> Placed {
    let groups = group.iter().max().map_or(0, |m| m + 1);
    let mut members = vec![Vec::new(); groups];
    for (i, g) in group.iter().enumerate() {
        members[*g].push(i);
    }
    let mut degree = vec![0.0; group.len()];
    for (a, b, w) in edges {
        degree[*a] += w;
        degree[*b] += w;
    }
    for list in &mut members {
        list.sort_by(|a, b| degree[*b].total_cmp(&degree[*a]).then(a.cmp(b)));
    }
    let big: Vec<f64> = members.iter().map(|m| group_radius(m, radius)).collect();
    let centers = place_groups(group, &big, edges);
    let mut pos = vec![(0.0, 0.0); group.len()];
    for g in 0..groups {
        let local = place_members(g, &members[g], radius, big[g], &centers, group, edges);
        for (i, node) in members[g].iter().enumerate() {
            pos[*node] = (centers[g].0 + local[i].0, centers[g].1 + local[i].1);
        }
    }
    let bubbles = members
        .iter()
        .zip(&centers)
        .map(|(m, center)| (m.len() > 1).then(|| bubble_around(m, *center, &pos, radius)))
        .collect();
    finish(pos, bubbles, radius)
}

/// The radius of the circle that holds a group.
fn group_radius(members: &[usize], radius: &[f64]) -> f64 {
    if let [only] = members {
        return radius[*only] + GAP;
    }
    let area: f64 = members
        .iter()
        .map(|i| PI * (radius[*i] + GAP).powi(2))
        .sum();
    (area / DENSITY / PI).sqrt() + PAD + LABEL
}

/// The circle around the nodes of a group. It has the center of the group, so
/// it stays inside the circle that the group owns, and no two bubbles touch.
fn bubble_around(members: &[usize], center: Point, pos: &[Point], radius: &[f64]) -> Bubble {
    let reach = members
        .iter()
        .map(|i| (pos[*i].0 - center.0).hypot(pos[*i].1 - center.1) + radius[*i])
        .fold(0.0, f64::max);
    Bubble {
        center,
        radius: reach + PAD * 0.6,
    }
}

/// Move the picture to positive coordinates and measure it.
fn finish(mut pos: Vec<Point>, mut bubbles: Vec<Option<Bubble>>, radius: &[f64]) -> Placed {
    let mut bounds = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    let mut grow = |x: f64, y: f64, r: f64| {
        bounds = (
            bounds.0.min(x - r),
            bounds.1.min(y - r),
            bounds.2.max(x + r),
            bounds.3.max(y + r),
        );
    };
    for (p, r) in pos.iter().zip(radius) {
        grow(p.0, p.1, *r);
    }
    for b in bubbles.iter().flatten() {
        grow(b.center.0, b.center.1, b.radius);
    }
    if pos.is_empty() {
        return Placed::default();
    }
    let (dx, dy) = (-bounds.0, -bounds.1);
    for p in &mut pos {
        *p = (p.0 + dx, p.1 + dy);
    }
    for b in bubbles.iter_mut().flatten() {
        b.center = (b.center.0 + dx, b.center.1 + dy);
    }
    Placed {
        pos,
        bubbles,
        size: (bounds.2 + dx, bounds.3 + dy),
    }
}

/// Place the circles of the groups.
fn place_groups(group: &[usize], big: &[f64], edges: &[Link]) -> Vec<Point> {
    let mut weights: BTreeMap<(usize, usize), f64> = BTreeMap::new();
    for (a, b, w) in edges {
        let (ga, gb) = (group[*a], group[*b]);
        if ga != gb {
            *weights.entry((ga.min(gb), ga.max(gb))).or_default() += w;
        }
    }
    let links: Vec<Link> = weights.into_iter().map(|((a, b), w)| (a, b, w)).collect();
    let mut order: Vec<usize> = (0..big.len()).collect();
    order.sort_by(|a, b| big[*b].total_cmp(&big[*a]).then(a.cmp(b)));
    let average = big.iter().sum::<f64>() / big.len().max(1) as f64;
    let mut pos = vec![(0.0, 0.0); big.len()];
    for (rank, g) in order.iter().enumerate() {
        pos[*g] = on_spiral(rank, average * 1.6);
    }
    let params = Params {
        iterations: 400,
        step: 80.0,
        attract: 0.06,
        gravity: 0.004,
        far: 0.03,
        gap: MARGIN,
    };
    relax(&mut pos, big, &links, &[], None, &params);
    separate(&mut pos, big, MARGIN, None, 200);
    compact(&mut pos, big);
    pos
}

/// Point `n` of a spiral around the origin. `size` sets the space between
/// the points.
fn on_spiral(n: usize, size: f64) -> Point {
    let angle = n as f64 * GOLDEN;
    let distance = size * (n as f64 + 0.5).sqrt();
    (distance * angle.cos(), distance * angle.sin())
}

/// Pull all circles towards the center a little at a time, and push apart the
/// ones that touch. A circle that the forces threw far away comes back, and
/// the picture is as small as the circles allow.
fn compact(pos: &mut [Point], radius: &[f64]) {
    for _ in 0..300 {
        for p in pos.iter_mut() {
            *p = (p.0 * 0.97, p.1 * 0.97);
        }
        separate(pos, radius, MARGIN, None, 6);
    }
    separate(pos, radius, MARGIN, None, 400);
}

/// Place the nodes of group `g` around the center of the group.
fn place_members(
    g: usize,
    members: &[usize],
    radius: &[f64],
    big: f64,
    centers: &[Point],
    group: &[usize],
    edges: &[Link],
) -> Vec<Point> {
    if members.len() == 1 {
        return vec![(0.0, 0.0)];
    }
    let inner = big - PAD;
    let local: BTreeMap<usize, usize> = members.iter().enumerate().map(|(i, m)| (*m, i)).collect();
    let mut links = Vec::new();
    let mut outside = vec![(0.0, 0.0); members.len()];
    for (a, b, w) in edges {
        match (local.get(a), local.get(b)) {
            (Some(i), Some(j)) => links.push((*i, *j, *w)),
            (Some(i), None) => add_pull(&mut outside[*i], centers[g], centers[group[*b]], *w),
            (None, Some(j)) => add_pull(&mut outside[*j], centers[g], centers[group[*a]], *w),
            (None, None) => {}
        }
    }
    let pulls: Vec<Pull> = outside.iter().map(|sum| pull_of(*sum, inner)).collect();
    let radii: Vec<f64> = members.iter().map(|m| radius[*m]).collect();
    let size = inner / (members.len() as f64).sqrt() * 0.9;
    let mut pos: Vec<Point> = (0..members.len()).map(|j| on_spiral(j, size)).collect();
    let params = Params {
        iterations: 250,
        step: 10.0,
        attract: 0.05,
        gravity: 0.012,
        far: 0.05,
        gap: GAP,
    };
    relax(&mut pos, &radii, &links, &pulls, Some(inner), &params);
    separate(&mut pos, &radii, GAP, Some(inner), 200);
    pos
}

/// Add the pull of an edge to a group at `to` to the sum of a node of the
/// group at `from`. The pull has the direction of the other group and the
/// length of the log of the weight.
fn add_pull(sum: &mut Point, from: Point, to: Point, weight: f64) {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let length = dx.hypot(dy).max(1e-9);
    let strength = (1.0 + weight).ln();
    sum.0 += dx / length * strength;
    sum.1 += dy / length * strength;
}

/// The pull on a node, from the sum that `add_pull` made. It goes to a point
/// near the rim of the group, whose circle has the radius `inner`.
fn pull_of(sum: Point, inner: f64) -> Pull {
    let length = sum.0.hypot(sum.1);
    (length > 0.0).then(|| {
        (
            sum.0 / length * inner * 0.8,
            sum.1 / length * inner * 0.8,
            (length / 3.0).min(1.0),
        )
    })
}

/// Run a force simulation. Circles that overlap push each other away. Edges
/// pull the circles together until they almost touch. A cooling limit on the
/// length of a move makes the simulation settle.
fn relax(
    pos: &mut [Point],
    radius: &[f64],
    edges: &[Link],
    pulls: &[Pull],
    clamp: Option<f64>,
    params: &Params,
) {
    let top = edges.iter().map(|e| (1.0 + e.2).ln()).fold(1e-9, f64::max);
    for iteration in 0..params.iterations {
        let heat = 1.0 - iteration as f64 / params.iterations as f64;
        let limit = 1.0 + params.step * heat;
        let mut force = repulsion(pos, radius, params);
        for (a, b, w) in edges {
            let (unit, dist) = direction(pos[*a], pos[*b], *a, *b);
            let rest = radius[*a] + radius[*b] + params.gap;
            if dist > rest {
                let pull = (dist - rest) * params.attract * (1.0 + w).ln() / top;
                shift(&mut force[*a], unit, -pull);
                shift(&mut force[*b], unit, pull);
            }
        }
        for i in 0..pos.len() {
            force[i].0 -= pos[i].0 * params.gravity;
            force[i].1 -= pos[i].1 * params.gravity;
            if let Some(Some((x, y, strength))) = pulls.get(i) {
                force[i].0 += (x - pos[i].0) * 0.04 * strength;
                force[i].1 += (y - pos[i].1) * 0.04 * strength;
            }
            let length = force[i].0.hypot(force[i].1);
            let scale = if length > limit { limit / length } else { 1.0 };
            shift(&mut pos[i], force[i], scale);
        }
        if let Some(inner) = clamp {
            keep_inside(pos, radius, inner);
        }
    }
}

/// The push of all circles on each circle. The push is strong between two
/// circles that touch, and gets weaker with the distance.
fn repulsion(pos: &[Point], radius: &[f64], params: &Params) -> Vec<Point> {
    let mut force = vec![(0.0, 0.0); pos.len()];
    for i in 0..pos.len() {
        for j in i + 1..pos.len() {
            let (unit, dist) = direction(pos[i], pos[j], i, j);
            let touch = radius[i] + radius[j] + params.gap;
            let push = if dist < touch {
                (touch - dist) * 0.5 + touch * 0.02
            } else {
                touch * touch * params.far / dist
            };
            shift(&mut force[i], unit, push);
            shift(&mut force[j], unit, -push);
        }
    }
    force
}

/// Push overlapping circles apart until none overlaps, or for `rounds` rounds.
fn separate(pos: &mut [Point], radius: &[f64], gap: f64, clamp: Option<f64>, rounds: usize) {
    for _ in 0..rounds {
        let mut moved = false;
        for i in 0..pos.len() {
            for j in i + 1..pos.len() {
                let (unit, dist) = direction(pos[i], pos[j], i, j);
                let touch = radius[i] + radius[j] + gap;
                if dist < touch - 0.01 {
                    let half = (touch - dist) / 2.0 + 0.01;
                    shift(&mut pos[i], unit, half);
                    shift(&mut pos[j], unit, -half);
                    moved = true;
                }
            }
        }
        if let Some(inner) = clamp {
            keep_inside(pos, radius, inner);
        }
        if !moved {
            break;
        }
    }
}

/// Add `by` times the vector `v` to a point.
fn shift(p: &mut Point, v: Point, by: f64) {
    p.0 += v.0 * by;
    p.1 += v.1 * by;
}

/// Move each circle into the disc of radius `inner` around the origin.
fn keep_inside(pos: &mut [Point], radius: &[f64], inner: f64) {
    for (p, r) in pos.iter_mut().zip(radius) {
        let limit = (inner - r).max(0.0);
        let length = p.0.hypot(p.1);
        if length > limit {
            let scale = limit / length;
            *p = (p.0 * scale, p.1 * scale);
        }
    }
}

/// The unit vector from `b` to `a` and the distance. Two equal points get a
/// direction that depends on their indices.
fn direction(a: Point, b: Point, i: usize, j: usize) -> (Point, f64) {
    let (dx, dy) = (a.0 - b.0, a.1 - b.1);
    let dist = dx.hypot(dy);
    if dist < 1e-6 {
        let angle = (i * 7 + j * 13) as f64;
        return ((angle.cos(), angle.sin()), 1e-6);
    }
    ((dx / dist, dy / dist), dist)
}

#[cfg(test)]
mod tests {
    use super::*;

    type Sample = (Vec<usize>, Vec<f64>, Vec<Link>);

    fn distance(a: Point, b: Point) -> f64 {
        (a.0 - b.0).hypot(a.1 - b.1)
    }

    /// Four groups of ten nodes. Groups 0 and 1 are linked. Group 3 is alone.
    fn sample() -> Sample {
        let group: Vec<usize> = (0..40).map(|i| i / 10).collect();
        let radius = vec![6.0; 40];
        let mut edges = Vec::new();
        for i in 0..9 {
            edges.push((i, i + 1, 1.0));
            edges.push((10 + i, 11 + i, 1.0));
        }
        for i in 0..10 {
            edges.push((i, 10 + i, 3.0));
        }
        edges.push((20, 21, 1.0));
        (group, radius, edges)
    }

    #[test]
    fn nodes_do_not_overlap() {
        let (group, radius, edges) = sample();
        let placed = place(&group, &radius, &edges);
        for i in 0..40 {
            for j in i + 1..40 {
                let gap = distance(placed.pos[i], placed.pos[j]) - radius[i] - radius[j];
                assert!(gap > -0.5, "nodes {i} and {j} overlap by {}", -gap);
            }
        }
    }

    #[test]
    fn bubbles_hold_their_nodes_and_do_not_touch() {
        let (group, radius, edges) = sample();
        let placed = place(&group, &radius, &edges);
        for (i, g) in group.iter().enumerate() {
            let b = placed.bubbles[*g].expect("a bubble");
            assert!(distance(placed.pos[i], b.center) + radius[i] <= b.radius + 0.01);
        }
        let bubbles: Vec<Bubble> = placed.bubbles.iter().flatten().copied().collect();
        for (i, a) in bubbles.iter().enumerate() {
            for b in &bubbles[i + 1..] {
                assert!(
                    distance(a.center, b.center) > a.radius + b.radius,
                    "bubbles overlap"
                );
            }
        }
    }

    #[test]
    fn linked_groups_sit_next_to_each_other() {
        let (group, radius, edges) = sample();
        let placed = place(&group, &radius, &edges);
        let (a, b) = (
            placed.bubbles[0].expect("a bubble"),
            placed.bubbles[1].expect("a bubble"),
        );
        let gap = distance(a.center, b.center) - a.radius - b.radius;
        assert!(gap <= MARGIN + 2.0 * PAD + 2.0, "the gap is {gap}");
    }

    #[test]
    fn layout_is_deterministic_and_fits_the_size() {
        let (group, radius, edges) = sample();
        let first = place(&group, &radius, &edges);
        let second = place(&group, &radius, &edges);
        assert_eq!(first.pos, second.pos);
        for p in &first.pos {
            assert!(p.0 >= 0.0 && p.1 >= 0.0 && p.0 <= first.size.0 && p.1 <= first.size.1);
        }
    }

    #[test]
    fn empty_input_is_fine() {
        assert!(place(&[], &[], &[]).pos.is_empty());
        let one = place(&[0], &[5.0], &[]);
        assert_eq!(one.pos.len(), 1);
        assert!(one.bubbles[0].is_none());
    }
}
