//! Explore groups in 3D (batch 1233, row 26): the same graph laid out in space, from what the groups share and not from the
//! 2D picture.
//!
//! - **A community is a ball**, as large as its number of groups; two balls stand as close as the friends their groups share
//!   say, with room between them. In the plane a community has two neighbours at most without crossing another; in space it has as many as it needs.
//! - **A group in its ball**: the ones with the most links near the middle, and one that shares friends with another
//!   community on that side of the ball, so what lies between two balls is what joins them.
//! - **A wide ring of dust, far out**, holds the groups that share no friend with the rest: out of the way of what is related,
//!   and flat, so that it says where "level" is while the picture turns.
//!
//! The same groups always give the same places ([`layout`] is deterministic, and places given back to it are kept), so a
//! person finds a group where it was the last time.
use super::{radius, Graph};
use std::collections::HashMap;

/// A place in space (graph units; `y` is up).
pub type P3 = [f32; 3];

/// A community smaller than this has no ball of its own: its groups stand beside what they are linked to.
const BALL_MIN: usize = 3;
const BALLS_MAX: usize = 160;
/// Groups nearer than this push each other away; also the grid's cell.
const REACH: f32 = 46.0;

fn add(a: P3, b: P3) -> P3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn mul(a: P3, k: f32) -> P3 {
    [a[0] * k, a[1] * k, a[2] * k]
}
fn len(a: P3) -> f32 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

/// The `i`th of `n` directions spread evenly over a sphere.
fn direction(i: usize, n: usize) -> P3 {
    let y = 1.0 - 2.0 * (i as f32 + 0.5) / n.max(1) as f32;
    let (r, a) = ((1.0 - y * y).max(0.0).sqrt(), i as f32 * 2.399_963);
    [r * a.cos(), y, r * a.sin()]
}

/// A ball's radius for `size` groups: airy, so that its links show between them.
fn ball(size: usize) -> f32 {
    12.0 + 15.0 * (size as f32).cbrt()
}

/// The groups no chain of shared friends joins to the rest: each island of them (by its lowest group), and `None` for those
/// of the picture itself, its largest island and any other of a twentieth of the groups or more.
pub fn apart(graph: &Graph) -> Vec<Option<u32>> {
    let n = graph.nodes.len();
    let mut root: Vec<u32> = (0..n as u32).collect();
    fn top(root: &mut [u32], mut i: u32) -> u32 {
        while root[i as usize] != i {
            root[i as usize] = root[root[i as usize] as usize];
            i = root[i as usize];
        }
        i
    }
    for l in &graph.links {
        let (a, b) = (top(&mut root, l.a), top(&mut root, l.b));
        root[a.max(b) as usize] = a.min(b);
    }
    let island: Vec<u32> = (0..n as u32).map(|i| top(&mut root, i)).collect();
    let mut size = vec![0usize; n];
    island.iter().for_each(|i| size[*i as usize] += 1);
    let largest = (0..n).max_by_key(|i| (size[*i], std::cmp::Reverse(*i))).unwrap_or(0);
    island.into_iter().map(|i| (i as usize != largest && size[i as usize] * 20 < n).then_some(i)).collect()
}

/// Places for `graph` in space. `start`: earlier places by group index. When they are most of the graph they are kept (all of
/// them: nothing moves at all) and what is new finds room among them; otherwise the whole is laid out anew.
pub fn layout(graph: &Graph, start: &HashMap<u32, P3>) -> Vec<P3> {
    let n = graph.nodes.len();
    let known: Vec<Option<P3>> = graph.nodes.iter().map(|x| start.get(&x.group).copied().filter(|p| p.iter().all(|v| v.is_finite()))).collect();
    let kept = known.iter().flatten().count();
    if kept == n {
        return known.into_iter().flatten().collect();
    }
    let warm = kept * 10 >= n * 6;
    let known = if warm { known } else { vec![None; n] };
    let max = graph.nodes.iter().map(|x| x.weight).fold(0.0f32, f32::max);
    let r: Vec<f32> = graph.nodes.iter().map(|x| radius(x.weight, max)).collect();
    let balls = graph.communities.iter().take(BALLS_MAX).take_while(|c| c.size >= BALL_MIN).count();
    let size: Vec<usize> = graph.communities[..balls].iter().map(|c| c.size).collect();
    let big: Vec<f32> = size.iter().map(|s| ball(*s)).collect();
    let community = |i: usize| graph.nodes[i].community as usize;

    // What each pair of balls shares, over the smaller one's outward links.
    let mut shared: HashMap<(usize, usize), f32> = HashMap::new();
    let mut outward = vec![0.0f32; balls];
    let mut near: Vec<Vec<(usize, f32)>> = vec![Vec::new(); n];
    for l in &graph.links {
        let (a, b, w) = (l.a as usize, l.b as usize, l.shared as f32);
        near[a].push((b, w));
        near[b].push((a, w));
        let (x, y) = (community(a).min(community(b)), community(a).max(community(b)));
        if x != y && y < balls {
            *shared.entry((x, y)).or_default() += w;
            outward[x] += w;
            outward[y] += w;
        }
    }
    // From 0 (nothing in common) to 1 (the most any two share here).
    let part = |x: usize, y: usize, w: f32| w / outward[x].min(outward[y]).max(1e-3);
    let most = shared.iter().map(|((x, y), w)| part(*x, *y, *w)).fold(1e-6f32, f32::max);
    let mut related = vec![vec![0.0f32; balls]; balls];
    for ((x, y), w) in &shared {
        let k = (part(*x, *y, *w) / most).sqrt();
        related[*x][*y] = k;
        related[*y][*x] = k;
    }
    // What nothing joins to the rest goes to the belt, whole communities with it.
    let apart = apart(graph);
    let belted: Vec<bool> = graph.communities[..balls].iter().map(|c| apart[c.top as usize].is_some()).collect();

    // The balls. Those most of whose groups have a place stay where they are.
    let mut centre: Vec<P3> = vec![[0.0; 3]; balls];
    let mut held = vec![false; balls];
    if warm {
        let mut sum = vec![([0.0f32; 3], 0usize); balls];
        for (i, p) in known.iter().enumerate() {
            if let (Some(p), true) = (p, community(i) < balls) {
                sum[community(i)].0 = add(sum[community(i)].0, *p);
                sum[community(i)].1 += 1;
            }
        }
        for c in 0..balls {
            if sum[c].1 * 2 >= size[c] {
                centre[c] = mul(sum[c].0, 1.0 / sum[c].1 as f32);
                held[c] = true;
            }
        }
    }
    let spread = 1.7 * big.iter().zip(&belted).filter(|(_, b)| !**b).map(|(r, _)| r.powi(3)).sum::<f32>().cbrt();
    for c in 0..balls {
        if !held[c] {
            centre[c] = mul(direction(c, balls), spread);
        }
    }
    let free: Vec<usize> = (0..balls).filter(|c| !belted[*c]).collect();
    const TURNS: usize = 300;
    for turn in 0..TURNS {
        let heat = 1.0 - turn as f32 / TURNS as f32;
        let mut f = vec![[0.0f32; 3]; balls];
        for (k, &a) in free.iter().enumerate() {
            for &b in &free[k + 1..] {
                let d3 = sub(centre[b], centre[a]);
                // (Depth counts for less: two that stand one behind the other hide each other to who opens it.)
                let d = len([d3[0], d3[1], 0.6 * d3[2]]).max(0.01);
                let touch = big[a] + big[b] + 50.0;
                let want = touch + 200.0 * (1.0 - related[a][b]);
                let pull = if d < touch { (d - touch) * 0.5 } else if d < want { (d - want) * 0.06 } else { (d - want) * 0.05 * related[a][b] };
                let (ma, mb) = (big[a].powi(3), big[b].powi(3));
                let step = mul(d3, pull / d);
                f[a] = add(f[a], mul(step, mb / (ma + mb)));
                f[b] = sub(f[b], mul(step, ma / (ma + mb)));
            }
        }
        for &c in free.iter().filter(|c| !held[**c]) {
            // (Wider than high, as what it is shown in; less deep than either.)
            let at = centre[c];
            let step = add(f[c], [at[0] * -0.004, at[1] * -0.016, at[2] * -0.045]);
            let long = len(step);
            let most = 4.0 + 40.0 * heat;
            centre[c] = add(centre[c], if long > most { mul(step, most / long) } else { step });
        }
    }
    if !warm {
        level(&mut centre, &big, &free);
    }

    // The groups: in their ball, the most linked first (nearest its middle); a small community's beside what it is linked to.
    let mut p: Vec<P3> = vec![[0.0; 3]; n];
    let mut placed = vec![false; n];
    let mut members: Vec<Vec<usize>> = vec![Vec::new(); balls];
    let mut single = Vec::new();
    for i in 0..n {
        if community(i) < balls { members[community(i)].push(i) } else { single.push(i) }
    }
    let mut moves = vec![1.0f32; n];
    let stay = |i: usize, p: &mut Vec<P3>, moves: &mut Vec<f32>| {
        let Some(at) = known[i] else { return false };
        // (One that changed community since is placed again.)
        if community(i) < balls && !belted[community(i)] && len(sub(at, centre[community(i)])) > 2.5 * big[community(i)] {
            return false;
        }
        p[i] = at;
        moves[i] = 0.0;
        true
    };
    for (c, list) in members.iter_mut().enumerate() {
        list.sort_by_key(|i| (std::cmp::Reverse(near[*i].len()), *i));
        for (k, &i) in list.iter().enumerate() {
            if belted[c] {
                continue;
            }
            if !stay(i, &mut p, &mut moves) {
                let out = ((k as f32 + 0.5) / size[c] as f32).cbrt() * big[c] * 0.92;
                p[i] = add(centre[c], mul(direction((k * 7919) % size[c], size[c]), out));
            }
            placed[i] = true;
        }
    }
    // A group of a small community, beside what it is linked to.
    let beside = |i: usize, p: &mut Vec<P3>, placed: &mut Vec<bool>, moves: &mut Vec<f32>| {
        if !stay(i, p, moves) {
            let (mut at, mut w) = ([0.0f32; 3], 0.0f32);
            for (j, s) in near[i].iter().filter(|(j, _)| placed[*j]) {
                at = add(at, mul(p[*j], *s));
                w += s;
            }
            p[i] = add(mul(at, 1.0 / w.max(1.0)), mul(direction(i, n), 34.0));
        }
        placed[i] = true;
    };
    let mut islands: std::collections::BTreeMap<u32, Vec<usize>> = Default::default();
    for i in 0..n {
        if let Some(island) = apart[i] {
            islands.entry(island).or_default().push(i);
        }
    }
    let mut belt: Vec<Vec<usize>> = islands.into_values().collect();
    belt.sort_by_key(|list| std::cmp::Reverse(list.len()));
    single.retain(|i| apart[*i].is_none());
    // Those linked to what has a place first, then those linked to these (each round places some, or the rest is placed by
    // the middle).
    let mut waiting = single;
    while !waiting.is_empty() {
        let before = waiting.len();
        waiting.retain(|i| {
            let ready = near[*i].iter().any(|(j, _)| placed[*j]);
            if ready {
                beside(*i, &mut p, &mut placed, &mut moves);
            }
            !ready
        });
        if waiting.len() == before {
            waiting.drain(..).for_each(|i| beside(i, &mut p, &mut placed, &mut moves));
        }
    }

    settle(graph, &r, &mut p, &placed, &moves, |i| (community(i) < balls).then(|| (centre[community(i)], big[community(i)])), if warm { 80 } else { 170 });

    // The belt: so far out that its near side is beside or behind the eye that looks at the rest, one row after another.
    let mut inner = p.iter().zip(&placed).filter(|(_, x)| **x).map(|(q, _)| (q[0] * q[0] + q[2] * q[2]).sqrt()).fold(0.0f32, f32::max) * 2.2 + 120.0;
    let mut rest = Vec::new();
    for group in belt {
        if group.iter().all(|i| known[*i].is_some()) {
            for i in group {
                p[i] = known[i].unwrap();
                inner = inner.max((p[i][0] * p[i][0] + p[i][2] * p[i][2]).sqrt() + 40.0);
            }
        } else {
            rest.push(group);
        }
    }
    let (mut turn, mut row, mut wide) = (0.0f32, inner, 0.0f32);
    for (k, group) in rest.iter().enumerate() {
        let half = if group.len() == 1 { 14.0 } else { ball(group.len()) * 0.6 };
        if turn > 0.0 && turn + 2.0 * half / row > std::f32::consts::TAU {
            (turn, row, wide) = (0.0, row + wide + 3.0, 0.0);
        }
        let at = row + half;
        let a = turn + half / at;
        // (Loose, as dust: no rows.)
        let loose = |by: f32| (k as f32 * by).fract();
        let out = at * (1.0 + 0.3 * loose(0.618_034));
        let middle = [out * a.cos(), (loose(0.754_878) - 0.5) * 0.22 * at, out * a.sin()];
        for (j, &i) in group.iter().enumerate() {
            p[i] = if group.len() == 1 { middle } else { add(middle, mul(direction(j, group.len()), half * 0.8)) };
        }
        turn += 2.0 * half / at;
        wide = wide.max(2.0 * half);
    }
    p
}

/// Relaxes the groups that are `placed` among each other: links pull, near ones push, their ball holds them.
fn settle(graph: &Graph, r: &[f32], p: &mut [P3], placed: &[bool], moves: &[f32], home: impl Fn(usize) -> Option<(P3, f32)>, turns: usize) {
    let n = p.len();
    let mut degree = vec![0.0f32; n];
    for l in &graph.links {
        degree[l.a as usize] += 1.0;
        degree[l.b as usize] += 1.0;
    }
    let most = graph.links.iter().map(|l| l.shared).max().unwrap_or(1).max(1) as f32;
    let live: Vec<usize> = (0..n).filter(|i| placed[*i]).collect();
    let cell = |q: &P3| [(q[0] / REACH).floor() as i32, (q[1] / REACH).floor() as i32, (q[2] / REACH).floor() as i32];
    // Half of the 27 cells around one: each pair of cells is met once.
    let half: Vec<[i32; 3]> = (0..27).map(|k| [k / 9 - 1, k / 3 % 3 - 1, k % 3 - 1]).skip(14).collect();
    let mut v = vec![[0.0f32; 3]; n];
    for turn in 0..turns {
        let heat = 1.0 - turn as f32 / turns as f32;
        let mut f = vec![[0.0f32; 3]; n];
        let mut grid: HashMap<[i32; 3], Vec<usize>> = HashMap::new();
        for &i in &live {
            grid.entry(cell(&p[i])).or_default().push(i);
        }
        let push = |i: usize, j: usize, f: &mut Vec<P3>| {
            if moves[i] + moves[j] == 0.0 {
                return;
            }
            let mut d3 = sub(p[i], p[j]);
            let mut d = len(d3);
            if d >= REACH {
                return;
            }
            if d < 0.01 {
                d3 = direction((i * 31 + j) % 97, 97);
                d = 1.0;
            }
            let close = 1.0 - d / REACH;
            let mut k = 9.0 * close * close;
            let touch = r[i] + r[j] + 5.0;
            if d < touch {
                k += (touch - d) * 0.5;
            }
            let step = mul(d3, k / d);
            f[i] = add(f[i], step);
            f[j] = sub(f[j], step);
        };
        // In the groups' own order, never the map's: the sums come out the same each time.
        let mut done: std::collections::HashSet<[i32; 3]> = Default::default();
        for &i in &live {
            let c = cell(&p[i]);
            if !done.insert(c) {
                continue;
            }
            let own = &grid[&c];
            for (k, &a) in own.iter().enumerate() {
                for &b in &own[k + 1..] {
                    push(a, b, &mut f);
                }
            }
            for h in &half {
                if let Some(other) = grid.get(&[c[0] + h[0], c[1] + h[1], c[2] + h[2]]) {
                    for &a in own {
                        for &b in other {
                            push(a, b, &mut f);
                        }
                    }
                }
            }
        }
        for l in &graph.links {
            let (a, b) = (l.a as usize, l.b as usize);
            if !placed[a] || !placed[b] {
                continue;
            }
            let w = l.shared as f32 / most;
            let want = 22.0 + 26.0 * (1.0 - w) + r[a] + r[b];
            let d3 = sub(p[b], p[a]);
            let d = len(d3).max(0.01);
            // A group with many links is not torn between them.
            // One to another community only leans its groups that way: the room between the two stays.
            let across = if graph.nodes[a].community == graph.nodes[b].community || home(a).is_none() || home(b).is_none() { 1.0 } else { 0.06 };
            let k = (0.5 + 0.8 * w) / degree[a].min(degree[b]).max(1.0).sqrt() * 0.22 * across;
            let step = mul(d3, k * (d - want) / d);
            f[a] = add(f[a], step);
            f[b] = sub(f[b], step);
        }
        for &i in &live {
            if let Some((c, wide)) = home(i) {
                let d3 = sub(c, p[i]);
                let d = len(d3).max(0.01);
                f[i] = add(f[i], mul(d3, (0.012 * d + 0.35 * (d - wide).max(0.0)) / d));
            }
            v[i] = mul(add(v[i], mul(f[i], heat)), 0.55);
            let fast = len(v[i]);
            if fast > 14.0 {
                v[i] = mul(v[i], 14.0 / fast);
            }
        }
        for &i in &live {
            p[i] = add(p[i], mul(v[i], moves[i]));
        }
    }
}

/// Turns the balls about their middle so that the picture is widest across, then in height, and least deep: what one sees
/// first hides the least.
fn level(centre: &mut [P3], big: &[f32], free: &[usize]) {
    let mass: f32 = free.iter().map(|c| big[*c].powi(3)).sum();
    if free.len() < 2 || mass <= 0.0 {
        if let Some(&c) = free.first() {
            centre[c] = [0.0; 3];
        }
        return;
    }
    let mut mean = [0.0f32; 3];
    for &c in free {
        mean = add(mean, mul(centre[c], big[c].powi(3) / mass));
    }
    let mut m = [[0.0f32; 3]; 3];
    for &c in free {
        centre[c] = sub(centre[c], mean);
        for (i, row) in m.iter_mut().enumerate() {
            for (j, x) in row.iter_mut().enumerate() {
                *x += centre[c][i] * centre[c][j] * big[c].powi(3) / mass;
            }
        }
    }
    // Its axes, by Jacobi's turns.
    let mut axes = [[1.0f32, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for _ in 0..12 {
        for (i, j) in [(0usize, 1usize), (0, 2), (1, 2)] {
            if m[i][j].abs() < 1e-6 {
                continue;
            }
            let a = 0.5 * (2.0 * m[i][j]).atan2(m[i][i] - m[j][j]);
            let (s, c) = a.sin_cos();
            for k in 0..3 {
                let (x, y) = (m[k][i], m[k][j]);
                (m[k][i], m[k][j]) = (c * x + s * y, c * y - s * x);
            }
            for k in 0..3 {
                let (x, y) = (m[i][k], m[j][k]);
                (m[i][k], m[j][k]) = (c * x + s * y, c * y - s * x);
            }
            let (x, y) = (axes[i], axes[j]);
            axes[i] = add(mul(x, c), mul(y, s));
            axes[j] = sub(mul(y, c), mul(x, s));
        }
    }
    let mut order = [0usize, 1, 2];
    order.sort_by(|a, b| m[*b][*b].total_cmp(&m[*a][*a]).then(a.cmp(b)));
    let (x, y) = (axes[order[0]], axes[order[1]]);
    let z = [x[1] * y[2] - x[2] * y[1], x[2] * y[0] - x[0] * y[2], x[0] * y[1] - x[1] * y[0]];
    let dot = |a: P3, b: P3| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    for &c in free {
        centre[c] = [dot(centre[c], x), dot(centre[c], y), dot(centre[c], z)];
    }
}

#[cfg(test)]
mod tests {
    use super::super::{build, crowd, View};
    use super::*;

    fn places(g: &Graph, p: &[P3]) -> HashMap<u32, P3> {
        g.nodes.iter().zip(p).map(|(n, q)| (n.group, *q)).collect()
    }

    /// Batch 1233, row 26: the same groups stand in the same places at every opening, and what is new moves none of them.
    #[test]
    fn the_same_groups_stand_where_they_stood() {
        let input = crowd(120, 1500);
        let g = build(&input, View::Friends);
        let p = layout(&g, &HashMap::new());
        assert_eq!(p.len(), g.nodes.len());
        assert!(p.iter().flatten().all(|v| v.is_finite()));
        assert_eq!(layout(&g, &HashMap::new()), p, "laid out anew: the same places");
        assert_eq!(layout(&g, &places(&g, &p)), p, "places kept: nothing moves");
        // A few more friends read: the groups there before stay, all but those whose community changed.
        let mut more = input.clone();
        let extra = crowd(126, 1500);
        more.friends = extra.friends;
        let g2 = build(&more, View::Friends);
        let was = places(&g, &p);
        let now = layout(&g2, &was);
        let (mut same, mut all) = (0, 0);
        for (node, q) in g2.nodes.iter().zip(&now) {
            if let Some(w) = was.get(&node.group) {
                all += 1;
                same += usize::from(len(sub(*w, *q)) < 1.0);
            }
        }
        assert!(same * 10 >= all * 8, "{same} of {all} stayed");
    }

    /// It is a picture in space: as deep as it is wide within reason, communities apart from each other, the ones that share
    /// friends nearer than the ones that share none, and no two groups on one spot.
    #[test]
    fn communities_are_balls_as_near_as_what_they_share() {
        let g = build(&crowd(223, 5000), View::Friends);
        let t = std::time::Instant::now();
        let p = layout(&g, &HashMap::new());
        println!("{} groups, {} links, {} communities, {:?}", g.nodes.len(), g.links.len(), g.communities.len(), t.elapsed()); // i18n: not shown (a test's output)
        let big = g.communities.iter().take_while(|c| c.size >= 60).count();
        assert!(big >= 4, "{big}");
        let of = |c: usize| g.nodes.iter().zip(&p).filter(move |(n, _)| n.community as usize == c).map(|(_, q)| *q);
        let middle = |c: usize| mul(of(c).fold([0.0; 3], add), 1.0 / g.communities[c].size as f32);
        for a in 0..big {
            let mean = of(a).map(|q| len(sub(q, middle(a)))).sum::<f32>() / g.communities[a].size as f32;
            for b in a + 1..big {
                let other = of(b).map(|q| len(sub(q, middle(b)))).sum::<f32>() / g.communities[b].size as f32;
                assert!(len(sub(middle(a), middle(b))) > (mean + other) * 1.2, "{a} and {b} lie in each other");
            }
        }
        let spread = |k: usize| {
            let v: Vec<f32> = (0..big).map(|c| middle(c)[k]).collect();
            v.iter().copied().fold(f32::MIN, f32::max) - v.iter().copied().fold(f32::MAX, f32::min)
        };
        assert!(spread(2) > 0.25 * spread(0), "flat: {} deep, {} wide", spread(2), spread(0));
        let mut close = 0;
        for i in 0..p.len() {
            close += (0..i).filter(|j| len(sub(p[i], p[*j])) < 6.0).count();
        }
        assert!(close < p.len() / 50, "{close} pairs on one spot");
    }

    #[test]
    fn nothing_and_one_group_have_a_place() {
        assert!(layout(&Graph::default(), &HashMap::new()).is_empty());
        let mut input = crowd(1, 100);
        input.friends[0].1.truncate(1);
        let g = build(&input, View::Friends);
        assert_eq!(g.nodes.len(), 1);
        assert!(layout(&g, &HashMap::new())[0].iter().all(|v| v.is_finite()));
    }
}
