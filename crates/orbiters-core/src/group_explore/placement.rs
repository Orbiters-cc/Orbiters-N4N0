//! Where the groups of Explore stand (batch 1260): by the friends they share, as [`super::layout`] and [`super::space`] settle them,
//! or in steps of what is known of each: how large it is, when it posted last, how long the person was in its instances. A step is a
//! disc (in space a ball), the steps stand in their order, and the groups nothing is known of have one of their own, the last.
//!
//! Only what is on hand decides: what VRChat's lists of groups already gave, and this computer's history. Nothing is asked for it.
//! (A group's languages are in its own page alone, a request a group: no placement by language.)
use super::space::{direction, P3};
use super::{radius, Graph, Input};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Placement {
    /// By the friends the groups share: the communities.
    #[default]
    Shared,
    Size,
    LastPost,
    TimeSpent,
}

impl Placement {
    pub const ALL: [Placement; 4] = [Placement::Shared, Placement::Size, Placement::LastPost, Placement::TimeSpent];
}

/// What the groups of a disc have in common.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Members, from one number up to, not with, another (0: no end).
    Members(u32, u32),
    /// The last post less than so many days ago, and not in the step before; 0: longer ago than any.
    PostedWithin(u32),
    NeverPosted,
    /// Hours in its instances, from, to (0: no end).
    Hours(u32, u32),
    NeverThere,
    /// Not known.
    Unknown,
}

/// A step's groups, the heaviest first, and where they stand.
#[derive(Clone, Debug, PartialEq)]
pub struct Cluster {
    pub step: Step,
    /// Nodes of the graph.
    pub nodes: Vec<u32>,
    pub centre: [f32; 2],
    pub radius: f32,
    /// The ball it is in space, about the same way round.
    pub centre3: P3,
    pub radius3: f32,
}

const MEMBERS: [u32; 6] = [0, 25, 100, 500, 2_000, 10_000];
const DAYS: [u32; 4] = [7, 30, 90, 365];
const HOURS: [u32; 5] = [0, 1, 5, 20, 100];

fn between(edges: &[u32], n: u32) -> (u32, u32) {
    let i = edges.iter().rposition(|e| n >= *e).unwrap_or(0);
    (edges[i], edges.get(i + 1).copied().unwrap_or(0))
}

/// The step of a group, and its rank among the others.
fn step_of(input: &Input, graph: &Graph, node: usize, by: Placement, now: i64) -> (u32, Step) {
    let n = &graph.nodes[node];
    let group = &input.groups[n.group as usize];
    let unknown = (u32::MAX, Step::Unknown);
    match by {
        Placement::Shared => unknown,
        Placement::Size => group.member_count.map_or(unknown, |m| {
            let (from, to) = between(&MEMBERS, m);
            (from, Step::Members(from, to))
        }),
        Placement::LastPost => match group.last_post {
            None => unknown,
            Some(0) => (u32::MAX - 1, Step::NeverPosted),
            Some(at) => {
                let days = (now - at).max(0) / 86_400;
                DAYS.iter().find(|d| days < i64::from(**d)).map_or((u32::MAX - 2, Step::PostedWithin(0)), |d| (*d, Step::PostedWithin(*d)))
            }
        },
        Placement::TimeSpent if n.seconds <= 0 => (u32::MAX - 1, Step::NeverThere),
        Placement::TimeSpent => {
            let (from, to) = between(&HOURS, (n.seconds / 3600).min(i64::from(u32::MAX)) as u32);
            // The most time first.
            (1_000 - from, Step::Hours(from, to))
        }
    }
}

/// The groups of `graph` in the steps of `by`, in their order (none for [`Placement::Shared`]).
pub fn clusters(input: &Input, graph: &Graph, by: Placement, now: i64) -> Vec<Cluster> {
    if by == Placement::Shared {
        return Vec::new();
    }
    let mut steps: std::collections::BTreeMap<u32, (Step, Vec<u32>)> = Default::default();
    // (Nodes are sorted by weight.)
    for i in 0..graph.nodes.len() {
        let (rank, step) = step_of(input, graph, i, by, now);
        steps.entry(rank).or_insert_with(|| (step, Vec::new())).1.push(i as u32);
    }
    let max = graph.nodes.iter().map(|n| n.weight).fold(0.0f32, f32::max);
    let mut out: Vec<Cluster> = steps
        .into_values()
        .map(|(step, nodes)| {
            let (mut area, mut volume) = (0.0f32, 0.0f32);
            for i in &nodes {
                let r = radius(graph.nodes[*i as usize].weight, max);
                area += room(r);
                volume += room3(r);
            }
            Cluster { step, nodes, centre: [0.0; 2], radius: area.sqrt().max(24.0), centre3: [0.0; 3], radius3: volume.cbrt().max(24.0) }
        })
        .collect();
    let flat = rows(&out.iter().map(|c| c.radius).collect::<Vec<_>>());
    let deep = rows(&out.iter().map(|c| c.radius3).collect::<Vec<_>>());
    for ((c, at), at3) in out.iter_mut().zip(flat).zip(deep) {
        c.centre = at;
        // (`y` is up in space, down in the plane.)
        c.centre3 = [at3[0], -at3[1], 0.0];
    }
    out
}

/// The room a dot of radius `r` takes in a disc and in a ball: its square and its cube, with air around it.
fn room(r: f32) -> f32 {
    1.45 * (r + 2.5) * (r + 2.5)
}
fn room3(r: f32) -> f32 {
    2.6 * (r + 3.0).powi(3)
}

/// Rows of discs in their order, as wide as a window is to its height, each with room over it for its name.
fn rows(radii: &[f32]) -> Vec<[f32; 2]> {
    const GAP: f32 = 46.0;
    const NAME: f32 = 60.0;
    let place = |per: usize| {
        let mut at = Vec::with_capacity(radii.len());
        let (mut y, mut wide) = (0.0f32, 0.0f32);
        for row in radii.chunks(per) {
            let tall = row.iter().copied().fold(0.0f32, f32::max);
            let width = row.iter().map(|r| 2.0 * r).sum::<f32>() + GAP * (row.len() - 1) as f32;
            let mut x = -0.5 * width;
            for r in row {
                at.push([x + r, y + NAME + tall]);
                x += 2.0 * r + GAP;
            }
            y += NAME + 2.0 * tall;
            wide = wide.max(width);
        }
        at.iter_mut().for_each(|p: &mut [f32; 2]| p[1] -= 0.5 * y);
        (at, (wide / 1.7).max(y))
    };
    (1..=radii.len()).map(place).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(at, _)| at).unwrap_or_default()
}

/// Where each node of `graph` stands in `clusters`: in the plane, and in space.
pub fn places(graph: &Graph, clusters: &[Cluster]) -> (Vec<[f32; 2]>, Vec<P3>) {
    let n = graph.nodes.len();
    let max = graph.nodes.iter().map(|x| x.weight).fold(0.0f32, f32::max);
    let (mut flat, mut deep) = (vec![[0.0f32; 2]; n], vec![[0.0f32; 3]; n]);
    for c in clusters {
        let (mut area, mut volume) = (0.0f32, 0.0f32);
        for (k, i) in c.nodes.iter().enumerate() {
            let r = radius(graph.nodes[*i as usize].weight, max);
            // From the middle out, the golden angle on: each has the room it takes.
            let out = (area + 0.5 * room(r)).sqrt() * if c.nodes.len() == 1 { 0.0 } else { 1.0 };
            let a = k as f32 * 2.399_963;
            flat[*i as usize] = [c.centre[0] + out * a.cos(), c.centre[1] + out * a.sin()];
            let out = (volume + 0.5 * room3(r)).cbrt() * if c.nodes.len() == 1 { 0.0 } else { 1.0 };
            let d = direction((k * 7919) % c.nodes.len(), c.nodes.len());
            deep[*i as usize] = [c.centre3[0] + d[0] * out, c.centre3[1] + d[1] * out, c.centre3[2] + d[2] * out];
            area += room(r);
            volume += room3(r);
        }
    }
    (flat, deep)
}

#[cfg(test)]
mod tests {
    use super::super::{build, crowd, View};
    use super::*;

    /// Every group stands once, at a finite place inside its step's disc and ball; the same groups the same way again; no two discs
    /// in each other; and what nothing is known of is by itself, the last.
    #[test]
    fn every_group_has_one_place_in_its_step_and_the_unknown_their_own() {
        let now = 1_800_000_000;
        let mut input = crowd(120, 1500);
        for (i, g) in input.groups.iter_mut().enumerate() {
            g.member_count = (i % 5 != 0).then_some((i as u32 * 37) % 20_000);
            g.last_post = match i % 4 { 0 => None, 1 => Some(0), _ => Some(now - (i as i64 * 40_000)) };
        }
        let graph = build(&input, View::Friends);
        for by in [Placement::Size, Placement::LastPost, Placement::TimeSpent] {
            let steps = clusters(&input, &graph, by, now);
            let mut all: Vec<u32> = steps.iter().flat_map(|c| c.nodes.clone()).collect();
            all.sort_unstable();
            assert_eq!(all, (0..graph.nodes.len() as u32).collect::<Vec<_>>(), "{by:?}: each once");
            let (flat, deep) = places(&graph, &steps);
            assert_eq!((flat.clone(), deep.clone()), places(&graph, &clusters(&input, &graph, by, now)));
            for (k, c) in steps.iter().enumerate() {
                for i in &c.nodes {
                    let (p, q) = (flat[*i as usize], deep[*i as usize]);
                    assert!((p[0] - c.centre[0]).hypot(p[1] - c.centre[1]) <= c.radius, "{by:?} {:?}", c.step);
                    let d = [q[0] - c.centre3[0], q[1] - c.centre3[1], q[2] - c.centre3[2]];
                    assert!(d.iter().map(|v| v * v).sum::<f32>().sqrt() <= c.radius3, "{by:?} {:?}", c.step);
                }
                for o in &steps[k + 1..] {
                    assert!((o.centre[0] - c.centre[0]).hypot(o.centre[1] - c.centre[1]) > o.radius + c.radius, "{by:?}: {:?} in {:?}", o.step, c.step);
                }
            }
            if by != Placement::TimeSpent {
                let last = steps.last().unwrap();
                assert_eq!(last.step, Step::Unknown);
                let known = |i: &u32| { let g = &input.groups[graph.nodes[*i as usize].group as usize]; if by == Placement::Size { g.member_count.is_some() } else { g.last_post.is_some() } };
                assert!(!last.nodes.iter().any(known) && steps[..steps.len() - 1].iter().flat_map(|c| &c.nodes).all(known), "{by:?}");
            }
        }
    }
}
