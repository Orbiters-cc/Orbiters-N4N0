//! What a flow feels (batch 1239): VRChat's frame rate, the connection, an avatar's pose, a phrase that was said. The feeling itself is
//! [`crate::senses`]'s, which measures and listens only while a flow asks for it ([`Engine::feels`]); here are the blocks, each kept as one
//! of its own, and what they say.

use super::{lasts, marked, plain, plain_name, Cause, Check, Engine, Flow, Made, More, Run, Start, Wrong};
use crate::automations::Why;
use crate::senses::poses::{Does, Held, Pose};
use crate::senses::{short, Feel, Felt, Measure, Side};
use orbiters_i18n::tr;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// On that side of `limit` over `seconds` together: frames a second, or milliseconds to VRChat and back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Level {
    pub side: Side,
    pub limit: u32,
    pub seconds: u16,
}

impl Level {
    fn feel(self, of: Measure) -> Feel {
        Feel::Level { of, side: self.side, limit: self.limit, seconds: self.seconds }
    }
}

impl Start {
    /// What it feels; none: it starts by something else.
    pub fn feel(&self) -> Option<Feel> {
        Some(match self {
            Start::Frames(level) => level.feel(Measure::Frames),
            Start::Ping(level) => level.feel(Measure::Ping),
            Start::Freeze { ms } => Feel::Hitch { ms: *ms },
            Start::Silent { seconds } => Feel::Stall { seconds: *seconds },
            Start::Dropped => Feel::Dropped,
            Start::Pose { pose } => Feel::Pose { pose: pose.clone() },
            Start::Said { phrases, while_muted, without_vrchat } => Feel::Said { phrases: phrases.clone(), while_muted: *while_muted, without_vrchat: *without_vrchat },
            _ => return None,
        })
    }

    pub fn of_feel(feel: Feel) -> Start {
        match feel {
            Feel::Level { of: Measure::Frames, side, limit, seconds } => Start::Frames(Level { side, limit, seconds }),
            Feel::Level { of: Measure::Ping, side, limit, seconds } => Start::Ping(Level { side, limit, seconds }),
            Feel::Hitch { ms } => Start::Freeze { ms },
            Feel::Stall { seconds } => Start::Silent { seconds },
            Feel::Dropped => Start::Dropped,
            Feel::Pose { pose } => Start::Pose { pose },
            Feel::Said { phrases, while_muted, without_vrchat } => Start::Said { phrases, while_muted, without_vrchat },
        }
    }

    /// Whether a value comes with it ([`super::osc::VALUE`]).
    pub fn brings(&self) -> bool {
        matches!(self, Start::Osc { .. } | Start::Parameter { .. } | Start::Midi { .. } | Start::Frames(_) | Start::Ping(_))
    }

    /// Whether the microphone is open while a flow that starts so is on.
    pub fn listens(&self) -> bool {
        matches!(self, Start::Said { .. })
    }
}

impl More {
    /// What it feels, and whether that must not be so.
    pub fn feel(&self) -> Option<(Feel, bool)> {
        Some(match self {
            More::Frames(level) => (level.feel(Measure::Frames), false),
            More::Ping(level) => (level.feel(Measure::Ping), false),
            More::Silent { seconds, not } => (Feel::Stall { seconds: *seconds }, *not),
            More::Pose { pose, not } => (Feel::Pose { pose: pose.clone() }, *not),
            _ => return None,
        })
    }

    /// None: it only happens, and nothing of it lasts ([`Feel::lasts`]).
    pub fn of_feel(feel: Feel, not: bool) -> Option<More> {
        Some(match feel {
            Feel::Level { of: Measure::Frames, side, limit, seconds } => More::Frames(Level { side, limit, seconds }),
            Feel::Level { of: Measure::Ping, side, limit, seconds } => More::Ping(Level { side, limit, seconds }),
            Feel::Stall { seconds } => More::Silent { seconds, not },
            Feel::Pose { pose } => More::Pose { pose, not },
            Feel::Hitch { .. } | Feel::Dropped | Feel::Said { .. } => return None,
        })
    }
}

fn felt_by(c: &Check) -> Option<(Feel, bool)> {
    match c.bare() {
        Check::More(more) => more.feel(),
        _ => None,
    }
}

/// Everything `flow` feels: what starts it and what it checks.
pub fn feels_of(flow: &Flow) -> impl Iterator<Item = Feel> + '_ {
    flow.start.feel().into_iter().chain(flow.checks().filter_map(felt_by).map(|(feel, _)| feel))
}

/// Whether `flow` has anything only a program of the ninth kind runs.
pub(super) fn uses(flow: &Flow) -> bool {
    feels_of(flow).next().is_some()
}

/// What is wrong with what `flow` feels.
pub(super) fn valid(flow: &Flow) -> Result<(), Wrong> {
    feels_of(flow).find_map(|feel| feel.problem()).map_or(Ok(()), Err)
}

/// "my connection's ping is over [150 ms]", "my connection answers".
pub(super) fn check_says(feel: &Feel, not: bool) -> String {
    let says = if not { feel.checks_not() } else { feel.checks() };
    match feel {
        // Without a value of its own to press, all of it is one.
        Feel::Stall { .. } | Feel::Pose { pose: Pose::Any { .. } } => marked(&says),
        _ => says,
    }
}

/// Whether it is so now, as `felt` has it; what is not there is not known.
pub(super) fn holds(felt: &HashMap<Feel, bool>, feel: Feel, not: bool) -> Result<(), Why> {
    match felt.get(&feel) {
        None => Err(Why::FeelsUnknown { feel }),
        Some(is) if *is != not => Ok(()),
        Some(_) => Err(Why::Feels { feel, not }),
    }
}

/// What happened, told in the flow's own words when the person wrote none.
pub(super) fn told(feel: &Feel, value: Option<i64>) -> String {
    let count = |least: u32| value.and_then(|v| u32::try_from(v).ok()).unwrap_or(least);
    match feel {
        Feel::Level { of: Measure::Frames, limit, .. } => tr!("VRChat runs at {number}", number = Measure::Frames.number(count(*limit))),
        Feel::Level { of: Measure::Ping, .. } if value.is_none() => tr("Your connection hardly answers").into(),
        Feel::Level { of: Measure::Ping, limit, .. } => tr!("Your connection's ping is {number}", number = Measure::Ping.number(count(*limit))),
        Feel::Hitch { ms } => tr!("VRChat froze for {time}", time = short(count(*ms))),
        Feel::Stall { seconds } => tr!("Your connection has not answered for {time}", time = lasts(count(u32::from(*seconds) * 1_000) / 1_000)),
        Feel::Dropped => tr("VRChat lost its connection").into(),
        Feel::Pose { pose: Pose::Any { does: Does::Sit } } => tr("Your avatar sits").into(),
        Feel::Pose { pose: Pose::Any { does: Does::Lie } } => tr("Your avatar lies down").into(),
        Feel::Pose { pose: Pose::Any { does: Does::Kneel } } => tr("Your avatar kneels").into(),
        Feel::Pose { pose: Pose::Any { does: Does::Crouch } } => tr("Your avatar crouches").into(),
        Feel::Pose { pose } => tr!("You are in the pose “{pose}”", pose = plain(&pose.name())),
        Feel::Said { .. } => tr("N4N0 heard you say it").into(),
    }
}

/// Why a check of `feel` did not hold.
pub(crate) fn was_not(feel: &Feel, not: bool) -> String {
    match feel {
        Feel::Level { of, side, limit, .. } => {
            let limit = of.number(*limit);
            match (of, side) {
                (Measure::Frames, Side::Under) => tr!("VRChat did not run under {number}", number = limit),
                (Measure::Frames, Side::Over) => tr!("VRChat did not run over {number}", number = limit),
                (Measure::Ping, Side::Under) => tr!("Your connection's ping was not under {number}", number = limit),
                (Measure::Ping, Side::Over) => tr!("Your connection's ping was not over {number}", number = limit),
            }
        }
        Feel::Stall { .. } if not => tr("Your connection did not answer").into(),
        Feel::Stall { .. } => tr("Your connection answered").into(),
        _ if not => tr("Your avatar was in that pose").into(),
        _ => tr("Your avatar was not in that pose").into(),
    }
}

/// Why a check of `feel` could not be made.
pub(crate) fn not_known(feel: &Feel) -> &'static str {
    match feel {
        Feel::Level { of: Measure::Frames, .. } => tr("VRChat's frame rate was not known"),
        Feel::Level { of: Measure::Ping, .. } => tr("Your connection's ping was not known"),
        Feel::Stall { .. } => tr("Whether your connection answered was not known"),
        _ => tr("Your avatar's pose was not known"),
    }
}

/// What there is to feel for a flow to be tried: just what it waits for.
pub fn example(feel: &Feel) -> Felt {
    let value = match feel {
        Feel::Level { limit, .. } => Some(i64::from(*limit)),
        Feel::Hitch { ms } => Some(i64::from(*ms)),
        Feel::Stall { seconds } => Some(i64::from(*seconds) * 1_000),
        Feel::Dropped | Feel::Pose { .. } | Feel::Said { .. } => None,
    };
    Felt { feel: feel.clone(), value }
}

/// Whether the avatar's parameter `name` can say `pose`.
fn told_by(pose: &Pose, name: &str) -> bool {
    match pose {
        Pose::Learnt { held: Held::Parts { parts }, .. } => parts.iter().any(|p| plain_name(&p.parameter) == name),
        _ => crate::locomotion::is_pose_parameter(name),
    }
}

impl Engine {
    /// What to feel, for the flows as they are now, each once.
    pub fn feels(&self, flows: &[Flow], now: i64) -> Vec<Feel> {
        let mut all: Vec<Feel> = Vec::new();
        for feel in self.on(flows, now).into_iter().flat_map(feels_of) {
            if !all.contains(&feel) {
                all.push(feel);
            }
        }
        all
    }

    /// Something came to be so: the flows it starts. A pose a flow put the avatar in goes on as what flows do goes on ([`Made`]).
    pub fn felt(&mut self, flows: &[Flow], felt: &Felt, now: i64) -> Vec<Run> {
        let wait = |f: &&Flow| f.start.feel().as_ref() == Some(&felt.feel);
        let cause = || Cause::Feels { feel: felt.feel.clone(), value: felt.value };
        let runs: Vec<Run> = self.on(flows, now).into_iter().filter(wait).map(|f| Run::new(f.id, now, Vec::new(), cause())).collect();
        match &felt.feel {
            Feel::Pose { pose } if !runs.is_empty() => self.after_any(|made| matches!(made, Made::Parameter(name) if told_by(pose, name)), runs, now),
            _ => runs,
        }
    }
}

#[cfg(test)]
#[path = "feels_tests.rs"]
mod tests;
