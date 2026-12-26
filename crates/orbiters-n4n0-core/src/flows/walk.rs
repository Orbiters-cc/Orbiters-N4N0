//! Steps that hold others (the sixth kind of flow, batch 1239), and how a run goes through them: a repeat ([`Step::Loop`]), "only if"
//! among the steps ([`Step::If`]) and what leaves a repeat ([`Step::Stop`]).
//!
//! A repeat cannot run away: no round begins in the second another began, one that waits for something has a longest time that the
//! person sees, and between two rounds the run is laid down as one that waits is, so that turning the flow off or Stop ends it there.
//!
//! Steps are numbered as they are read, from the top, one that holds others before those: a flow without any has its steps numbered as
//! they always were.

use super::{groups, held, plain, Check, Flow, Moment, Person, Step, Went, Why, Wrong, CHECKS_MOST};
use orbiters_i18n::{tr, tr_n};
use serde::{Deserialize, Serialize};

/// The most rounds of a repeat that counts, the longest one that waits for something goes on (minutes), and how long unless said
/// otherwise.
pub const TIMES_MOST: u16 = 999;
pub const MINUTES_MOST: u16 = 24 * 60;
pub const MINUTES: u16 = 30;
/// The most steps of a flow with any of these, all together, and how deep they stand in each other.
pub const ALL_MOST: usize = 60;
pub const DEEP_MOST: usize = 5;
/// No round begins sooner after the one before began (seconds).
const ROUND_S: i64 = 1;

/// How long a repeat goes on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "how", rename_all = "snake_case")]
pub enum How {
    Times { times: u16 },
    /// Until its checks hold, looked at before each round; `minutes`: no longer than that, whatever they say.
    Until { checks: Vec<Check>, minutes: u16 },
    /// As long as they hold.
    While { checks: Vec<Check>, minutes: u16 },
}

impl How {
    pub fn checks(&self) -> &[Check] {
        match self {
            How::Times { .. } => &[],
            How::Until { checks, .. } | How::While { checks, .. } => checks,
        }
    }
}

/// `checks` in words, as they stand in a sentence: "my status is Join me and Kira is here".
pub fn checks_said(checks: &[Check]) -> String {
    super::joined(checks).map_or_else(|| "…".into(), |c| plain(&c))
}

/// `steps` in words: "take a picture, then wait 10 s".
fn steps_said(steps: &[Step]) -> String {
    super::steps_say(steps).map_or_else(|| "…".into(), |s| plain(&s))
}

pub(super) fn loop_says(how: &How, steps: &[Step]) -> String {
    let what = steps_said(steps);
    match how {
        How::Times { times } => orbiters_i18n::fill(tr_n("repeat {count} time ({steps})", "repeat {count} times ({steps})", u64::from(*times)).as_str(), &[("steps", &what)]),
        How::Until { checks, .. } => tr!("repeat until {checks} ({steps})", checks = checks_said(checks), steps = what),
        How::While { checks, .. } => tr!("repeat while {checks} ({steps})", checks = checks_said(checks), steps = what),
    }
}

pub(super) fn if_says(only_if: &[Check], steps: &[Step], otherwise: &[Step]) -> String {
    let (checks, then) = (checks_said(only_if), steps_said(steps));
    if otherwise.is_empty() {
        tr!("if {checks} ({steps})", checks = checks, steps = then)
    } else {
        tr!("if {checks} ({steps}), otherwise ({other})", checks = checks, steps = then, other = steps_said(otherwise))
    }
}

impl Step {
    /// The lists of steps it holds: what it does, and what it does otherwise.
    pub fn held(&self) -> [&[Step]; 2] {
        match self {
            Step::Loop { steps, .. } | Step::Group { steps, .. } => [steps, &[]],
            Step::If { steps, otherwise, .. } => [steps, otherwise],
            _ => [&[], &[]],
        }
    }

    pub fn held_mut(&mut self) -> [Option<&mut Vec<Step>>; 2] {
        match self {
            Step::Loop { steps, .. } | Step::Group { steps, .. } => [Some(steps), None],
            Step::If { steps, otherwise, .. } => [Some(steps), Some(otherwise)],
            _ => [None, None],
        }
    }

    /// The checks it looks at.
    pub fn looks_at(&self) -> &[Check] {
        match self {
            Step::Until { check, .. } => std::slice::from_ref(&**check),
            Step::Loop { how, .. } => how.checks(),
            Step::If { only_if, .. } => only_if,
            _ => &[],
        }
    }

    /// It and all it holds.
    fn size(&self) -> usize {
        1 + self.held().iter().map(|l| sizes(l)).sum::<usize>()
    }
}

fn sizes(steps: &[Step]) -> usize {
    steps.iter().map(Step::size).sum()
}

/// `steps` and all they hold, in the order they are numbered.
pub fn all(steps: &[Step]) -> Vec<&Step> {
    let mut out = Vec::new();
    for s in steps {
        out.push(s);
        s.held().iter().for_each(|l| out.extend(all(l)));
    }
    out
}

/// [`all`] with the list each stands in: its number, the list and its place there.
pub fn placed(steps: &[Step]) -> Vec<(usize, &[Step], usize)> {
    fn each<'a>(list: &'a [Step], out: &mut Vec<(usize, &'a [Step], usize)>) {
        for (at, s) in list.iter().enumerate() {
            out.push((out.len(), list, at));
            s.held().iter().for_each(|l| each(l, out));
        }
    }
    let mut out = Vec::new();
    each(steps, &mut out);
    out
}

/// How often a step of `steps` may come at most, by its number: rounds that are counted, and how long rounds that are not go on
/// (minutes; 0: all are counted).
pub fn how_often(steps: &[Step]) -> Vec<(u32, u16)> {
    fn each(steps: &[Step], often: (u32, u16), out: &mut Vec<(u32, u16)>) {
        for s in steps {
            out.push(often);
            let inner = match s {
                Step::Loop { how: How::Times { times }, .. } => (often.0.saturating_mul(u32::from(*times)), often.1),
                Step::Loop { how: How::Until { minutes, .. } | How::While { minutes, .. }, .. } => (often.0, often.1.max(*minutes)),
                _ => often,
            };
            s.held().iter().for_each(|l| each(l, inner, out));
        }
    }
    let mut out = Vec::new();
    each(steps, (1, 0), &mut out);
    out
}

/// Whether `flow` holds steps only a program of the sixth kind runs.
pub(super) fn holds_steps(flow: &Flow) -> bool {
    let most = super::STEPS_MOST;
    flow.steps.len() > most || flow.otherwise.len() > most || flow.all_steps().any(|s| matches!(s, Step::Loop { .. } | Step::If { .. } | Step::Group { .. } | Step::Stop))
}

/// Whether anything of `flow` is only for a program of the sixth kind: its start, its steps, or how its last run went. (What is new in
/// a flow as a start, a check or a step of its own needs no kind of its own: a program that does not know it cannot read the flow, and
/// keeps it as a newer one's. A new field on one that is there already does need one, or it would be passed over.)
pub(super) fn uses(flow: &Flow) -> bool {
    holds_steps(flow) || matches!(flow.start, super::Start::Into { .. }) || matches!(&flow.last, Some(l) if matches!(l.went, Went::TimeUp { .. } | Went::Stopped { .. }))
}

impl Flow {
    /// Whether it repeats anything.
    pub fn repeats(&self) -> bool {
        self.all_steps().any(|s| matches!(s, Step::Loop { .. }))
    }

    /// Whether `checks` hold now, and for whom of `people`.
    pub fn holds(checks: &[Check], people: &[Person], m: &Moment) -> Result<Vec<Person>, Why> {
        let mut people = people.to_vec();
        let mut unknown = None;
        for group in groups(checks) {
            match held(&group, &mut people, m) {
                Ok(()) => {}
                Err(why) if why.unknown() => drop(unknown.get_or_insert(why)),
                Err(why) => return Err(why),
            }
        }
        unknown.map_or(Ok(people), Err)
    }
}

/// Whether `steps`, one list of a flow's, may be kept as they are, as far as they hold others.
pub(super) fn valid(steps: &[Step], looped: bool, deep: usize) -> Result<(), Wrong> {
    for s in steps {
        if deep >= DEEP_MOST && s.held_any() {
            return Err(tr("That is too many blocks inside each other"));
        }
        if s.looks_at().len() > CHECKS_MOST {
            return Err(tr("A flow holds 8 of each at most"));
        }
        match s {
            Step::Stop if !looped => return Err(tr("“Stop repeating” goes inside a repeat")),
            Step::Loop { how, .. } if !matches!(how, How::Times { .. }) && how.checks().is_empty() => return Err(tr("Choose a check")),
            Step::If { only_if, .. } if only_if.is_empty() => return Err(tr("Choose a check")),
            Step::Loop { how: How::Times { times }, .. } if *times == 0 || *times > TIMES_MOST => return Err(tr("Choose from 1 to 999 times")),
            Step::Loop { how: How::Until { minutes, .. } | How::While { minutes, .. }, .. } if *minutes == 0 || *minutes > MINUTES_MOST => return Err(tr("Choose from 1 minute to 24 hours")),
            Step::Loop { steps, .. } if steps.is_empty() => return Err(tr("Put a block inside the repeat")),
            Step::If { steps, .. } if steps.is_empty() => return Err(tr("Put a block inside “Only if”")),
            Step::Group { steps, .. } if steps.is_empty() => return Err(tr("One of your own blocks holds nothing")),
            Step::Group { id, steps, .. } if super::mine::holds(steps, id) => return Err(tr("It cannot hold itself")),
            _ => {}
        }
        for list in s.held() {
            valid(list, looped || matches!(s, Step::Loop { .. }), deep + 1)?;
        }
    }
    Ok(())
}

impl Step {
    fn held_any(&self) -> bool {
        matches!(self, Step::Loop { .. } | Step::If { .. } | Step::Group { .. })
    }
}

/// Where a run is: the list it goes through, and those that hold it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Walk {
    levels: Vec<Level>,
    /// The last repeat that went on for as long as it may: the minutes, and what had not come.
    pub over: Option<(u16, Option<Why>)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Level {
    /// The second list of the step that holds it: what it does otherwise.
    other: bool,
    /// The step of the list that comes next.
    at: usize,
    /// Of a repeat's: the round, 0 before the first; when it began, and when the first did (Unix seconds).
    round: u32,
    turned: i64,
    began: i64,
    /// Of an "only if": whom the run was about before its checks left some out.
    people: Option<Vec<Person>>,
}

impl Level {
    fn new(other: bool, at: usize, now: i64) -> Self {
        Level { other, at, round: 0, turned: now, began: now, people: None }
    }
}

/// What comes next of a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next<'a> {
    /// `list[at]`, the step numbered `n`. [`Walk::done`] once it is.
    Do { n: usize, list: &'a [Step], at: usize },
    /// Nothing until then (Unix seconds).
    Rest { until: i64 },
    End,
}

impl Default for Walk {
    fn default() -> Self {
        Walk { levels: vec![Level::new(false, 0, 0)], over: None }
    }
}

impl Walk {
    /// What comes next in `steps`, always the same ones. `people`: whom the run is about now; `holds`: whether checks hold, and for whom.
    pub fn next<'a>(&mut self, steps: &'a [Step], people: &mut Vec<Person>, now: i64, mut holds: impl FnMut(&[Check], &[Person]) -> Result<Vec<Person>, Why>) -> Next<'a> {
        loop {
            let (list, holder, n) = self.stands(steps);
            let Some(level) = self.levels.last_mut() else { return Next::End };
            let Some(step) = list.get(level.at) else {
                // Its list is over: another round, or what follows the step that holds it.
                match holder {
                    None => return Next::End,
                    Some(Step::Loop { how, .. }) => {
                        // What cannot be known does not hold: one that goes on until then goes on, one while it does not.
                        let (goes, most, why) = match how {
                            How::Times { times } => (level.round < u32::from(*times), None, None),
                            How::Until { checks, minutes } => match holds(checks, people) {
                                Ok(_) => (false, None, None),
                                Err(why) => (true, Some(*minutes), Some(why)),
                            },
                            How::While { checks, minutes } => (holds(checks, people).is_ok(), Some(*minutes), None),
                        };
                        let over = most.filter(|m| goes && now >= level.began + i64::from(*m) * 60);
                        if !goes || over.is_some() {
                            self.over = over.map(|m| (m, why)).or(self.over.take());
                            self.leave(people);
                            continue;
                        }
                        if level.round > 0 && now < level.turned + ROUND_S {
                            return Next::Rest { until: level.turned + ROUND_S };
                        }
                        (level.at, level.round, level.turned) = (0, level.round + 1, now);
                    }
                    Some(_) => self.leave(people),
                }
                continue;
            };
            match step {
                // As after a round: whether there is a first one is asked there.
                Step::Loop { steps, .. } => self.levels.push(Level::new(false, steps.len(), now)),
                Step::If { only_if, otherwise, .. } => match holds(only_if, people) {
                    Ok(them) => {
                        let before = std::mem::replace(people, them);
                        self.levels.push(Level { people: Some(before), ..Level::new(false, 0, now) });
                    }
                    Err(why) if !why.unknown() && !otherwise.is_empty() => self.levels.push(Level::new(true, 0, now)),
                    Err(_) => level.at += 1,
                },
                Step::Group { .. } => self.levels.push(Level::new(false, 0, now)),
                Step::Stop => {
                    while let Some(Step::If { .. } | Step::Group { .. }) = self.stands(steps).1 {
                        self.up(people);
                    }
                    if self.levels.len() > 1 {
                        self.leave(people);
                    } else {
                        self.done();
                    }
                }
                _ => return Next::Do { n, list, at: level.at },
            }
        }
    }

    /// The step it stood at is done, or left out.
    pub fn done(&mut self) {
        if let Some(l) = self.levels.last_mut() {
            l.at += 1;
        }
    }

    /// The step it stands at, or stood at last: its number.
    pub fn number(&self, steps: &[Step]) -> usize {
        self.stands(steps).2
    }

    /// The step it stands at; none: its list is over, and what comes next is looked at then.
    pub fn step<'a>(&self, steps: &'a [Step]) -> Option<&'a Step> {
        self.levels.last().and_then(|l| self.stands(steps).0.get(l.at))
    }

    /// As if it had begun so many seconds earlier: for tests, that cannot wait for a repeat's longest time.
    #[doc(hidden)]
    pub fn older(&mut self, seconds: i64) {
        self.levels.iter_mut().for_each(|l| (l.began, l.turned) = (l.began - seconds, l.turned - seconds));
    }

    /// The repeats it is in, the outer ones first: the number of each and its round.
    pub fn rounds(&self, steps: &[Step]) -> Vec<(usize, u32)> {
        let (mut list, mut n) = (steps, 0);
        let mut out = Vec::new();
        for (level, inner) in self.levels.iter().zip(self.levels.iter().skip(1)) {
            n += sizes(&list[..level.at.min(list.len())]);
            let Some(step) = list.get(level.at) else { break };
            if matches!(step, Step::Loop { .. }) {
                out.push((n, inner.round));
            }
            let [first, second] = step.held();
            n += 1 + if inner.other { sizes(first) } else { 0 };
            list = if inner.other { second } else { first };
        }
        out
    }

    fn up(&mut self, people: &mut Vec<Person>) {
        if let Some(before) = self.levels.pop().and_then(|l| l.people) {
            *people = before;
        }
    }

    /// Out of the list it is in, past the step that holds it.
    fn leave(&mut self, people: &mut Vec<Person>) {
        self.up(people);
        self.done();
    }

    /// The list it goes through, the step that holds that, and the number of the step it stands at.
    fn stands<'a>(&self, steps: &'a [Step]) -> (&'a [Step], Option<&'a Step>, usize) {
        let (mut list, mut holder, mut n) = (steps, None, 0);
        for (i, level) in self.levels.iter().enumerate() {
            if i > 0 {
                let Some(step) = holder else { break };
                let [first, second]: [&'a [Step]; 2] = Step::held(step);
                n += 1 + if level.other { sizes(first) } else { 0 };
                list = if level.other { second } else { first };
            }
            n += sizes(&list[..level.at.min(list.len())]);
            if i + 1 < self.levels.len() {
                holder = list.get(level.at);
            }
        }
        (list, holder, n)
    }
}

#[cfg(test)]
#[path = "walk_tests.rs"]
mod tests;
