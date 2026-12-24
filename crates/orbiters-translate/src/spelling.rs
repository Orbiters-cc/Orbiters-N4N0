//! What a line says, from several readings of it: the two eyes', and look after look. A reading of a line on a sign is seldom the
//! same twice in every letter ("カラー8種" and "カラ一8種", "You can play" and "You caw play"), and before batch 1235 the headset's
//! reader asked for exactly that, of both eyes and of two looks: of the lines read well on five pictures from the owner's headset, one
//! in four was shown. Readings that agree in nearly all letters are one line here, and each letter is the one read surest most often.

/// A letter read and how sure (0..1).
pub type Letter = (char, f32);

/// What an older reading counts for beside a new one: a sign whose words changed says so in two or three reads.
const OLDER: f32 = 0.6;
/// The share of letters that may differ between two readings of one line.
const MAY_DIFFER: f32 = 0.2;
/// A letter only one of the readings has counts against its absence with this.
const ABSENT: f32 = 0.7;

fn katakana(c: char) -> bool {
    ('\u{30A1}'..='\u{30FA}').contains(&c) || c == 'ー'
}
fn kana(c: char) -> bool {
    katakana(c) || ('\u{3041}'..='\u{309F}').contains(&c)
}
fn ideograph(c: char) -> bool {
    ('\u{4E00}'..='\u{9FFF}').contains(&c) || c == '々'
}

/// The katakana a Chinese character (or a dash) is drawn like.
fn as_katakana(c: char) -> Option<char> {
    Some(match c {
        '一' | '-' | '－' | '—' | '–' | '―' | '‐' => 'ー',
        '力' => 'カ',
        '口' => 'ロ',
        '工' => 'エ',
        '二' => 'ニ',
        '夕' => 'タ',
        '卜' => 'ト',
        '八' => 'ハ',
        '子' | '千' => 'チ',
        _ => return None,
    })
}

/// A line with kana and a Chinese character Japanese does not have ("半自動ポーカ一桌", for 卓): some of its letters were surely misread
/// (of five such readings of the owner's pictures four were wrong elsewhere too). It waits for a clearer look.
pub fn not_a_language(text: &str) -> bool {
    text.chars().any(kana) && {
        let characters: String = text.chars().filter(|c| ideograph(*c) && *c != '々').collect();
        encoding_rs::SHIFT_JIS.encode(&characters).2
    }
}

/// Whether `text` is plainly a part of `whole`: at most four fifths of it, three letters or more, the same letters in a row.
pub fn piece_of(text: &str, whole: &str) -> bool {
    let bare = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).map(fold).collect::<String>();
    let (text, whole) = (bare(text), bare(whole));
    let long = text.chars().count();
    long >= 3 && 5 * long <= 4 * whole.chars().count() && whole.contains(&text)
}

/// Letters drawn alike are written as their neighbours ask: a "一" inside a katakana word is its long mark, a "力" its "カ"; the
/// Chinese form 对 on a line with kana is the Japanese 対. A translator given "ポ一カ一" has no word to translate.
pub fn tidy(letters: &mut [&mut char]) {
    let japanese = letters.iter().any(|c| kana(**c) || **c == '応');
    for i in 0..letters.len() {
        let c = *letters[i];
        let before = i.checked_sub(1).map(|j| *letters[j]);
        let after = letters.get(i + 1).map(|c| **c);
        if japanese && c == '对' {
            *letters[i] = '対';
            continue;
        }
        // "ワールド一覧" read as "ワールドー覧".
        if c == 'ー' && after == Some('覧') {
            *letters[i] = '一';
            continue;
        }
        let Some(k) = as_katakana(c) else { continue };
        let follows = before.is_some_and(katakana);
        // Whether what comes next can go on a katakana word: "カメラ二台" and "ボタン一つ" have a number there.
        let goes_on = after.is_none_or(|a| katakana(a) || as_katakana(a).is_some_and(|_| ideograph(a)) || !kana(a) && !ideograph(a));
        // (口コミ, "word of mouth", is written with the character.)
        let starts = k != 'ー' && !(c == '口' && after == Some('コ')) && !before.is_some_and(|b| ideograph(b) || kana(b)) && after.is_some_and(katakana);
        if follows && goes_on || starts {
            *letters[i] = k;
        }
    }
}

/// Letters that are the same for telling two readings apart: their width, their case, and what is drawn alike.
fn fold(c: char) -> char {
    let c = match c {
        '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
        _ => c,
    };
    if let Some(k) = as_katakana(c) {
        return k;
    }
    match c {
        '对' => '対',
        '、' | '，' | '､' => ',',
        '。' | '．' | '｡' => '.',
        '〜' | '～' => '~',
        '・' | '·' | '•' | '･' => '・',
        '「' | '『' | '｢' => '「',
        '」' | '』' | '｣' => '」',
        '’' | '‘' | '`' => '\'',
        '“' | '”' => '"',
        _ => c.to_lowercase().next().unwrap_or(c),
    }
}

/// One place in a line: what was read there (`None`: nothing) and how strongly, and whether a space follows.
#[derive(Clone, Debug)]
struct Place {
    read: Vec<(Option<char>, f32)>,
    space: f32,
    no_space: f32,
}

impl Place {
    fn new(c: Option<char>, p: f32) -> Self {
        Self { read: vec![(c, p)], space: 0.0, no_space: 0.0 }
    }
    fn add(&mut self, c: Option<char>, p: f32) {
        match self.read.iter_mut().find(|(o, _)| *o == c) {
            Some((_, w)) => *w += p,
            None => self.read.push((c, p)),
        }
    }
    fn best(&self) -> (Option<char>, f32) {
        self.read.iter().copied().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or((None, 0.0))
    }
}

/// The joined readings of one line.
#[derive(Clone, Debug, Default)]
pub struct Spelling {
    places: Vec<Place>,
}

/// Letters without the spaces, each with whether a space follows it.
fn parts(letters: &[Letter]) -> Vec<(char, f32, bool)> {
    let mut out: Vec<(char, f32, bool)> = Vec::with_capacity(letters.len());
    for &(c, p) in letters {
        if c.is_whitespace() {
            if let Some(last) = out.last_mut() { last.2 = true; }
        } else {
            out.push((c, p, false));
        }
    }
    out
}

/// `text`'s letters, all as sure as `confidence`: for a reading that kept none of its own.
pub fn letters_of(text: &str, confidence: f32) -> Vec<Letter> {
    text.chars().map(|c| (c, confidence)).collect()
}

/// Which letter of `b` stands for which of `a`: the cheapest alignment, a letter drawn alike being the same one.
fn align(a: &[char], b: &[char]) -> Vec<(Option<usize>, Option<usize>)> {
    let (n, m) = (a.len(), b.len());
    let mut cost = vec![0u16; (n + 1) * (m + 1)];
    let at = |i: usize, j: usize| i * (m + 1) + j;
    for i in 0..=n { cost[at(i, 0)] = i as u16; }
    for j in 0..=m { cost[at(0, j)] = j as u16; }
    for i in 1..=n {
        for j in 1..=m {
            cost[at(i, j)] = (cost[at(i - 1, j - 1)] + u16::from(a[i - 1] != b[j - 1])).min(cost[at(i - 1, j)] + 1).min(cost[at(i, j - 1)] + 1);
        }
    }
    let (mut i, mut j) = (n, m);
    let mut out = Vec::with_capacity(n.max(m));
    while i > 0 || j > 0 {
        if i > 0 && j > 0 && cost[at(i, j)] == cost[at(i - 1, j - 1)] + u16::from(a[i - 1] != b[j - 1]) {
            (i, j) = (i - 1, j - 1);
            out.push((Some(i), Some(j)));
        } else if i > 0 && cost[at(i, j)] == cost[at(i - 1, j)] + 1 {
            i -= 1;
            out.push((Some(i), None));
        } else {
            j -= 1;
            out.push((None, Some(j)));
        }
    }
    out.reverse();
    out
}

/// The alignment of two readings when they are one line's: nearly all letters the same, and nothing that alone changes what it says
/// (a digit, a letter standing alone: "Gate A" and "Gate B").
fn one_line(a: &[(char, f32, bool)], b: &[(char, f32, bool)]) -> Option<Vec<(Option<usize>, Option<usize>)>> {
    let most = a.len().max(b.len());
    let may = (MAY_DIFFER * most as f32) as usize;
    // (Marks at its ends come and go.)
    if most == 0 || a.len().abs_diff(b.len()) > may + 2 { return None; }
    let folded = |v: &[(char, f32, bool)]| v.iter().map(|l| fold(l.0)).collect::<Vec<_>>();
    let (fa, fb) = (folded(a), folded(b));
    let pairs = align(&fa, &fb);
    let alone = |v: &[(char, f32, bool)], i: usize| v[i].0.is_alphanumeric() && (i == 0 || v[i - 1].2) && (i + 1 == v.len() || v[i].2);
    let mut differ = 0;
    for &(i, j) in &pairs {
        if let (Some(i), Some(j)) = (i, j) {
            if fa[i] == fb[j] { continue; }
            if a[i].0.is_numeric() && b[j].0.is_numeric() || alone(a, i) && alone(b, j) { return None; }
        } else if i.map_or_else(|| b[j.unwrap()].0, |i| a[i].0).is_ascii_digit() {
            return None;
        }
        // Marks come and go at a line's ends; letters do not.
        if i.map(|i| a[i].0).into_iter().chain(j.map(|j| b[j].0)).any(char::is_alphanumeric) { differ += 1; }
    }
    (differ <= may).then_some(pairs)
}

/// Whether two texts are readings of one line.
pub fn same_line(a: &str, b: &str) -> bool {
    a == b || one_line(&parts(&letters_of(a, 1.0)), &parts(&letters_of(b, 1.0))).is_some()
}

impl Spelling {
    pub fn new(letters: &[Letter]) -> Self {
        let mut s = Self::default();
        s.places = parts(letters).into_iter().map(|(c, p, space)| {
            let mut at = Place::new(Some(c), p);
            *if space { &mut at.space } else { &mut at.no_space } += 1.0;
            at
        }).collect();
        s
    }

    fn spelled(&self) -> Vec<(usize, char, f32, bool)> {
        self.places.iter().enumerate().filter_map(|(i, p)| {
            let (c, w) = p.best();
            let all: f32 = p.read.iter().map(|r| r.1).sum();
            // (A space one reading missed is one: letters are not read apart where they stand together.)
            c.map(|c| (i, c, w / all.max(1e-3), p.space > 0.0 && 2.0 * p.space >= p.no_space))
        }).collect()
    }

    /// Joins another reading of the same line. `false`, and nothing changed, when it is another line's.
    pub fn join(&mut self, letters: &[Letter]) -> bool {
        self.join_as(letters, OLDER)
    }

    /// [`Spelling::join`] for the other eye's reading of the same moment, which counts as much.
    pub fn join_eye(&mut self, letters: &[Letter]) -> bool {
        self.join_as(letters, 1.0)
    }

    fn join_as(&mut self, letters: &[Letter], older: f32) -> bool {
        let now = self.spelled();
        let mine: Vec<_> = now.iter().map(|l| (l.1, l.2, l.3)).collect();
        let theirs = parts(letters);
        let Some(pairs) = one_line(&mine, &theirs) else { return false };
        for p in &mut self.places {
            for r in &mut p.read { r.1 *= older; }
            p.space *= older;
            p.no_space *= older;
        }
        let held = |p: &Place| p.read.iter().map(|r| r.1).sum::<f32>();
        let usual = self.places.iter().map(held).fold(0.0, f32::max);
        // From the end, so that a place put in leaves those before it where they were.
        let mut next = self.places.len();
        for (i, j) in pairs.into_iter().rev() {
            match (i.map(|i| now[i].0), j.map(|j| theirs[j])) {
                (Some(at), Some((c, p, space))) => {
                    self.places[at].add(Some(c), p);
                    *if space { &mut self.places[at].space } else { &mut self.places[at].no_space } += 1.0;
                    next = at;
                }
                (Some(at), None) => {
                    self.places[at].add(None, ABSENT);
                    next = at;
                }
                (None, Some((c, p, space))) => {
                    let mut new = Place::new(Some(c), p);
                    new.add(None, ABSENT * usual);
                    if space { new.space = 1.0; }
                    self.places.insert(next, new);
                }
                (None, None) => {}
            }
        }
        true
    }

    /// Whether two readings of the same moment ([`Spelling::join_eye`]) have every letter alike, and this sure between them.
    pub fn surely(&self, sure: f32) -> bool {
        self.places.iter().all(|p| p.read.len() == 1 && p.read[0].1 >= 2.0 * sure)
    }

    /// The line as its readings have it together.
    pub fn text(&self) -> String {
        let mut out = String::new();
        for (_, c, _, space) in self.spelled() {
            out.push(c);
            if space { out.push(' '); }
        }
        out.truncate(out.trim_end().len());
        out
    }

    /// Its letters, each with the share of the readings that have it so.
    pub fn letters(&self) -> Vec<Letter> {
        let mut out = Vec::new();
        for (_, c, p, space) in self.spelled() {
            out.push((c, p));
            if space { out.push((' ', p)); }
        }
        if out.last().is_some_and(|l: &Letter| l.0 == ' ') { out.pop(); }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tidied(s: &str) -> String {
        let mut letters: Vec<char> = s.chars().collect();
        tidy(&mut letters.iter_mut().collect::<Vec<_>>());
        letters.into_iter().collect()
    }

    #[test]
    fn a_kana_line_with_a_character_japanese_lacks_was_misread() {
        for misread in ["半自動ポーカ一桌", "·5楼刀八手型义力ご構成されています。"] { assert!(not_a_language(misread), "{misread}"); }
        for fine in ["半自動ポーカー卓", "背中のDJブースは手元に移動可能。", "佐々木さん", "中文桌子", "Exit", "·カラー８種"] { assert!(!not_a_language(fine), "{fine}"); }
    }

    #[test]
    fn letters_drawn_alike_are_written_as_their_word_asks() {
        for (read, meant) in [
            ("力ラ一8種", "カラー8種"), ("カラ-8種", "カラー8種"), ("ポ一子ON/OFF可能", "ポーチON/OFF可能"), ("Humanoid形式对応", "Humanoid形式対応"),
            ("ワールドー覧から", "ワールド一覧から"), ("工ネルギー", "エネルギー"), ("メ二ュー", "メニュー"),
        ] {
            assert_eq!(tidied(read), meant);
        }
        // What is meant as written stays.
        for s in ["カメラ二台", "ボタン一つ", "人口", "入口と出口", "协力对象", "電力", "一覧", "Semi-Auto", "7月10日-8月", "子供", "カメラ一覧", "女の子", "口コミ"] {
            assert_eq!(tidied(s), s);
        }
    }

    #[test]
    fn readings_that_differ_in_a_letter_or_two_are_one_line() {
        for (a, b) in [
            ("ディーラー不要、クエスト対志", "ディーラー不要、クエスト対応"), ("사진촬영환영", "사진 촬영 환영"), ("Fanatail Teaf's Shop", "Fanatail Taf's Shop"),
            ("半自動ポーカー卓", "半自動ポ一カ一卓"), ("Выход за углом", "ВЫхОд зА уГлОМ"), ("自由！）", "自由!)"), ("·Quest対応", "Quest対"),
        ] {
            assert!(same_line(a, b), "{a} / {b}");
        }
        // What alone changes what a line says is another line.
        for (a, b) in [("Exit 1", "Exit 2"), ("Gate A", "Gate B"), ("3/8 players", "4/8 players"), ("Pens", "Pans"), ("09", "0"), ("Open", "Closed"), ("出口", "入口"), ("Room 12", "Room 1")] {
            assert!(!same_line(a, b), "{a} / {b}");
        }
    }

    #[test]
    fn each_letter_is_the_one_read_surest_most_often() {
        let read = |s: &str, unsure: &[usize]| s.chars().enumerate().map(|(i, c)| (c, if unsure.contains(&i) { 0.4 } else { 0.98 })).collect::<Vec<_>>();
        let mut s = Spelling::new(&read("You caw play Texas", &[6]));
        assert!(s.join_eye(&read("You can play Teas", &[14])));
        assert_eq!(s.text(), "You can play Texas");
        // A space one eye missed is kept.
        let mut s = Spelling::new(&read("사진촬영환영", &[]));
        assert!(s.join_eye(&read("사진 촬영 환영", &[])));
        assert_eq!(s.text(), "사진 촬영 환영");
        // Another line's words change nothing.
        assert!(!s.join(&read("거울은 왼쪽 방에", &[])));
        assert_eq!(s.text(), "사진 촬영 환영");
    }

    #[test]
    fn words_that_changed_are_said_after_two_reads() {
        let mut s = Spelling::new(&letters_of("The door is opened", 0.95));
        for _ in 0..6 { assert!(s.join(&letters_of("The door is opened", 0.95))); }
        for _ in 0..2 { assert!(s.join(&letters_of("The door is openly", 0.95))); }
        assert_eq!(s.text(), "The door is openly");
    }
}
