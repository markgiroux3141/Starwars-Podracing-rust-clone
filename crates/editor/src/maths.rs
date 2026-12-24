//! Three numbers, and a turn with a place (four rows of three, as the game's nodes have them: a point is a row, on the left).

pub type V3 = [f32; 3];
pub type Pose = [f32; 12];

pub const HERE: Pose = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0];

pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn times(a: V3, k: f32) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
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

/// As long as 1; nothing stays nothing.
pub fn unit(a: V3) -> V3 {
    let l = length(a);
    if l > 0.0 { times(a, 1.0 / l) } else { a }
}

/// The point `p` of something that has this pose.
pub fn placed(m: &Pose, p: V3) -> V3 {
    std::array::from_fn(|k| p[0] * m[k] + p[1] * m[3 + k] + p[2] * m[6 + k] + m[9 + k])
}

/// `inner`, inside something that has the pose `outer`.
pub fn within(outer: &Pose, inner: &Pose) -> Pose {
    let mut out = [0.0; 12];
    for row in 0..4 {
        for k in 0..3 {
            out[3 * row + k] = (0..3).map(|j| inner[3 * row + j] * outer[3 * j + k]).sum::<f32>() + if row == 3 { outer[9 + k] } else { 0.0 };
        }
    }
    out
}

/// The pose that takes back what this one does; None if it makes things flat.
pub fn undone(m: &Pose) -> Option<Pose> {
    let row = |k: usize| [m[3 * k], m[3 * k + 1], m[3 * k + 2]];
    let (a, b, c) = (row(0), row(1), row(2));
    let whole = dot(a, cross(b, c));
    if whole.abs() < 1e-9 || !whole.is_finite() {
        return None;
    }
    let columns = [cross(b, c), cross(c, a), cross(a, b)];
    let mut out = [0.0; 12];
    for k in 0..3 {
        for j in 0..3 {
            out[3 * j + k] = columns[k][j] / whole;
        }
    }
    let back = placed(&out, [-m[9], -m[10], -m[11]]);
    out[9..].copy_from_slice(&back);
    Some(out)
}

/// From a place to the nearest one on a triangle.
pub fn distance(p: V3, [a, b, c]: &[V3; 3]) -> f32 {
    let n = cross(sub(*b, *a), sub(*c, *a));
    let inside = |a: &V3, b: &V3| dot(cross(sub(*b, *a), sub(p, *a)), n) >= 0.0;
    if dot(n, n) > 0.0 && inside(a, b) && inside(b, c) && inside(c, a) {
        return dot(sub(p, *a), unit(n)).abs();
    }
    let side = |a: &V3, b: &V3| {
        let way = sub(*b, *a);
        let long = dot(way, way);
        let t = if long > 0.0 { (dot(sub(p, *a), way) / long).clamp(0.0, 1.0) } else { 0.0 };
        length(sub(p, add(*a, times(way, t))))
    };
    side(a, b).min(side(b, c)).min(side(c, a))
}

/// The least and greatest corner of a box around points.
pub fn bounds(points: impl IntoIterator<Item = V3>) -> Option<(V3, V3)> {
    points.into_iter().fold(None, |b, p| {
        let (low, high) = b.unwrap_or((p, p));
        Some((std::array::from_fn(|k| low[k].min(p[k])), std::array::from_fn(|k| high[k].max(p[k]))))
    })
}
