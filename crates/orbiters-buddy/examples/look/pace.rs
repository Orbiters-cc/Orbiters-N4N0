//! How smoothly it moves while nobody is near: `--pace <plan>`. It is asked for pictures as its window asks, and every corner of its
//! skin is looked at, not only the places [`Seen`] goes by: how far the farthest one goes from one picture to the next.
use orbiters_buddy::brain::{HOBBIES, Plan};
use orbiters_buddy::buddy::Buddy;
use orbiters_buddy::draw::Seen;
use orbiters_buddy::world::{P, Size, p};
use orbiters_character::format::Character;
use orbiters_character::glam::{Mat4, Vec3};
use orbiters_character::mesh::{Model, Vertex};
use orbiters_character::player::Player;
use orbiters_character::rig::Rig;
use std::sync::Arc;
use std::time::Instant;

const SECS: f32 = 128.0;
/// More than this from one picture to the next is seen as a jump, pixels, where it stood still longer than a thirtieth of a second before:
/// what goes on quicker than that, picture by picture, is a movement.
const JUMP: f32 = 1.0;
const STOOD: f32 = 0.045;

fn places(p: &Player, skin: &[Vertex], b: &Buddy) -> Vec<P> {
    let m: Vec<Mat4> = p.palette().collect();
    let of = |v: &Vertex| v.joints.iter().zip(v.weights).filter(|(_, w)| *w > 0).map(|(j, w)| m[usize::from(*j)].transform_point3(v.pos.into()) * (f32::from(w) / 65535.0)).sum::<Vec3>();
    skin.iter().map(of).map(|v| b.base() - self::p(v.x, v.y) * (b.size.hip / p.rig.unit)).collect()
}
pub fn pace(c: &Character, what: &str, hip: f32, hz: f32) -> anyhow::Result<()> {
    let (rig, skel) = Rig::new(c)?;
    let model = Model::new(c, &skel, &rig.faces, rig.floor)?;
    let mut player = Player::new(c, Arc::new(rig), skel, model.binds, &orbiters_character::acts::ACTS[0]);
    player.take_skin(&model.vertices);
    let skin: Vec<Vertex> = model.vertices.iter().step_by(model.vertices.len() / 6000 + 1).copied().collect();
    let secs = 900.0;
    let plan = match what {
        "sit" => Plan::Sit { secs },
        "sleep" => Plan::Sleep { secs },
        h => Plan::Stand { hobby: HOBBIES.iter().find(|k| **k == h).copied(), secs },
    };
    let mut b = Buddy::new(7, Size::new(hip, player.rig.body.top), p(400.0, 850.0), p(0.0, 0.0));
    b.stays = true;
    b.sees(crate::film::desktop());
    (0..200).for_each(|_| b.tick(&mut player, 1.0 / 60.0));
    b.at_once(plan);
    (0..40 * 60).for_each(|_| {
        b.pointer(None, 1.0 / 60.0);
        b.tick(&mut player, 1.0 / 60.0)
    });
    let (mut seen, mut gone, mut looks, mut cost, mut ticks, mut since) = (Seen::default(), 0.0, 0, 0.0, 0.0, 0.0);
    let (mut at, mut steps) = (vec![], vec![]);
    while gone < SECS {
        // (A picture comes with the display's next one.)
        let want = seen.wait(b.rate(), hz);
        let dt = (want * hz - 0.2).ceil().max(1.0) / hz;
        let t = Instant::now();
        b.pointer(None, dt);
        b.tick(&mut player, dt);
        ticks += t.elapsed().as_secs_f64();
        (gone, since, looks) = (gone + dt, since + dt, looks + 1);
        let t = Instant::now();
        let draws = seen.differs(&player, b.drawn(), b.base(), b.grounded(), dt);
        cost += t.elapsed().as_secs_f64();
        if draws {
            let now = places(&player, &skin, &b);
            let far = now.iter().zip(&at).map(|(a, b): (&P, &P)| (*a - *b).long()).fold(0.0, f32::max);
            if !at.is_empty() {
                steps.push((far, since));
            }
            (at, since) = (now, 0.0);
        }
    }
    let minute = 60.0 / gone;
    steps.sort_by(|a, b| a.0.total_cmp(&b.0));
    let of = |k: f32| steps.get(((steps.len() as f32 - 1.0) * k) as usize).map_or(0.0, |s| s.0);
    let jumps: Vec<f32> = steps.iter().filter(|s| s.0 > JUMP && s.1 > STOOD).map(|s| s.0).collect();
    println!(
        "{what:12} {:5.0} pictures and {:5.0} looks a minute; a step is {:.2} px, 9 in 10 under {:.2}, 99 in 100 under {:.2}, the largest {:.2}; out of a stop {:4.1} a minute over {JUMP}, the largest {:.1} px; a movement costs {:.0} us and a look {:.0}",
        steps.len() as f32 * minute, looks as f32 * minute, of(0.5), of(0.9), of(0.99), of(1.0), jumps.len() as f32 * minute, jumps.last().unwrap_or(&0.0), ticks / f64::from(looks) * 1e6, cost / f64::from(looks) * 1e6
    );
    Ok(())
}
