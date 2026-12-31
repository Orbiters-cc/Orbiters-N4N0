//! What shows through a card: how what is behind it looks, blurred, and how bright that can get. The words' colours are chosen on that ground
//! ([`crate::notify_card::Dress`]), so that they are read over a white page as over a dark one.
//!
//! Windows does the drawing (`blur`): a gaussian blur, then each channel through one curve that takes black to the glass's dark and white to
//! its brightest, then the colours' strength, and the surface's own colour over it. The same sums are here, and the tests hold the words
//! to 4.5:1 over every colour there is.

use egui::Color32;
use orbiters_ui::glass::{Material, Tuning};
use orbiters_ui::look::{self, Tokens};
use orbiters_ui::looks::Fill;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tone {
    /// The blur, a gaussian's sigma in points.
    pub sigma: f32,
    /// What black and what white behind it become.
    pub low: f32,
    pub high: f32,
    pub power: f32,
    /// How strong its colours are; 1: as the curve leaves them.
    pub saturation: f32,
    /// The surface's own colour over that, and how much of it.
    pub tint: Color32,
    pub share: f32,
}

/// The curve takes most of the colours' distance from grey with their light: this gives it back.
const STRENGTH: f32 = 2.0;

impl Tone {
    /// What a card of `fill` shows, as the person set their glass; none for one nothing shines through.
    pub fn of(fill: Fill, t: Tuning, tokens: &Tokens) -> Option<Self> {
        let m = Material::PANEL;
        // (As the pages' panels take these settings: `glass::Tuning::on`.)
        let share = if t.tint <= 1.0 { m.tint * t.tint.max(0.0) } else { m.tint + (0.7 - m.tint) * (t.tint - 1.0).min(1.0) };
        let (tint, share) = match fill {
            Fill::Plain => return None,
            Fill::Glass | Fill::Translucent => (tokens.ink_800, share),
            // The pages' dark wash: less of it comes through.
            Fill::Transparent => (tokens.ink_950, 0.5 + share * 0.5),
        };
        Some(Self {
            sigma: m.blur * t.blur.max(0.1),
            low: m.low,
            high: f32::from(m.brightest) / 255.0,
            power: m.slope,
            saturation: (m.saturation * STRENGTH * t.colour.max(0.0)).min(2.0),
            tint,
            share,
        })
    }

    /// What `behind` (0 to 1) is on the card.
    pub fn seen(&self, behind: [f32; 3]) -> [f32; 3] {
        let curved = behind.map(|x| (self.low + (self.high - self.low) * x.clamp(0.0, 1.0).powf(self.power)).clamp(0.0, 1.0));
        let light = 0.213 * curved[0] + 0.715 * curved[1] + 0.072 * curved[2];
        let own = [self.tint.r(), self.tint.g(), self.tint.b()].map(|c| f32::from(c) / 255.0);
        std::array::from_fn(|c| {
            let strong = (light + (curved[c] - light) * self.saturation).clamp(0.0, 1.0);
            strong + (own[c] - strong) * self.share
        })
    }

    fn color(&self, behind: [f32; 3]) -> Color32 {
        // (Rounded up: the ground is never taken for darker than it is.)
        let [r, g, b] = self.seen(behind).map(|x| (x * 255.0).ceil().min(255.0) as u8);
        Color32::from_rgb(r, g, b)
    }

    /// The brightest it gets, whatever is behind.
    pub fn brightest(&self) -> Color32 {
        const STEPS: usize = 8;
        let at = |i: usize| i as f32 / STEPS as f32;
        let all = (0..=STEPS).flat_map(|r| (0..=STEPS).flat_map(move |g| (0..=STEPS).map(move |b| [at(r), at(g), at(b)])));
        all.map(|x| self.color(x)).max_by(|a, b| look::luminance(*a).total_cmp(&look::luminance(*b))).unwrap_or(Color32::BLACK)
    }

    /// `tokens` for words on it.
    pub fn words(&self, tokens: Tokens) -> Tokens {
        let ground = self.brightest();
        let read = |c: Color32| look::lightened(c, ground, look::AA);
        Tokens { fg: read(tokens.fg), fg_2: read(tokens.fg_2), fg_3: read(tokens.fg_3), ..tokens }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_ui::look::{Look, Tint};

    fn all_tunings() -> Vec<Tuning> {
        let mut out = vec![];
        for tint in [0.0, 1.0, 2.0] {
            for colour in [0.0, 1.0, 2.0] {
                out.push(Tuning { tint, colour, ..Tuning::USUAL });
            }
        }
        out
    }

    /// Over every colour there is, in every tint and however the glass is set, the words are read at 4.5:1.
    #[test]
    fn words_are_read_over_whatever_is_behind() {
        for tint in [Tint::Zinc, Tint::Graphite, Tint::Slate, Tint::Moss, Tint::Stone, Tint::Plum, Tint::Black] {
            let tokens = Tokens::of(&Look { tint, accent: Tokens::ORBITERS.accent });
            for fill in [Fill::Glass, Fill::Translucent, Fill::Transparent] {
                for t in all_tunings() {
                    let tone = Tone::of(fill, t, &tokens).unwrap();
                    let words = tone.words(tokens);
                    // (Steps the choice of the ground did not look at.)
                    for i in 0..13 * 13 * 13 {
                        let x = [i % 13, i / 13 % 13, i / 169].map(|v| v as f32 / 12.0);
                        let ground = tone.color(x);
                        for (name, c) in [("fg", words.fg), ("fg_2", words.fg_2)] {
                            let read = look::contrast(c, ground);
                            assert!(read >= 4.45, "{tint:?} {fill:?} {t:?}: {name} {read:.2} over {x:?}");
                        }
                    }
                }
            }
        }
    }

    /// A white page and a black one stay apart under it, and red stays red: it is what is behind that is seen, not one dark plate.
    #[test]
    fn what_is_behind_is_still_told_apart() {
        let tone = Tone::of(Fill::Glass, Tuning::USUAL, &Tokens::ORBITERS).unwrap();
        let (white, black, red) = (tone.seen([1.0; 3]), tone.seen([0.0; 3]), tone.seen([1.0, 0.0, 0.0]));
        assert!(white[1] - black[1] > 0.08, "{white:?} {black:?}");
        assert!(red[0] - red[1] > 0.12, "{red:?}");
        assert_eq!(Tone::of(Fill::Plain, Tuning::USUAL, &Tokens::ORBITERS), None);
    }

    /// The person's settings reach it: more blur, more of the surface's own colour, no colours.
    #[test]
    fn it_follows_the_persons_glass() {
        let of = |t| Tone::of(Fill::Glass, t, &Tokens::ORBITERS).unwrap();
        assert!(of(Tuning { blur: 2.0, ..Tuning::USUAL }).sigma > of(Tuning::USUAL).sigma * 1.9);
        assert!(of(Tuning { tint: 2.0, ..Tuning::USUAL }).share > 0.6);
        let grey = of(Tuning { colour: 0.0, tint: 0.0, ..Tuning::USUAL }).seen([1.0, 0.0, 0.0]);
        assert!((grey[0] - grey[1]).abs() < 1e-4, "{grey:?}");
    }
}
