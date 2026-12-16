//! What a picture covers of an eye, in tangents from the eye: the overlay's camera tracking and the hand player's screen watch
//! read it (`layers`, batch 1214).

/// What a picture covers of the eye: the tangents from the eye at its top left, right and down, and how many it spans.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mirror {
    pub from: [f32; 2],
    pub spans: [f32; 2],
}

/// The tangents of an eye's sides, right and down, from what SteamVR gives. SteamVR's bottom is the tangent of the side *up*, whatever its name: `ComposeProjection` puts it at the top of the
/// picture, and `stereo::eye_camera` reads it so. On the Quest Pro these are up 0.900 and down 1.376. Taking them the other way lays things 0.476 too high, which is how the tiles
/// came to be well above the panel in Enzo's pictures.
pub fn eye_sides(raw: [f32; 4]) -> [f32; 4] {
    let (up, below) = (raw[2].max(raw[3]), raw[2].min(raw[3]));
    [raw[0].min(raw[1]), raw[0].max(raw[1]), -up, -below]
}

impl Mirror {
    /// The whole of an eye, as the compositor has it.
    pub fn whole_eye(raw: [f32; 4]) -> Self {
        let [left, right, top, bottom] = eye_sides(raw);
        Self { from: [left, top], spans: [right - left, bottom - top] }
    }

    /// VRChat's window, `share` of the eye's width, as wide as it is against its height, about the eye's middle moved by `moved` of its width.
    pub fn window(raw: [f32; 4], aspect: f32, share: f32, moved: [f32; 2]) -> Self {
        let [left, right, top, bottom] = eye_sides(raw);
        let wide = (right - left) * share;
        let tall = wide / aspect.max(0.1);
        let middle = [(left + right) / 2.0 + moved[0] * (right - left), (top + bottom) / 2.0 + moved[1] * (right - left)];
        Self { from: [middle[0] - wide / 2.0, middle[1] - tall / 2.0], spans: [wide, tall] }
    }

    /// A place on the picture (0 to 1 each way) as tangents from the eye: right, and down.
    pub fn tangent(&self, u: f32, v: f32) -> [f32; 2] {
        [self.from[0] + u * self.spans[0], self.from[1] + v * self.spans[1]]
    }
}
