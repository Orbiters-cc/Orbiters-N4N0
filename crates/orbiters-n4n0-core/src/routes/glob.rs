//! An address with `*` for anything, slashes included.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Glob {
    /// What is between its `*`s: one part, no `*`.
    parts: Vec<String>,
}

impl Glob {
    pub fn new(text: &str) -> Glob {
        Glob { parts: text.split('*').map(str::to_string).collect() }
    }

    /// Whether `text` is one, and what each `*` stood for (the shortest for all but the last).
    pub fn takes<'a>(&self, text: &'a str) -> Option<Vec<&'a str>> {
        let [first, rest @ ..] = self.parts.as_slice() else { return None };
        let mut left = text.strip_prefix(first.as_str())?;
        let [middle @ .., last] = rest else { return left.is_empty().then(Vec::new) };
        let mut out = Vec::with_capacity(rest.len());
        for part in middle {
            let at = left.find(part.as_str())?;
            out.push(&left[..at]);
            left = &left[at + part.len()..];
        }
        out.push(left.strip_suffix(last.as_str())?);
        Some(out)
    }

    /// Whether an address can be one of both.
    pub fn meets(&self, other: &Glob) -> bool {
        // Every character of either, `None` for a `*`.
        let all = |g: &Glob| -> Vec<Option<char>> {
            let mut out = Vec::new();
            for (n, part) in g.parts.iter().enumerate() {
                if n > 0 {
                    out.push(None);
                }
                out.extend(part.chars().map(Some));
            }
            out
        };
        let (a, b) = (all(self), all(other));
        // `ends[j]`: whether what is left of `a` from `i` and of `b` from `j` have a text in common.
        let mut ends = vec![false; b.len() + 1];
        for i in (0..=a.len()).rev() {
            let below = std::mem::replace(&mut ends, vec![false; b.len() + 1]);
            for j in (0..=b.len()).rev() {
                ends[j] = match (a.get(i), b.get(j)) {
                    (None, None) => true,
                    (Some(None), _) if below[j] => true,
                    (_, Some(None)) if ends[j + 1] => true,
                    (Some(None), Some(_)) => ends[j + 1],
                    (Some(Some(_)), Some(None)) => below[j],
                    (Some(Some(x)), Some(Some(y))) => x == y && below[j + 1],
                    _ => false,
                };
            }
        }
        ends[0]
    }
}
