use orbiters_openvr::Matrix34;

pub type V3 = [f32; 3];

pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn scale(a: V3, s: f32) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

pub fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

pub fn length(a: V3) -> f32 {
    dot(a, a).sqrt()
}

/// `a` made one long, `None` when it has no direction.
pub fn unit(a: V3) -> Option<V3> {
    let l = length(a);
    (l > 1e-6 && l.is_finite()).then(|| scale(a, 1.0 / l))
}

/// A pose's position.
pub fn position(m: &Matrix34) -> V3 {
    [m.m[0][3], m.m[1][3], m.m[2][3]]
}

/// A pose's axis `i` (0: right, 1: up, 2: back, towards whoever an overlay faces).
pub fn axis(m: &Matrix34, i: usize) -> V3 {
    [m.m[0][i], m.m[1][i], m.m[2][i]]
}

/// The pose with axes `x`, `y`, `z` (columns) at `p`.
pub fn from_axes(x: V3, y: V3, z: V3, p: V3) -> Matrix34 {
    Matrix34 { m: [[x[0], y[0], z[0], p[0]], [x[1], y[1], z[1], p[1]], [x[2], y[2], z[2], p[2]]] }
}

/// `a` then `b` (`a · b`: `b` expressed in `a`'s space).
pub fn compose(a: &Matrix34, b: &Matrix34) -> Matrix34 {
    let mut out = Matrix34::IDENTITY;
    for i in 0..3 {
        for j in 0..4 {
            let mut v: f32 = (0..3).map(|k| a.m[i][k] * b.m[k][j]).sum();
            if j == 3 {
                v += a.m[i][3];
            }
            out.m[i][j] = v;
        }
    }
    out
}

/// The inverse of a pose (a rotation and a position).
pub fn inverse(m: &Matrix34) -> Matrix34 {
    let r = |i: usize, j: usize| m.m[j][i];
    let p = position(m);
    let mut out = Matrix34::IDENTITY;
    for i in 0..3 {
        for j in 0..3 {
            out.m[i][j] = r(i, j);
        }
        out.m[i][3] = -(r(i, 0) * p[0] + r(i, 1) * p[1] + r(i, 2) * p[2]);
    }
    out
}

/// A point in `m`'s space, in the space `m` is in.
pub fn apply(m: &Matrix34, p: V3) -> V3 {
    add(rotate(m, p), position(m))
}

/// A direction in `m`'s space, in the space `m` is in.
pub fn rotate(m: &Matrix34, v: V3) -> V3 {
    [dot([m.m[0][0], m.m[0][1], m.m[0][2]], v), dot([m.m[1][0], m.m[1][1], m.m[1][2]], v), dot([m.m[2][0], m.m[2][1], m.m[2][2]], v)]
}

/// `m` moved by `offset` along its own axes.
pub fn offset(m: &Matrix34, offset: V3) -> Matrix34 {
    let mut out = *m;
    let p = apply(m, offset);
    (0..3).for_each(|i| out.m[i][3] = p[i]);
    out
}

/// Whether two poses are within `metres` of each other and turned alike, each axis within `turn` (1 − its cosine).
pub fn near(a: &Matrix34, b: &Matrix34, metres: f32, turn: f32) -> bool {
    length(sub(position(a), position(b))) <= metres && (0..3).all(|i| 1.0 - dot(axis(a, i), axis(b, i)) <= turn)
}

/// A pose read back (from the settings): finite, its rotation made a rotation again (a matrix many compositions or a
/// hand edit left a little off). `None` when it is not one.
pub fn orthonormal(m: &Matrix34) -> Option<Matrix34> {
    if m.m.iter().flatten().any(|v| !v.is_finite()) {
        return None;
    }
    let z = unit(axis(m, 2))?;
    let x = unit(sub(axis(m, 0), scale(z, dot(axis(m, 0), z))))?;
    Some(from_axes(x, cross(z, x), z, position(m)))
}
