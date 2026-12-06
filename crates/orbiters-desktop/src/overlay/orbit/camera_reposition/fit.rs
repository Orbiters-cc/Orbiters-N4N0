use super::*;

pub(super) type View = (Matrix34, Mirror, [f32; 2], [Option<[f32; 2]>; MARKS]);
type Normal = [[f64; 7]; 7];

// Pixel standard deviations, before inflation by the observed residuals. A shift shared by
// every centre in one eye is one observation of disparity, even if all five discs are visible.
// A centre displaced within a 0.30 px disc has marginal sigma = radius/2.
// A common coordinate offset uniform over +/-0.30 px has sigma = radius/sqrt(3).
// These are model floors, not uncertainty inferred from three identical frames.
const CENTRE_PX: f64 = 0.15;
const EYE_BIAS_PX: f64 = 0.17320508075688773;

// Turn 8: triangulating the corner centroids in presses 1-3 gives effective picture
// aspects 1.7930, 1.7933, 1.7923. The projection independently reproduces all saved
// predictions. This is the displayed mark spacing, not the capture texture resolution.
const DISPLAY_ASPECT: f32 = 1.793;
const MAX_ANGLE: f64 = 2.0;
const MAX_POSITION: f64 = 0.006;

pub(super) struct Fit {
    cost: f64,
    layout_variance: [f64; 2],
    frame: Matrix34,
    unit: f32,
    rms: f32,
    normal: Normal,
    n: usize,
    variance: f64,
}

impl Fit {
    // Whitened RMS no more than twice the declared pixel noise.
    pub(super) fn consistent(&self) -> bool {
        self.variance <= 4.0
    }


    fn bounds(&self) -> Result<[f64; 2], &'static str> {
        // Marginalize all fitted parameters, including stereo scale. The trace of each
        // marginal bounds its largest directional variance in any coordinate frame.
        let mut trace = self.layout_variance;
        for i in 0..6 {
            let mut axis = [0.0; 7];
            axis[i] = 1.0;
            let col = eliminate(self.normal, axis, self.n).ok_or("the mark geometry does not constrain the panel pose")?; // i18n: not shown (diagnostics)
            if !col[i].is_finite() || col[i] <= 0.0 {
                return Err("the mark geometry has no finite pose covariance"); // i18n: not shown (diagnostics)
            }
            trace[i / 3] += col[i] * self.variance;
        }
        let [angle, metres] = trace.map(|v| 2.0 * v.sqrt());
        Ok([angle.to_degrees(), metres])
    }

    pub(super) fn qualified(self) -> Result<(Matrix34, f32, f32), &'static str> {
        let [degrees, metres] = self.bounds()?;
        if !(degrees <= MAX_ANGLE && metres <= MAX_POSITION) {
            #[cfg(test)]
            eprintln!("mark fit uncertainty: {:.2} deg, {:.2} mm, pixel RMS {:.3}, panel {:?}, width {:.1} mm", degrees, metres * 1000.0, self.rms, self.frame.m, width_m(self.unit) * 1000.0);
            return Err("pixel uncertainty exceeds 2 degrees or 6 mm: waiting for more spread or another eye"); // i18n: not shown (diagnostics)
        }
        Ok((self.frame, self.unit, self.rms))
    }
}

#[cfg(test)]
pub(super) fn solve_marks(seen: &[View], guess: &Matrix34, unit: f32, free_unit: bool) -> Result<(Matrix34, f32, f32), &'static str> {
    let fit = fit_marks(seen, guess, unit, free_unit)?;
    Ok((fit.frame, fit.unit, fit.rms))
}

struct Observation {
    // Whitened rows [rotation, translation, log scale, residual], at the current pose.
    rows: Vec<[f64; 8]>,
    pixel_squares: f64,
}

impl Observation {
    fn at(seen: &[View], frame: &Matrix34, unit: f32, height_scale: f32) -> Option<Self> {
        let mut rows = Vec::with_capacity(2 * MARKS * seen.len());
        let mut pixel_squares = 0.0;
        for (eye, mirror, size, marks) in seen {
            let panel = then(&undone(eye), frame);
            let start = rows.len();
            for (at, found) in mark_units().into_iter().zip(marks) {
                let Some(found) = found else { continue };
                let (x, y) = (at[0] * unit, -at[1] * unit * height_scale);
                let v = point(&panel, [x, y, 0.0]);
                let q = in_eye(v, mirror, *size)?;
                // Local infinitesimal rotations are axis cross [x,y,0]. Translation
                // is in panel coordinates. d/d(log scale) of a point is its offset.
                let local = [[0.0, 0.0, y], [0.0, 0.0, -x], [-y, x, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [x, y, 0.0]];
                for axis in 0..2 {
                    let focal = size[axis] / mirror.spans[axis] * if axis == 0 { 1.0 } else { -1.0 };
                    let r = rot(&panel);
                    let mut row = [0.0; 8];
                    for (k, d) in local.iter().enumerate() {
                        row[k] = (focal / -v[2] * (dot(r[axis], *d) - v[axis] / v[2] * dot(r[2], *d))) as f64;
                    }
                    row[7] = f64::from(q[axis] - found[axis]);
                    pixel_squares += row[7].powi(2);
                    rows.push(row);
                }
            }
            // In each axis whiten the mean mode by sqrt(sigma^2 + count*tau^2)
            // and the independent contrasts by sigma. Apply the same transform to J and r.
            let count = (rows.len() - start) / 2;
            if count == 0 { continue; }
            let common = (1.0 - CENTRE_PX / (CENTRE_PX.powi(2) + count as f64 * EYE_BIAS_PX.powi(2)).sqrt()) / count as f64;
            for axis in 0..2 {
                let mut sum = [0.0; 8];
                for row in rows[start + axis..].iter().step_by(2) {
                    for k in 0..8 { sum[k] += row[k]; }
                }
                for row in rows[start + axis..].iter_mut().step_by(2) {
                    for k in 0..8 { row[k] = (row[k] - common * sum[k]) / CENTRE_PX; }
                }
            }
        }
        Some(Self { rows, pixel_squares })
    }

    fn equations(&self, n: usize) -> (Normal, [f64; 7]) {
        let mut normal = [[0.0; 7]; 7];
        let mut rhs = [0.0; 7];
        for row in &self.rows {
            for i in 0..n {
                rhs[i] -= row[i] * row[7];
                for j in 0..n { normal[i][j] += row[i] * row[j]; }
            }
        }
        (normal, rhs)
    }

    fn cost(&self) -> f64 {
        self.rows.iter().map(|r| r[7].powi(2)).sum()
    }
}

pub(super) fn fit_marks(seen: &[View], guess: &Matrix34, unit: f32, free_unit: bool) -> Result<Fit, &'static str> {
    let nominal = fit_layout(seen, guess, unit, free_unit, 1.0);
    let display_height = (16.0 / 9.0) / DISPLAY_ASPECT;
    let display = fit_layout(seen, guess, unit, free_unit, display_height);
    let (mut best, mut alternate, other_height) = match (nominal, display) {
        (Ok(a), Ok(b)) if a.cost < b.cost => (a, Some(b), display_height),
        (Ok(a), Ok(b)) => (b, Some(a), 1.0),
        (Ok(a), Err(_)) => (a, None, display_height),
        (Err(_), Ok(b)) => (b, None, 1.0),
        (Err(reason), Err(_)) => return Err(reason),
    };
    // Both layouts describe the same plane. From a poor starting angle one fit can
    // converge to a local minimum while the other recovers the plane. Compare their
    // likelihoods on that plane as well, including on partial stereo observations.
    if let Ok(refined) = fit_layout(seen, &best.frame, best.unit, free_unit, other_height) {
        if alternate.as_ref().is_none_or(|f| refined.cost < f.cost) {
            alternate = Some(refined);
        }
    }
    let Some(mut other) = alternate else { return Ok(best) };
    if other.cost < best.cost {
        std::mem::swap(&mut best, &mut other);
    }
    // Same parameters and prior weight for both layouts. When they explain the pixels
    // equally well, their difference is a source of uncertainty in the reported pose.
    let likelihood = (-0.5 * (other.cost - best.cost) / best.variance).exp();
    let probability = likelihood / (1.0 + likelihood);
    let angle = f64::from(turned_deg(&best.frame, &other.frame)).to_radians();
    let distance = f64::from(apart_m(&best.frame, &other.frame));
    best.layout_variance = [probability * angle * angle, probability * distance * distance];
    Ok(best)
}

// A slight disagreement in the eyes can be disastrous for free stereo scale. At an
// independently measured width each eye can give a complete metric pose of its own.
// Both fits must explain their pixels. Use the left exposure for dating. Its error budget must cover the other eye,
// including its local uncertainty, inside the ordinary position and rotation bounds.
pub(super) fn corroborated_eyes(seen: &[View], guess: &Matrix34, unit: f32) -> Result<(Matrix34, f32, f32), &'static str> {
    let mismatch = "the marks disagree with the measured width: waiting for better stereo"; // i18n: not shown (diagnostics)
    let [left, right] = seen else { return Err(mismatch) };
    let one = |view: &View| {
        if view.3.iter().flatten().count() < 4 { return Err(mismatch); }
        let fit = fit_marks(std::slice::from_ref(view), guess, unit, false)?;
        if !fit.consistent() { return Err(mismatch); }
        let bound = fit.bounds()?;
        Ok((fit, bound))
    };
    let (a, ea) = one(left)?;
    let (b, eb) = one(right)?;
    let angle = f64::from(turned_deg(&a.frame, &b.frame));
    let distance = f64::from(apart_m(&a.frame, &b.frame));
    if angle + ea[0].max(eb[0]) > MAX_ANGLE || distance + ea[1].max(eb[1]) > MAX_POSITION { return Err(mismatch); }
    Ok((a.frame, unit, a.rms.max(b.rms)))
}

fn fit_layout(seen: &[View], guess: &Matrix34, unit: f32, free_unit: bool, height_scale: f32) -> Result<Fit, &'static str> {
    let n = if free_unit { 7 } else { 6 };
    let (mut frame, mut unit) = (*guess, unit);
    let mut obs = Observation::at(seen, &frame, unit, height_scale).ok_or("a mark falls behind the eye")?; // i18n: not shown (diagnostics)
    if obs.rows.len() < n || (0..MARKS).filter(|&i| seen.iter().any(|v| v.3[i].is_some())).count() < 3 {
        return Err("too few of N4N0's marks"); // i18n: not shown (diagnostics)
    }
    for _ in 0..24 {
        let (normal, rhs) = obs.equations(n);
        let step = eliminate(normal, rhs, n).ok_or("the marks do not fix the panel")?; // i18n: not shown (diagnostics)
        let mut accepted = false;
        for backtrack in 0..6 {
            let d = step.map(|s| (s * 0.5f64.powi(backtrack)) as f32);
            let next = then(&frame, &with_rot(exp([d[0], d[1], d[2]]), [d[3], d[4], d[5]]));
            let u = unit * d[6].exp();
            if let Some(trial) = Observation::at(seen, &next, u, height_scale).filter(|o| o.cost() < obs.cost()) {
                (frame, unit, obs) = (next, u, trial);
                accepted = true;
                break;
            }
        }
        if !accepted || step.iter().all(|v| v.abs() < 1e-7) { break; }
    }
    let dof = obs.rows.len().saturating_sub(n).max(1);
    Ok(Fit {
        frame, unit, n, cost: obs.cost(), layout_variance: [0.0; 2],
        rms: (2.0 * obs.pixel_squares / obs.rows.len() as f64).sqrt() as f32,
        normal: obs.equations(n).0,
        variance: (obs.cost() / dof as f64).max(1.0),
    })
}

/// Partial pivoting on the occupied upper-left n by n block.
fn eliminate(mut a: Normal, mut b: [f64; 7], n: usize) -> Option<[f64; 7]> {
    for k in 0..n {
        let p = (k..n).max_by(|&i, &j| a[i][k].abs().total_cmp(&a[j][k].abs()))?;
        if !a[p][k].is_finite() || a[p][k].abs() < 1e-10 { return None; }
        a.swap(k, p);
        b.swap(k, p);
        let pivot = a[k];
        for i in k + 1..n {
            let factor = a[i][k] / pivot[k];
            for (value, coefficient) in a[i][k + 1..n].iter_mut().zip(&pivot[k + 1..n]) {
                *value -= factor * coefficient;
            }
            b[i] -= factor * b[k];
        }
    }
    for i in (0..n).rev() {
        let rest: f64 = (i + 1..n).map(|k| a[i][k] * b[k]).sum();
        b[i] = (b[i] - rest) / a[i][i];
    }
    Some(b)
}
