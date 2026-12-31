//! The avatar as the person who wears it in SteamVR sees it: from each of their eyes, without its head, and whole in a mirror. One
//! solved pose ([`Worn::pose`]) makes every picture ([`Worn::draw`]), each only as large as what the body takes of it ([`Worn::seen`]).
//!
//! It lies over whatever is in the headset and stands on no page: no ground, no effects, no glow, and nothing of the page's light. It is
//! drawn straight into the picture's own colours, so that nothing is left to do once the body is there.
use super::*;
use crate::rig::Shaped;
use crate::wear::{Point, Pose, Taken};

/// What a picture is: light times how much is covered, in the screen's values.
pub const WORN: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
/// Nearest at 1, endlessly far at 0: as fine at arm's length as at the feet.
const AWAY: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Nearer than this to an eye nothing is drawn, metres.
const NEAR: f32 = 0.02;
/// Most pictures of one pose: two eyes, and two eyes in the mirror.
pub const LOOKS: usize = 4;
/// Most rows of a picture drawn at once. A larger one is drawn part by part in the same sheet, which has four samples a pixel and their depth
/// (36 bytes): an eye's whole, both eyes' at once, took a quarter of a gigabyte.
const ROWS: u32 = 704;

/// Where a picture is seen from, and what of it.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    from: Vec3,
    /// The room to the eye, +Z ahead; in a mirror the room behind the glass.
    view: Mat4,
    near: f32,
    mirrored: bool,
    /// The head is there.
    pub head: bool,
    /// How far it reaches to the left, right, down and up of straight ahead: tangents, the right and up counted up.
    pub sides: [f32; 4],
    /// Nothing is seen beyond these: a mirror's edges.
    ends: Option<[f32; 4]>,
}

impl Look {
    /// Through an eye of the person's (Unity's space), without the head.
    pub fn eye(at: Pose, sides: [f32; 4]) -> Self {
        Self { from: at.at, view: Mat4::from_rotation_translation(at.turn, at.at).inverse(), near: NEAR, mirrored: false, head: false, sides, ends: None }
    }

    /// What an eye sees in a mirror: `glass` its middle, +Z going into it, `size` metres across and up. None from behind it.
    pub fn mirror(eye: Vec3, glass: Pose, size: Vec2) -> Option<Self> {
        let into = glass.turn * Vec3::Z;
        let at = glass.inverse().turn * (eye - glass.at);
        let far = -at.z;
        if far < NEAR {
            return None;
        }
        let over = Mat4::from_cols(
            (Vec3::X - 2.0 * into.x * into).extend(0.0),
            (Vec3::Y - 2.0 * into.y * into).extend(0.0),
            (Vec3::Z - 2.0 * into.z * into).extend(0.0),
            (2.0 * into.dot(glass.at) * into).extend(1.0),
        );
        let half = size * 0.5;
        let sides = [(-half.x - at.x) / far, (half.x - at.x) / far, (-half.y - at.y) / far, (half.y - at.y) / far];
        Some(Self {
            from: over.transform_point3(eye),
            view: Mat4::from_rotation_translation(glass.turn, eye).inverse() * over,
            near: far,
            mirrored: true,
            head: true,
            sides,
            ends: Some(sides),
        })
    }

    /// The same with its head, or without.
    pub fn with_head(self, head: bool) -> Self {
        Self { head, ..self }
    }

    /// The same, but only that much of it.
    pub fn within(self, sides: [f32; 4]) -> Self {
        Self { sides, ..self }
    }

    /// The pixels of a picture this large that show something: from the left and the top, and how many. (A picture is often larger than what it is for:
    /// the avatar stood out beside and above its mirror by as much.)
    fn shows(&self, size: [u32; 2]) -> [u32; 4] {
        let Some(e) = self.ends else { return [0, 0, size[0], size[1]] };
        let [l, r, b, t] = self.sides;
        let at = |v: f32, from: f32, to: f32, of: u32| ((v - from) / (to - from) * of as f32).round().clamp(0.0, of as f32) as u32;
        let (x, y) = ([at(e[0], l, r, size[0]), at(e[1], l, r, size[0])], [at(e[3], t, b, size[1]), at(e[2], t, b, size[1])]);
        [x[0], y[0], x[1].saturating_sub(x[0]), y[1].saturating_sub(y[0])]
    }

    fn vp(&self) -> Mat4 {
        let [l, r, b, t] = self.sides;
        let (w, h) = ((r - l).max(1e-4), (t - b).max(1e-4));
        Mat4::from_cols(
            Vec4::new(2.0 / w, 0.0, 0.0, 0.0),
            Vec4::new(0.0, 2.0 / h, 0.0, 0.0),
            Vec4::new(-(r + l) / w, -(t + b) / h, 0.0, 1.0),
            Vec4::new(0.0, 0.0, self.near, 0.0),
        ) * self.view
    }
}

/// The part of `whole` that `part` takes, made as large as a number of `step` pixels of `fine` a tangent, and that number: a picture
/// that changes its size with every breath would be a new one each time.
pub fn sized(part: [f32; 4], whole: [f32; 4], fine: f32, step: u32) -> ([f32; 4], [u32; 2]) {
    let (mut sides, mut size) = ([0.0; 4], [0; 2]);
    for k in 0..2 {
        let (from, to, least, most) = (part[2 * k], part[2 * k + 1], whole[2 * k], whole[2 * k + 1]);
        let all = (((most - least) * fine / step as f32).ceil() as u32).max(1);
        size[k] = (((to - from) * fine / step as f32).ceil() as u32).clamp(1, all) * step;
        let long = size[k] as f32 / fine;
        let start = ((from + to - long) * 0.5).min(most - long).max(least);
        (sides[2 * k], sides[2 * k + 1]) = (start, start + long);
    }
    (sides, size)
}

/// How the avatar stands at one moment.
pub struct Stance<'a> {
    /// The skin's matrices without the head, and with it, in the order of [`crate::mesh::Model::binds`].
    pub palettes: [&'a [Mat4]; 2],
    /// None: its face is not seen in this moment's pictures, and may stay as it is.
    pub shaped: Option<&'a [Shaped]>,
    pub hips: Vec3,
    /// How high its hips are where it stands straight, metres: what the light and its shadows are measured by.
    pub unit: f32,
}

/// What pictures are drawn in, one after another.
struct Sheet {
    size: [u32; 2],
    msaa: wgpu::TextureView,
    depth: wgpu::TextureView,
    out: wgpu::Texture,
    shown: wgpu::TextureView,
}

/// One corner of a tracked point's ball, or of the line from it to its part.
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct Mark {
    /// Where it begins and ends: the same place for a ball. w: how thick, metres; which kind.
    from: [f32; 4],
    to: [f32; 4],
    /// The screen's values.
    ink: [f32; 4],
}

/// A ball at a tracked point, and what is drawn round it, metres; a line's thickness.
const BALL: f32 = 0.022;
const LINE: f32 = 0.0045;
/// Their kinds (marks.wgsl): a full ball, a ring, a ring of dashes, a line.
const FULL: f32 = 0.0;
const RING: f32 = 1.0;
const DASHES: f32 = 2.0;
const STROKE: f32 = 3.0;
/// More points than anybody wears.
const MARKS: usize = 64;

/// The marks of these points as `head` (a mirror) sees them, or their own eyes. `ink`: the colour of what is taken, the screen's values.
fn marks(points: &[Point], ink: Vec3, mirror: bool, much: f32) -> Vec<Mark> {
    // Not taken is another colour and another shape; what is lost is faint.
    let (not, lost) = (Vec3::new(1.0, 0.62, 0.20), Vec3::splat(0.72));
    let mark = |from: Vec3, to: Vec3, r: f32, kind: f32, c: Vec3, a: f32| Mark { from: from.extend(r).to_array(), to: to.extend(kind).to_array(), ink: c.extend(a * much).to_array() };
    let mut out = vec![];
    // The lines first: the balls lie over them.
    for p in points.iter().filter(|p| p.how == Taken::Yes && !p.outline) {
        if let Some(part) = p.part.filter(|q| q.distance(p.at) > 1.5 * BALL) {
            out.push(mark(p.at, part, LINE, STROKE, ink, 0.95));
            out.push(mark(part, part, BALL * 0.75, RING, ink, 0.95));
        }
    }
    for p in points.iter().filter(|p| mirror || !p.head) {
        out.push(match p.how {
            Taken::Yes if p.outline => mark(p.at, p.at, BALL * 1.35, RING, ink, 0.9),
            Taken::Yes => mark(p.at, p.at, BALL, FULL, ink, 1.0),
            Taken::No => mark(p.at, p.at, BALL * 1.35, RING, not, 1.0),
            Taken::Lost => mark(p.at, p.at, BALL * 1.35, DASHES, lost, 0.8),
        });
    }
    out.truncate(MARKS);
    out
}

/// What draws them, made as they are shown first and gone with them.
struct Marks {
    pipe: wgpu::RenderPipeline,
    /// The eyes', the mirror's.
    all: [wgpu::Buffer; 2],
    count: [u32; 2],
    /// Where they are, for how much of a picture they take.
    at: [Vec<(Vec3, f32)>; 2],
}

const WAYS: usize = 12;

/// The avatar on the card, for whoever wears it.
/// What it is drawn by, whoever's it is: to be made ahead of the avatar.
pub struct Programs {
    pipes: Arc<Pipes>,
    /// By [`Cut`]'s ways: whole, with holes, clear, soft; by culling; and the same seen in a mirror.
    made: [OnceLock<wgpu::RenderPipeline>; 2 * WAYS],
}

impl Programs {
    pub fn new(pipes: Arc<Pipes>) -> Self {
        Self { pipes, made: std::array::from_fn(|_| OnceLock::new()) }
    }

    /// For the avatar's stage, which draws by the same.
    pub fn pipes(&self) -> Arc<Pipes> {
        self.pipes.clone()
    }

    /// All of them, several at a time: which of them an avatar takes is not known before it is there.
    pub fn ready(&self, d: &wgpu::Device) {
        at_once(self.made.len(), |i| {
            self.pipe(d, i % WAYS, i >= WAYS);
        });
    }

    fn pipe(&self, d: &wgpu::Device, which: usize, mirrored: bool) -> &wgpu::RenderPipeline {
        self.made[which + if mirrored { WAYS } else { 0 }].get_or_init(|| {
            const CORNERS: [wgpu::VertexAttribute; 7] =
                wgpu::vertex_attr_array![0 => Float32x3, 1 => Uint32, 2 => Snorm16x4, 3 => Snorm16x4, 4 => Float32x2, 5 => Uint16x4, 6 => Unorm16x4];
            let p = &self.pipes;
            let (whole, through, soft) = (which / 3 == 0, which / 3 >= 2, which / 3 == 3);
            let layout = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(&p.globals), Some(&p.avatar), Some(&p.material)], immediate_size: 0 });
            d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("worn avatar"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &p.modules[AVATAR],
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout { array_stride: size_of::<crate::mesh::Vertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &CORNERS })],
                },
                // (Unity's front faces are clockwise; a mirror turns them round.)
                primitive: wgpu::PrimitiveState {
                    front_face: if mirrored { wgpu::FrontFace::Ccw } else { wgpu::FrontFace::Cw },
                    cull_mode: [Some(wgpu::Face::Back), Some(wgpu::Face::Front), None][which % 3],
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: AWAY,
                    depth_write_enabled: Some(!through || soft),
                    depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState { count: SAMPLES, ..Default::default() },
                fragment: Some(wgpu::FragmentState {
                    module: &p.modules[AVATAR],
                    entry_point: Some("fs"),
                    compilation_options: wgpu::PipelineCompilationOptions { constants: if whole { &[("whole", 1.0)] } else { &[] }, ..Default::default() },
                    targets: &[Some(wgpu::ColorTargetState { format: WORN, blend: through.then_some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: None,
            })
        })
    }
}

pub struct Worn {
    stage: Stage,
    views: [(wgpu::Buffer, wgpu::BindGroup); LOOKS],
    sheet: Option<Sheet>,
    /// The mirror is usually much smaller. DX12 resolves the entire surface even when scissored.
    mirror: Option<Sheet>,
    reflected: f32,
    /// What the last pose's pictures needed of it, and since when that is much less than there is.
    needs: [u32; 2],
    roomy: Option<f32>,
    programs: Arc<Programs>,
    /// The pose's, for each picture's own.
    globals: Globals,
    casts: Vec<Option<[Vec3; 2]>>,
    clock: f32,
    marks: Option<Marks>,
    moved: crate::morphed::Moved,
}

impl Worn {
    /// Of an avatar that is on the card, which this then has for itself.
    pub fn new(d: &wgpu::Device, stage: Stage) -> Self {
        let programs = Arc::new(Programs::new(stage.pipes.clone()));
        Self::by(d, stage, programs)
    }

    /// The same, drawn by these: of the pipes its stage was made with.
    pub fn by(d: &wgpu::Device, stage: Stage, programs: Arc<Programs>) -> Self {
        debug_assert!(Arc::ptr_eq(&programs.pipes, &stage.pipes));
        let p = &stage.pipes;
        let views = std::array::from_fn(|_| {
            let b = buffer(d, "worn frame", size_of::<Globals>(), wgpu::BufferUsages::UNIFORM);
            let bind = bound(
                d,
                "worn frame",
                &p.globals,
                &[b.as_entire_binding(), wgpu::BindingResource::Sampler(&p.clamp), wgpu::BindingResource::TextureView(&stage.shadow), wgpu::BindingResource::Sampler(&p.compare)],
            );
            (b, bind)
        });
        let casts = stage.casts.clone();
        Self { stage, views, sheet: None, mirror: None, reflected: 0.0, needs: [0; 2], roomy: None, programs, globals: bytemuck::Zeroable::zeroed(), casts, clock: 0.0, marks: None, moved: Default::default() }
    }

    /// It is worn in place of `was`: what that was drawn in is this one's.
    pub fn takes_over(&mut self, was: &mut Self) {
        (self.sheet, self.needs, self.roomy) = (was.sheet.take(), was.needs, None);
        (self.mirror, self.reflected) = (was.mirror.take(), self.clock);
        (was.needs, was.roomy) = ([0; 2], None);
    }

    /// It is worn no more, and kept: without what it was drawn in.
    pub fn rests(&mut self) {
        (self.sheet, self.needs, self.roomy) = (None, [0; 2], None);
        self.mirror = None;
    }

    /// Its next pictures are coarser: what they are drawn in is made as large as they are, and not kept for the larger ones of before.
    pub fn fits_again(&mut self) {
        (self.sheet, self.roomy) = (None, None);
    }

    /// The avatar's meshes that are not shown.
    pub fn hide(&mut self, meshes: Vec<bool>) {
        self.stage.hidden = meshes;
    }

    /// Makes what the pictures are drawn by, several at a time: on a worker, before the first.
    pub fn ready(&self, d: &wgpu::Device, mirrored: bool) {
        let mut all: Vec<(bool, usize)> = self.stage.pieces.iter().map(|c| (mirrored, Self::pipe_of(c))).collect();
        all.sort_unstable();
        all.dedup();
        at_once(all.len(), |i| {
            self.programs.pipe(d, all[i].1, all[i].0);
        });
    }

    fn pipe_of(c: &Cut) -> usize {
        3 * if c.soft { 3 } else if c.through { 2 } else { usize::from(!c.whole) } + c.cull
    }

    /// Time goes on, and nothing of it is in view: what it was drawn in goes after a while. (Every pose begins with this.)
    pub fn unseen(&mut self, dt: f32) {
        self.clock += dt;
        if self.clock - self.reflected > 1.5 {
            self.mirror = None;
        }
        let area = |s: [u32; 2]| u64::from(s[0]) * u64::from(s[1]);
        if self.sheet.as_ref().is_some_and(|s| 2 * area(s.size) > 3 * area(self.needs)) {
            if self.clock - *self.roomy.get_or_insert(self.clock) > 1.5 {
                (self.sheet, self.roomy) = (None, None);
            }
        } else {
            self.roomy = None;
        }
        self.needs = [0; 2];
    }

    /// How it stands, both ways (without its head, with it), for [`Self::seen`]: nothing is sent to the card yet.
    pub fn stands(&mut self, palettes: [&[Mat4]; 2]) {
        let st = &mut self.stage;
        st.matrices.clear();
        palettes.iter().for_each(|p| st.matrices.extend_from_slice(&p[..st.bones.min(p.len())]));
    }

    /// Goes on to this moment: every picture after it is of it. `dt` seconds since the last.
    pub fn pose(&mut self, q: &wgpu::Queue, enc: &mut wgpu::CommandEncoder, d: &wgpu::Device, s: &Stance, light: &Light, dt: f32) {
        self.unseen(dt);
        self.stands(s.palettes);
        let st = &mut self.stage;
        let u = s.unit.max(0.05);
        q.write_buffer(&st.palette, 0, bytemuck::cast_slice(&st.matrices));
        if st.morphs.slots > 0 {
            let others = s.shaped.map(|w| self.moved.go(&st.morphs, w)).unwrap_or_default();
            if !others.is_empty() {
                q.write_buffer(&st.morph, 32 * (1 + others.start as u64), bytemuck::cast_slice(&self.moved.corners()[others]));
            }
        }
        let skin = Skin::default();
        let skins = [0, 1].map(|i| SkinU { rim: Vec4::ZERO, fill: Vec4::ZERO, edge: skin.edge.extend(skin.edge_width), how: Vec4::new(0.0, 0.0, 1.0, 0.0), smear: Vec3::ZERO.extend((i * st.bones) as f32) });
        q.write_buffer(&st.skins, 0, bytemuck::cast_slice(&skins));

        let turned = |yaw: f32, pitch: f32| Quat::from_rotation_y(yaw.to_radians()) * Quat::from_rotation_x(-pitch.to_radians()) * Vec3::Z;
        let kd = turned(light.key_yaw, light.key_pitch.clamp(12.0, 75.0));
        let mid = Vec3::new(s.hips.x, (s.hips.y * 0.9).max(0.7 * u), s.hips.z);
        // (Its arms may be straight up.)
        let r = 1.1 * 1.9 * u;
        let light_vp = orthographic(-r, r, -r, r, 0.0, 8.0 * u) * look_to_mat4(mid + kd * 4.0 * u, -kd, Vec3::Y);
        let far = Vec4::new(0.0, -1000.0, 0.0, 1e-3);
        self.globals = Globals {
            light_vp,
            key_dir: kd.extend(light.shadow.clamp(0.0, 1.0)),
            key: light.key.extend(0.0),
            rim_l_dir: turned(light.key_yaw - 174.0, 28.0).extend(0.0),
            rim_l: light.rim_l.extend(0.0),
            rim_r_dir: turned(light.key_yaw + 108.0, 22.0).extend(0.0),
            rim_r: light.rim_r.extend(0.0),
            above: light.above.extend(light.depth),
            around: light.around.extend(0.0),
            below: light.below.extend(0.0),
            root: Vec3::new(s.hips.x, 0.0, s.hips.z).extend(u),
            bulk: [far; 4],
            ..bytemuck::Zeroable::zeroed()
        };
        q.write_buffer(&st.globals, 0, bytemuck::bytes_of(&self.globals));

        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("worn avatar shadow"),
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: &st.shadow, depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }), stencil_ops: None }),
            ..Default::default()
        });
        pass.set_bind_group(0, &st.bind_shadow, &[]);
        let pipes = &st.pipes;
        st.body(&mut pass, 1, false, |c| {
            let (p, cull) = pipe_for(Some(Pipe::Shadow), c, true);
            pipes.get(d, p, cull)
        });
    }

    /// The person's tracked points, over the body in every picture after it; none: nothing of that is left. `much`: 0 to 1, as they come and go.
    pub fn mark(&mut self, d: &wgpu::Device, q: &wgpu::Queue, points: &[Point], ink: Vec3, much: f32) {
        if points.is_empty() || much <= 0.0 {
            self.marks = None;
            return;
        }
        let m = self.marks.get_or_insert_with(|| Marks {
            pipe: Self::mark_pipe(d, &self.stage.pipes),
            all: std::array::from_fn(|_| buffer(d, "tracked points", MARKS * size_of::<Mark>(), wgpu::BufferUsages::VERTEX)),
            count: [0; 2],
            at: Default::default(),
        });
        for k in 0..2 {
            let all = marks(points, ink, k == 1, much);
            q.write_buffer(&m.all[k], 0, bytemuck::cast_slice(&all));
            m.count[k] = all.len() as u32;
            m.at[k].clear();
            m.at[k].extend(all.iter().flat_map(|m| [m.from, m.to].map(|p| (Vec3::new(p[0], p[1], p[2]), m.from[3] * 1.3))));
        }
    }

    fn mark_pipe(d: &wgpu::Device, p: &Pipes) -> wgpu::RenderPipeline {
        const EACH: [wgpu::VertexAttribute; 3] = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4];
        let text = concat!(include_str!("../shaders/shade.wgsl"), include_str!("../shaders/common.wgsl"), include_str!("../shaders/marks.wgsl"));
        let module = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("tracked points"), source: wgpu::ShaderSource::Wgsl(text.into()) });
        let layout = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(&p.globals)], immediate_size: 0 });
        d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("tracked points"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout { array_stride: size_of::<Mark>() as u64, step_mode: wgpu::VertexStepMode::Instance, attributes: &EACH })],
            },
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() },
            // Over the body: a tracker on the belly is seen through the arm before it.
            depth_stencil: Some(wgpu::DepthStencilState { format: AWAY, depth_write_enabled: Some(false), depth_compare: Some(wgpu::CompareFunction::Always), stencil: Default::default(), bias: Default::default() }),
            multisample: wgpu::MultisampleState { count: SAMPLES, ..Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: WORN, blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview_mask: None,
            cache: None,
        })
    }

    /// What the body takes of what `look` sees, tangents as [`Look::sides`]; none where nothing of it is there. Never too little.
    pub fn seen(&self, look: &Look) -> Option<[f32; 4]> {
        let bones = self.stage.bones;
        let palette = self.stage.matrices.get(usize::from(look.head) * bones..)?;
        let mut all: Option<[f32; 4]> = None;
        let mut take = |p: Vec3| {
            let (x, y) = (p.x / p.z, p.y / p.z);
            let a = all.get_or_insert([x, x, y, y]);
            *a = [a[0].min(x), a[1].max(x), a[2].min(y), a[3].max(y)];
        };
        for (m, b) in palette.iter().zip(&self.casts) {
            let Some([lo, hi]) = *b else { continue };
            // The head's, where it is not drawn: all of them are one point.
            if m.x_axis.length_squared() < 1e-12 {
                continue;
            }
            let m = look.view * *m;
            let at: [Vec3; 8] = std::array::from_fn(|k| m.transform_point3(Vec3::new([lo.x, hi.x][k & 1], [lo.y, hi.y][k >> 1 & 1], [lo.z, hi.z][k >> 2])));
            for (k, p) in at.iter().enumerate() {
                if p.z >= look.near {
                    take(*p);
                }
                // Where an edge of the box comes out from behind the eye.
                for other in [1, 2, 4].map(|e| k ^ e).into_iter().filter(|o| *o > k) {
                    let o = at[other];
                    if (p.z >= look.near) != (o.z >= look.near) {
                        take(p.lerp(o, (look.near - p.z) / (o.z - p.z)).with_z(look.near));
                    }
                }
            }
        }
        // A point is a ball round its place, as wide from here as it is near.
        for (at, r) in self.marks.iter().flat_map(|m| &m.at[usize::from(look.head)]) {
            let p = look.view.transform_point3(*at);
            if p.z > look.near + r {
                let r = 1.5 * r / p.z;
                let (x, y) = (p.x / p.z, p.y / p.z);
                let a = all.get_or_insert([x, x, y, y]);
                *a = [a[0].min(x - r), a[1].max(x + r), a[2].min(y - r), a[3].max(y + r)];
            }
        }
        let (a, s) = (all?, look.sides);
        let cut = [a[0].max(s[0]), a[1].min(s[1]), a[2].max(s[2]), a[3].min(s[3])];
        (cut[1] > cut[0] && cut[3] > cut[2]).then_some(cut)
    }

    /// Draws the pose as each of `looks` sees it, each `size` pixels, beside one another into `onto`, from its corner on. `first` is how many
    /// of this pose were drawn before. Slots 0 and 1 are the body's, 2 and 3 the mirror's even when the body was out of view.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&mut self, d: &wgpu::Device, q: &wgpu::Queue, enc: &mut wgpu::CommandEncoder, first: usize, looks: &[Look], size: [u32; 2], onto: &wgpu::Texture) {
        let sheet = if first >= 2 {
            self.reflected = self.clock;
            // The overlay already keeps its size steady. Split a tall mirror evenly over the same
            // number of passes so even the last pass has almost no empty rows to resolve.
            let need = [size[0], size[1].div_ceil(size[1].div_ceil(ROWS).max(1))];
            if self.mirror.as_ref().is_some_and(|s| s.size != need) {
                self.mirror = None;
            }
            self.mirror.get_or_insert_with(|| Sheet::new(d, need))
        } else {
            let need = [size[0], size[1].min(ROWS)];
            self.needs = [self.needs[0].max(need[0]), self.needs[1].max(need[1])];
            let has = self.sheet.as_ref().map(|s| s.size);
            if has.is_some_and(|s| s[0] < need[0] || s[1] < need[1]) {
                self.sheet = None;
            }
            self.sheet.get_or_insert_with(|| Sheet::new(d, has.map_or(need, |s| [s[0].max(need[0]), s[1].max(need[1])])))
        };
        let band = sheet.size[1].max(1);
        for (k, look) in looks.iter().take(LOOKS.saturating_sub(first)).enumerate() {
            let whole = Vec4::new(0.0, 0.0, size[0] as f32, size[1] as f32);
            let g = Globals {
                vp: look.vp(),
                cam: look.from.extend(self.clock),
                right: look.view.inverse().transform_vector3(Vec3::X).extend(0.0),
                up: look.view.inverse().transform_vector3(Vec3::Y).extend(0.0),
                size: Vec4::new(whole.z, whole.w, 1.0 / whole.z, 1.0 / whole.w),
                part: whole,
                halo: whole,
                ..self.globals
            };
            q.write_buffer(&self.views[first + k].0, 0, bytemuck::bytes_of(&g));
            for top in (0..size[1]).step_by(band as usize) {
                let rows = (size[1] - top).min(band);
                let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("worn avatar"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &sheet.msaa,
                        depth_slice: None,
                        resolve_target: Some(&sheet.shown),
                        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Discard },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: &sheet.depth, depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0.0), store: wgpu::StoreOp::Discard }), stencil_ops: None }),
                    ..Default::default()
                });
                // The whole picture's, moved up: each part has the very pixels it would have in one piece.
                pass.set_viewport(0.0, -(top as f32), size[0] as f32, size[1] as f32, 0.0, 1.0);
                let [x, y, wide, high] = look.shows(size);
                let (from, to) = (y.max(top), (y + high).min(top + rows));
                // (Where none of it shows it stays empty.)
                if wide > 0 && to > from {
                    pass.set_scissor_rect(x, from - top, wide, to - from);
                    pass.set_bind_group(0, &self.views[first + k].1, &[]);
                    self.stage.body(&mut pass, u32::from(look.head), look.mirrored, |c| Some(self.programs.pipe(d, Self::pipe_of(c), look.mirrored)));
                    if let Some(m) = &self.marks {
                        let of = usize::from(look.head);
                        pass.set_pipeline(&m.pipe);
                        pass.set_bind_group(0, &self.views[first + k].1, &[]);
                        pass.set_vertex_buffer(0, m.all[of].slice(..));
                        pass.draw(0..4, 0..m.count[of]);
                    }
                }
                drop(pass);
                enc.copy_texture_to_texture(
                    sheet.out.as_image_copy(),
                    wgpu::TexelCopyTextureInfo { origin: wgpu::Origin3d { x: k as u32 * size[0], y: top, z: 0 }, ..onto.as_image_copy() },
                    wgpu::Extent3d { width: size[0], height: rows, depth_or_array_layers: 1 },
                );
            }
        }
    }

    /// What it draws in takes this much of the card's memory: samples, their depth, and the picture.
    pub fn sheet_bytes(&self) -> u64 {
        self.sheet.iter().chain(&self.mirror).map(|s| u64::from(s.size[0]) * u64::from(s.size[1]) * u64::from(8 * SAMPLES + 4)).sum()
    }
}

impl Sheet {
    fn new(d: &wgpu::Device, size: [u32; 2]) -> Self {
        let view = |t: &wgpu::Texture| t.create_view(&Default::default());
        let make = |label, samples, format, usage| {
            d.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: samples,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | usage,
                view_formats: &[],
            })
        };
        let out = make("worn avatar", 1, WORN, wgpu::TextureUsages::COPY_SRC);
        let none = wgpu::TextureUsages::empty();
        Self { size, msaa: view(&make("worn avatar samples", SAMPLES, WORN, none)), depth: view(&make("worn avatar depth", SAMPLES, AWAY, none)), shown: view(&out), out }
    }
}

/// Wearer::palette collapses all of these bones to the same point. Keep any triangle with even one corner
/// influenced by another bone. Only mixed pieces need extra indices, in the original order even for glass.
/// The original list stays intact for the shadow and mirror.
pub(super) fn without_head(model: &mut Model, pieces: &mut [Cut], head: &[bool], limit: u64) {
    let gone: Vec<_> = model.vertices.iter().map(|v| v.joints.iter().zip(v.weights).all(|(&j, w)| w == 0 || head[j as usize])).collect();
    let indices = &mut model.indices;
    let limit = limit.min(u64::from(u32::MAX)) as usize & !3;
    for c in pieces {
        let [first, count] = c.eyes;
        let start = first as usize;
        let end = start + count as usize;
        let hidden = |t: &[u32]| t.iter().all(|&i| gone[i as usize]);
        let mut triangles = indices[start..end].chunks_exact(3);
        let Some(skip) = triangles.position(hidden) else { continue };
        if triangles.all(hidden) {
            c.eyes[1] = skip as u32 * 3;
            continue;
        }
        // Even a model near the device's limit can still be worn using its full list.
        let at = indices.len();
        if at + count as usize > limit {
            continue;
        }
        indices.extend_from_within(start..start + skip * 3);
        for i in (start + (skip + 1) * 3..end).step_by(3) {
            if !hidden(&indices[i..i + 3]) {
                indices.extend_from_within(i..i + 3);
            }
        }
        c.eyes = [at as u32, (indices.len() - at) as u32];
    }
}

impl Stage {
    /// Every piece that is shown (`mirrored`: in a mirror), by the pipeline each takes, with bones and looks number `i`.
    fn body<'p>(&self, pass: &mut wgpu::RenderPass, i: u32, mirrored: bool, pipe: impl Fn(&Cut) -> Option<&'p wgpu::RenderPipeline>) {
        pass.set_bind_group(1, &self.avatar, &[]);
        pass.set_vertex_buffer(0, self.vertices.slice(..));
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
        for c in self.pieces.iter().filter(|c| c.seen.shows(mirrored) && !self.hidden.get(c.piece.mesh).is_some_and(|h| *h)) {
            let [first, count] = if i == 0 { c.eyes } else { [c.piece.first, c.piece.count] };
            if count == 0 {
                continue;
            }
            let Some(with) = pipe(c) else { continue };
            pass.set_pipeline(with);
            pass.set_bind_group(2, &self.materials[c.piece.material], &[]);
            pass.draw_indexed(first..first + count, 0, i..i + 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glass_at_the_neck_keeps_its_order_and_even_the_smallest_weight() {
        use crate::mesh::Vertex;
        let head = Vertex { joints: [1, 0, 0, 0], weights: [65535, 0, 0, 0], ..Default::default() };
        let neck = Vertex { weights: [65534, 1, 0, 0], ..head };
        let original = vec![3, 0, 1, 0, 1, 2, 1, 2, 3];
        let mut model = Model { vertices: vec![head, head, head, neck], indices: original.clone(), ..Default::default() };
        let cut = |first, count| Cut { piece: Piece { first, count, material: 0, mesh: 0 }, eyes: [first, count], cull: 2, through: true, soft: false, whole: false, seen: Default::default() };
        let mut cuts = [cut(0, 9), cut(3, 3), cut(6, 3)];
        without_head(&mut model, &mut cuts, &[false, true], 100);
        assert_eq!(cuts.map(|c| c.eyes), [[9, 6], [3, 0], [6, 3]]);
        assert_eq!(&model.indices[..9], original.as_slice());
        assert_eq!(&model.indices[9..], &[3, 0, 1, 1, 2, 3]);
    }

    fn on(look: &Look, p: Vec3) -> Vec3 {
        let v = look.vp() * p.extend(1.0);
        v.truncate() / v.w
    }

    #[test]
    fn an_eye_sees_what_is_ahead_where_its_sides_say() {
        // Turned to the right: +X is ahead.
        let look = Look::eye(Pose::new(Vec3::new(1.0, 1.6, 0.0), Quat::from_rotation_y(90f32.to_radians())), [-0.5, 1.0, -1.0, 0.5]);
        // Two metres ahead, at the picture's right end (-Z) and its top.
        let p = on(&look, Vec3::new(3.0, 1.6 + 1.0, -2.0));
        assert!((p.x - 1.0).abs() < 1e-5 && (p.y - 1.0).abs() < 1e-5 && (p.z - NEAR / 2.0).abs() < 1e-5, "{p}");
        let p = on(&look, Vec3::new(3.0, 1.6 - 2.0, 1.0));
        assert!((p.x + 1.0).abs() < 1e-5 && (p.y + 1.0).abs() < 1e-5, "{p}");
    }

    /// What is seen in the glass is where the line from its image behind the glass to the eye goes through it.
    #[test]
    fn a_mirror_shows_what_stands_before_it() {
        let glass = Pose::new(Vec3::new(0.0, 1.0, 2.0), Quat::IDENTITY);
        let eye = Vec3::new(0.2, 1.5, 0.5);
        let look = Look::mirror(eye, glass, Vec2::new(1.0, 1.5)).unwrap();
        let p = Vec3::new(-0.3, 0.8, 0.9);
        let image = Vec3::new(p.x, p.y, 2.0 * 2.0 - p.z);
        let t = (2.0 - eye.z) / (image.z - eye.z);
        let through = eye.lerp(image, t) - glass.at;
        let seen = on(&look, p);
        assert!((seen.x - through.x / 0.5).abs() < 1e-5 && (seen.y - through.y / 0.75).abs() < 1e-5, "{seen} {through}");
        assert!(seen.z > 0.0 && seen.z < 1.0);
        // On the glass is nearest, and what is behind it is not seen.
        assert!((on(&look, Vec3::new(0.1, 1.0, 2.0)).z - 1.0).abs() < 1e-5 && on(&look, Vec3::new(0.1, 1.0, 2.2)).z > 1.0);
        assert!(Look::mirror(Vec3::new(0.0, 1.0, 2.5), glass, Vec2::ONE).is_none());
    }

    #[test]
    fn a_picture_is_whole_steps_large_and_stays_in_the_eye() {
        let whole = [-1.0, 1.2, -1.1, 1.0];
        let (sides, size) = sized([-0.3, 0.21, -1.1, -0.4], whole, 800.0, 64);
        assert_eq!(size, [448, 576]);
        assert!((sides[1] - sides[0] - 0.56).abs() < 1e-5 && (sides[3] - sides[2] - 0.72).abs() < 1e-5);
        assert!(sides[0] <= -0.3 && sides[1] >= 0.21 && sides[2] >= -1.1 - 1e-6 && sides[3] >= -0.4);
        let (sides, size) = sized(whole, whole, 800.0, 64);
        assert_eq!(size, [1792, 1728]);
        assert!(sides[0] <= -1.0 && sides[1] >= 1.2 && sides[2] <= -1.1 && sides[3] >= 1.0);
    }
}
