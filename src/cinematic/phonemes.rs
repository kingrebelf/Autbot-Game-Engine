//! Text to phonemes (rule-based English G2P with an exception dictionary, ARPAbet symbols with stress
//! digits on vowels), inherent phoneme durations, and phonemes to visemes with coarticulation.

use std::collections::BTreeMap;

/// The 15 visemes (Oculus / MPEG-4 style), in the order viseme weight arrays use.
pub const VISEMES: [&str; 15] = ["sil", "PP", "FF", "TH", "DD", "kk", "CH", "SS", "nn", "RR", "aa", "E", "ih", "oh", "ou"];

pub const VOWELS: &[&str] = &["AA", "AE", "AH", "AO", "AW", "AY", "EH", "ER", "EY", "IH", "IY", "OW", "OY", "UH", "UW"];

/// A phoneme symbol without its stress digit.
pub fn base(p: &str) -> &str {
    p.trim_end_matches(|c: char| c.is_ascii_digit())
}

pub fn is_vowel(p: &str) -> bool {
    VOWELS.contains(&base(p))
}

pub fn stress_of(p: &str) -> u8 {
    p.chars().last().and_then(|c| c.to_digit(10)).unwrap_or(0) as u8
}

pub fn is_voiced(p: &str) -> bool {
    let b = base(p);
    is_vowel(b) || ["B", "D", "G", "JH", "L", "M", "N", "NG", "R", "V", "W", "Y", "Z", "ZH", "DH"].contains(&b)
}

#[cfg_attr(not(test), allow(dead_code))]
/// How open the jaw is for a row of viseme weights (0 closed .. 1 wide open), for charts and simple rigs.
pub fn jaw(row: &[f32; 15]) -> f32 {
    const OPEN: [f32; 15] = [0.0, 0.0, 0.15, 0.3, 0.3, 0.4, 0.4, 0.25, 0.3, 0.4, 1.0, 0.7, 0.5, 0.8, 0.5];
    row.iter().zip(OPEN).map(|(w, o)| w * o).sum::<f32>().clamp(0.0, 1.0)
}

/// Index into `VISEMES` for a phoneme (pauses, breaths and laughs are `sil`).
pub fn viseme_of(p: &str) -> usize {
    match base(p) {
        "P" | "B" | "M" => 1,
        "F" | "V" => 2,
        "TH" | "DH" => 3,
        "T" | "D" => 4,
        "K" | "G" | "NG" | "HH" => 5,
        "CH" | "JH" | "SH" | "ZH" => 6,
        "S" | "Z" => 7,
        "N" | "L" => 8,
        "R" | "ER" => 9,
        "AA" | "AE" | "AH" | "AY" | "AW" => 10,
        "EH" | "EY" => 11,
        "IH" | "IY" | "Y" => 12,
        "AO" | "OW" | "OY" => 13,
        "UW" | "UH" | "W" => 14,
        "LAUGH" => 10,
        _ => 0,
    }
}

/// Inherent duration of a phoneme in seconds at a neutral pace, before stress and tempo.
pub fn inherent(p: &str) -> f32 {
    let ms = match base(p) {
        "AA" => 130.0,
        "AE" => 130.0,
        "AH" => 85.0,
        "AO" => 140.0,
        "AW" => 170.0,
        "AY" => 160.0,
        "EH" => 100.0,
        "ER" => 140.0,
        "EY" => 140.0,
        "IH" => 80.0,
        "IY" => 120.0,
        "OW" => 140.0,
        "OY" => 180.0,
        "UH" => 90.0,
        "UW" => 120.0,
        "B" => 65.0,
        "CH" => 110.0,
        "D" => 55.0,
        "DH" => 45.0,
        "F" => 95.0,
        "G" => 70.0,
        "HH" => 60.0,
        "JH" => 90.0,
        "K" => 80.0,
        "L" => 65.0,
        "M" => 70.0,
        "N" => 60.0,
        "NG" => 75.0,
        "P" => 85.0,
        "R" => 65.0,
        "S" => 105.0,
        "SH" => 110.0,
        "T" => 70.0,
        "TH" => 90.0,
        "V" => 60.0,
        "W" => 65.0,
        "Y" => 55.0,
        "Z" => 85.0,
        "ZH" => 90.0,
        _ => 80.0,
    };
    ms / 1000.0
}

/// Common words the letter rules get wrong (or that reduce in speech).
const DICT: &[(&str, &str)] = &[
    ("a", "AH0"), ("an", "AE1 N"), ("the", "DH AH0"), ("of", "AH1 V"), ("to", "T UW1"), ("and", "AE1 N D"), ("in", "IH1 N"),
    ("is", "IH1 Z"), ("it", "IH1 T"), ("you", "Y UW1"), ("that", "DH AE1 T"), ("he", "HH IY1"), ("was", "W AA1 Z"),
    ("for", "F AO1 R"), ("on", "AA1 N"), ("are", "AA1 R"), ("as", "AE1 Z"), ("with", "W IH1 DH"), ("his", "HH IH1 Z"),
    ("they", "DH EY1"), ("i", "AY1"), ("at", "AE1 T"), ("be", "B IY1"), ("this", "DH IH1 S"), ("have", "HH AE1 V"),
    ("from", "F R AH1 M"), ("or", "AO1 R"), ("one", "W AH1 N"), ("had", "HH AE1 D"), ("by", "B AY1"), ("word", "W ER1 D"),
    ("but", "B AH1 T"), ("not", "N AA1 T"), ("what", "W AH1 T"), ("all", "AO1 L"), ("were", "W ER1"), ("we", "W IY1"),
    ("when", "W EH1 N"), ("your", "Y AO1 R"), ("can", "K AE1 N"), ("said", "S EH1 D"), ("there", "DH EH1 R"),
    ("use", "Y UW1 Z"), ("each", "IY1 CH"), ("which", "W IH1 CH"), ("she", "SH IY1"), ("do", "D UW1"), ("how", "HH AW1"),
    ("their", "DH EH1 R"), ("if", "IH1 F"), ("will", "W IH1 L"), ("up", "AH1 P"), ("other", "AH1 DH ER0"),
    ("about", "AH0 B AW1 T"), ("out", "AW1 T"), ("many", "M EH1 N IY0"), ("then", "DH EH1 N"), ("them", "DH EH1 M"),
    ("these", "DH IY1 Z"), ("so", "S OW1"), ("some", "S AH1 M"), ("her", "HH ER1"), ("would", "W UH1 D"),
    ("make", "M EY1 K"), ("like", "L AY1 K"), ("him", "HH IH1 M"), ("into", "IH1 N T UW0"), ("time", "T AY1 M"),
    ("has", "HH AE1 Z"), ("look", "L UH1 K"), ("two", "T UW1"), ("more", "M AO1 R"), ("go", "G OW1"), ("see", "S IY1"),
    ("no", "N OW1"), ("way", "W EY1"), ("could", "K UH1 D"), ("people", "P IY1 P AH0 L"), ("my", "M AY1"),
    ("than", "DH AE1 N"), ("first", "F ER1 S T"), ("been", "B IH1 N"), ("who", "HH UW1"), ("its", "IH1 T S"),
    ("now", "N AW1"), ("find", "F AY1 N D"), ("long", "L AO1 NG"), ("down", "D AW1 N"), ("day", "D EY1"),
    ("did", "D IH1 D"), ("get", "G EH1 T"), ("come", "K AH1 M"), ("made", "M EY1 D"), ("may", "M EY1"),
    ("part", "P AA1 R T"), ("over", "OW1 V ER0"), ("new", "N UW1"), ("know", "N OW1"), ("water", "W AO1 T ER0"),
    ("give", "G IH1 V"), ("live", "L IH1 V"), ("love", "L AH1 V"), ("move", "M UW1 V"), ("done", "D AH1 N"),
    ("gone", "G AO1 N"), ("only", "OW1 N L IY0"), ("very", "V EH1 R IY0"), ("after", "AE1 F T ER0"),
    ("again", "AH0 G EH1 N"), ("any", "EH1 N IY0"), ("because", "B IH0 K AO1 Z"), ("before", "B IH0 F AO1 R"),
    ("being", "B IY1 IH0 NG"), ("does", "D AH1 Z"), ("don't", "D OW1 N T"), ("doesn't", "D AH1 Z AH0 N T"),
    ("can't", "K AE1 N T"), ("won't", "W OW1 N T"), ("i'm", "AY1 M"), ("it's", "IH1 T S"), ("you're", "Y UH1 R"),
    ("we're", "W IH1 R"), ("they're", "DH EH1 R"), ("that's", "DH AE1 T S"), ("what's", "W AH1 T S"), ("i'll", "AY1 L"),
    ("you'll", "Y UW1 L"), ("we'll", "W IY1 L"), ("i've", "AY1 V"), ("you've", "Y UW1 V"), ("isn't", "IH1 Z AH0 N T"),
    ("wasn't", "W AA1 Z AH0 N T"), ("didn't", "D IH1 D AH0 N T"), ("couldn't", "K UH1 D AH0 N T"), ("there's", "DH EH1 R Z"),
    ("let's", "L EH1 T S"), ("here", "HH IY1 R"), ("where", "W EH1 R"), ("why", "W AY1"), ("yes", "Y EH1 S"),
    ("yeah", "Y AE1"), ("okay", "OW2 K EY1"), ("oh", "OW1"), ("hello", "HH AH0 L OW1"), ("please", "P L IY1 Z"),
    ("thank", "TH AE1 NG K"), ("thanks", "TH AE1 NG K S"), ("sorry", "S AA1 R IY0"), ("should", "SH UH1 D"),
    ("shall", "SH AE1 L"), ("our", "AW1 ER0"), ("us", "AH1 S"), ("me", "M IY1"), ("old", "OW1 L D"),
    ("eye", "AY1"), ("eyes", "AY1 Z"), ("through", "TH R UW1"), ("though", "DH OW1"), ("thought", "TH AO1 T"),
    ("enough", "IH0 N AH1 F"), ("tough", "T AH1 F"), ("rough", "R AH1 F"), ("laugh", "L AE1 F"), ("night", "N AY1 T"),
    ("light", "L AY1 T"), ("right", "R AY1 T"), ("father", "F AA1 DH ER0"), ("mother", "M AH1 DH ER0"),
    ("brother", "B R AH1 DH ER0"), ("sister", "S IH1 S T ER0"), ("child", "CH AY1 L D"), ("children", "CH IH1 L D R AH0 N"),
    ("woman", "W UH1 M AH0 N"), ("women", "W IH1 M AH0 N"), ("friend", "F R EH1 N D"), ("house", "HH AW1 S"),
    ("home", "HH OW1 M"), ("world", "W ER1 L D"), ("work", "W ER1 K"), ("year", "Y IH1 R"), ("years", "Y IH1 R Z"),
    ("great", "G R EY1 T"), ("break", "B R EY1 K"), ("heart", "HH AA1 R T"), ("head", "HH EH1 D"), ("dead", "D EH1 D"),
    ("bread", "B R EH1 D"), ("ready", "R EH1 D IY0"), ("already", "AO0 L R EH1 D IY0"), ("weather", "W EH1 DH ER0"),
    ("whether", "W EH1 DH ER0"), ("together", "T AH0 G EH1 DH ER0"), ("never", "N EH1 V ER0"), ("ever", "EH1 V ER0"),
    ("every", "EH1 V R IY0"), ("everything", "EH1 V R IY0 TH IH2 NG"), ("nothing", "N AH1 TH IH0 NG"),
    ("something", "S AH1 M TH IH0 NG"), ("anything", "EH1 N IY0 TH IH2 NG"), ("someone", "S AH1 M W AH2 N"),
    ("anyone", "EH1 N IY0 W AH2 N"), ("once", "W AH1 N S"), ("busy", "B IH1 Z IY0"), ("build", "B IH1 L D"),
    ("talk", "T AO1 K"), ("walk", "W AO1 K"), ("half", "HH AE1 F"), ("listen", "L IH1 S AH0 N"), ("often", "AO1 F AH0 N"),
    ("answer", "AE1 N S ER0"), ("island", "AY1 L AH0 N D"), ("hour", "AW1 ER0"), ("honest", "AA1 N AH0 S T"),
    ("today", "T AH0 D EY1"), ("tomorrow", "T AH0 M AA1 R OW2"), ("tonight", "T AH0 N AY1 T"), ("again", "AH0 G EH1 N"),
    ("storm", "S T AO1 R M"), ("coming", "K AH1 M IH0 NG"), ("ruth", "R UW1 TH"), ("june", "JH UW1 N"),
    ("lighthouse", "L AY1 T HH AW2 S"), ("lamp", "L AE1 M P"), ("keep", "K IY1 P"), ("watch", "W AA1 CH"),
    ("sea", "S IY1"), ("boat", "B OW1 T"), ("boats", "B OW1 T S"), ("sure", "SH UH1 R"), ("course", "K AO1 R S"),
    ("forty", "F AO1 R T IY0"), ("four", "F AO1 R"), ("eight", "EY1 T"), ("nine", "N AY1 N"), ("ten", "T EH1 N"),
    ("zero", "Z IH1 R OW0"), ("three", "TH R IY1"), ("five", "F AY1 V"), ("six", "S IH1 K S"), ("seven", "S EH1 V AH0 N"),
    ("eleven", "IH0 L EH1 V AH0 N"), ("twelve", "T W EH1 L V"), ("twenty", "T W EH1 N T IY0"), ("thirty", "TH ER1 T IY0"),
    ("fifty", "F IH1 F T IY0"), ("hundred", "HH AH1 N D R AH0 D"), ("thousand", "TH AW1 Z AH0 N D"),
    ("put", "P UH1 T"), ("pull", "P UH1 L"), ("push", "P UH1 SH"), ("full", "F UH1 L"), ("good", "G UH1 D"),
    ("wood", "W UH1 D"), ("stood", "S T UH1 D"), ("blood", "B L AH1 D"), ("door", "D AO1 R"), ("floor", "F L AO1 R"),
    ("poor", "P UH1 R"), ("own", "OW1 N"), ("show", "SH OW1"), ("grown", "G R OW1 N"), ("know", "N OW1"),
    ("known", "N OW1 N"), ("cold", "K OW1 L D"), ("told", "T OW1 L D"), ("hold", "HH OW1 L D"), ("idea", "AY0 D IY1 AH0"),
    ("area", "EH1 R IY0 AH0"), ("music", "M Y UW1 Z IH0 K"), ("quiet", "K W AY1 AH0 T"), ("science", "S AY1 AH0 N S"),
    ("dinner", "D IH1 N ER0"), ("supper", "S AH1 P ER0"), ("tea", "T IY1"), ("kettle", "K EH1 T AH0 L"), ("warm", "W AO1 R M"),
    ("war", "W AO1 R"), ("want", "W AA1 N T"), ("wash", "W AA1 SH"), ("worry", "W ER1 IY0"), ("worse", "W ER1 S"),
    ("young", "Y AH1 NG"), ("touch", "T AH1 CH"), ("country", "K AH1 N T R IY0"), ("double", "D AH1 B AH0 L"),
    ("trouble", "T R AH1 B AH0 L"), ("money", "M AH1 N IY0"), ("honey", "HH AH1 N IY0"), ("key", "K IY1"),
    ("machine", "M AH0 SH IY1 N"), ("police", "P AH0 L IY1 S"), ("engine", "EH1 N JH AH0 N"), ("player", "P L EY1 ER0"),
    ("cutscene", "K AH1 T S IY2 N"), ("dear", "D IH1 R"), ("ear", "IH1 R"), ("hear", "HH IH1 R"), ("near", "N IH1 R"),
    ("fear", "F IH1 R"), ("clear", "K L IH1 R"), ("bear", "B EH1 R"), ("wear", "W EH1 R"), ("pear", "P EH1 R"),
    ("learn", "L ER1 N"), ("early", "ER1 L IY0"), ("earth", "ER1 TH"), ("heard", "HH ER1 D"), ("bird", "B ER1 D"),
    ("girl", "G ER1 L"), ("turn", "T ER1 N"), ("burn", "B ER1 N"),
];

thread_local! {
    static DICT_MAP: BTreeMap<&'static str, &'static str> = DICT.iter().copied().collect();
}

/// The dictionary entry for a word, if any.
pub fn dict_lookup(w: &str) -> Option<Vec<String>> {
    DICT_MAP.with(|d| d.get(w).map(|s| s.split_whitespace().map(String::from).collect()))
}

fn ones(n: u32) -> &'static str {
    ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen"][n as usize]
}

/// A number in words (0..9999), so it can be spoken.
pub fn number_words(n: u32) -> String {
    const TENS: [&str; 10] = ["", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];
    let small = |n: u32| -> String {
        if n < 20 {
            ones(n).to_string()
        } else if n.is_multiple_of(10) {
            TENS[(n / 10) as usize].to_string()
        } else {
            format!("{} {}", TENS[(n / 10) as usize], ones(n % 10))
        }
    };
    let n = n.min(9999);
    let mut parts = vec![];
    if n >= 1000 {
        parts.push(format!("{} thousand", ones(n / 1000)));
    }
    let r = n % 1000;
    if r >= 100 {
        parts.push(format!("{} hundred", ones(r / 100)));
    }
    if !r.is_multiple_of(100) || parts.is_empty() {
        parts.push(small(r % 100));
    }
    parts.join(" ")
}

fn vowel_ch(c: char) -> bool {
    matches!(c, 'a' | 'e' | 'i' | 'o' | 'u')
}

/// Letter-to-sound rules for one lower-case word (letters and apostrophes). Vowels get stress digits:
/// 1 on the first syllable (on the one before -tion/-sion/-ic endings), 0 elsewhere.
pub fn rules(word: &str) -> Vec<String> {
    let s: Vec<char> = word.chars().filter(|c| c.is_ascii_lowercase()).collect();
    let n = s.len();
    let mut out: Vec<String> = vec![];
    let at = |i: usize| -> char { if i < n { s[i] } else { '#' } };
    let rest = |i: usize| -> String { s[i.min(n)..].iter().collect() };
    let cons = |c: char| c.is_ascii_lowercase() && !vowel_ch(c);
    let front = |c: char| matches!(c, 'e' | 'i' | 'y');
    let has_other_vowel = |i: usize| s.iter().enumerate().any(|(j, c)| j != i && (vowel_ch(*c) || (*c == 'y' && j > 0 && j != i)));
    // a vowel, one consonant, then a final e (or e + s/d at the end): the vowel says its name
    let magic = |i: usize| -> bool {
        let c1 = at(i + 1);
        cons(c1) && c1 != 'w' && c1 != 'x' && at(i + 2) == 'e' && (i + 3 == n || (i + 4 == n && matches!(at(i + 3), 's' | 'd' | 'r')))
    };
    let mut i = 0;
    let push = |out: &mut Vec<String>, ps: &[&str]| out.extend(ps.iter().map(|p| p.to_string()));
    while i < n {
        let r = rest(i);
        let c = s[i];
        let prev = if i > 0 { s[i - 1] } else { '#' };
        macro_rules! take {
            ($len:expr, $($p:expr),*) => {{ push(&mut out, &[$($p),*]); i += $len; continue; }};
        }
        if r.starts_with("tion") {
            take!(4, "SH", "AH", "N");
        }
        if r.starts_with("sion") {
            if vowel_ch(prev) { take!(4, "ZH", "AH", "N") } else { take!(4, "SH", "AH", "N") }
        }
        if r.starts_with("ture") {
            take!(4, "CH", "ER");
        }
        if r.starts_with("eigh") {
            take!(4, "EY");
        }
        if r.starts_with("ough") || r.starts_with("augh") {
            take!(4, "AO");
        }
        if r.starts_with("igh") {
            take!(3, "AY");
        }
        if r.starts_with("tch") {
            take!(3, "CH");
        }
        if r.starts_with("sch") {
            take!(3, "S", "K");
        }
        if r.starts_with("dge") {
            i += 1;
            take!(2, "JH");
        }
        if r == "all" || (r.starts_with("all") && cons(at(i + 3))) {
            take!(3, "AO", "L");
        }
        if r.starts_with("ing") && i + 3 == n && i > 0 {
            take!(3, "IH", "NG");
        }
        if r == "le" && i > 0 && cons(prev) {
            take!(2, "AH", "L");
        }
        if r == "es" && i > 1 {
            if matches!(prev, 's' | 'z' | 'x') || matches!(&rest(i - 2)[..2], "ch" | "sh") || (prev == 'g' && !magic(i.saturating_sub(2))) {
                take!(2, "IH", "Z")
            } else if matches!(prev, 'p' | 'k' | 't' | 'f') {
                take!(2, "S")
            } else {
                take!(2, "Z")
            }
        }
        if r == "ed" && n > 3 {
            if matches!(prev, 't' | 'd') {
                take!(2, "IH", "D");
            } else if matches!(prev, 'p' | 'k' | 's' | 'f' | 'x') || (i > 1 && matches!(&rest(i - 2)[..2], "ch" | "sh")) {
                take!(2, "T");
            } else {
                take!(2, "D");
            }
        }
        if i + 1 < n {
            let two = &r[..2];
            match two {
                "ch" => take!(2, "CH"),
                "sh" => take!(2, "SH"),
                "ph" => take!(2, "F"),
                "th" => take!(2, "TH"),
                "wh" => take!(2, "W"),
                "ck" => take!(2, "K"),
                "ng" => take!(2, "NG"),
                "nk" => take!(2, "NG", "K"),
                "qu" => take!(2, "K", "W"),
                "gh" => {
                    if i == 0 { take!(2, "G") } else { i += 2; continue; }
                }
                "kn" if i == 0 => take!(2, "N"),
                "wr" if i == 0 => take!(2, "R"),
                "mb" if i + 2 == n => take!(2, "M"),
                "ee" => take!(2, "IY"),
                "ea" => take!(2, "IY"),
                "oo" => {
                    if at(i + 2) == 'k' { take!(2, "UH") } else if at(i + 2) == 'r' { take!(2, "AO") } else { take!(2, "UW") }
                }
                "ou" => take!(2, "AW"),
                "ow" => {
                    if i + 2 == n { take!(2, "OW") } else { take!(2, "AW") }
                }
                "ai" | "ay" => take!(2, "EY"),
                "oa" => take!(2, "OW"),
                "oi" | "oy" => take!(2, "OY"),
                "au" | "aw" => take!(2, "AO"),
                "ie" => {
                    if i + 2 == n && n <= 4 { take!(2, "AY") } else { take!(2, "IY") }
                }
                "ei" => take!(2, "IY"),
                "ey" if i + 2 == n => take!(2, "IY"),
                "ue" | "ew" | "ui" => take!(2, "UW"),
                "ar" if !vowel_ch(at(i + 2)) && at(i + 2) != 'r' => take!(2, "AA", "R"),
                "or" if !vowel_ch(at(i + 2)) && at(i + 2) != 'r' => take!(2, "AO", "R"),
                "er" | "ir" | "ur" if !vowel_ch(at(i + 2)) && at(i + 2) != 'r' && at(i + 2) != 'y' => take!(2, "ER"),
                _ => {}
            }
        }
        // double consonants sound once
        if cons(c) && c == prev {
            i += 1;
            continue;
        }
        match c {
            'a' => {
                if magic(i) {
                    take!(1, "EY")
                } else if i + 1 == n {
                    take!(1, "AH")
                } else if prev == 'w' {
                    take!(1, "AA")
                } else if r.starts_with("ll") || r.starts_with("lk") {
                    take!(1, "AO")
                } else {
                    take!(1, "AE")
                }
            }
            'e' => {
                if i + 1 == n && n > 2 && has_other_vowel(i) {
                    i += 1;
                    continue;
                } else if i + 1 == n || magic(i) {
                    take!(1, "IY")
                } else {
                    take!(1, "EH")
                }
            }
            'i' => {
                if magic(i) || r.starts_with("nd") || r.starts_with("ld") {
                    take!(1, "AY")
                } else if i + 1 == n {
                    take!(1, "IY")
                } else {
                    take!(1, "IH")
                }
            }
            'o' => {
                if magic(i) || i + 1 == n || r.starts_with("ld") || r.starts_with("st") && i + 3 == n {
                    take!(1, "OW")
                } else {
                    take!(1, "AA")
                }
            }
            'u' => {
                if magic(i) { take!(1, "UW") } else { take!(1, "AH") }
            }
            'y' => {
                if i == 0 {
                    take!(1, "Y")
                } else if i + 1 == n {
                    if has_other_vowel(i) { take!(1, "IY") } else { take!(1, "AY") }
                } else {
                    take!(1, "IH")
                }
            }
            'c' => {
                if front(at(i + 1)) { take!(1, "S") } else { take!(1, "K") }
            }
            'g' => {
                if front(at(i + 1)) { take!(1, "JH") } else { take!(1, "G") }
            }
            'x' => {
                if i == 0 { take!(1, "Z") } else { take!(1, "K", "S") }
            }
            's' => {
                if (i + 1 == n && i > 0 && is_voiced_letter(prev)) || (i > 0 && vowel_ch(prev) && vowel_ch(at(i + 1))) { take!(1, "Z") } else { take!(1, "S") }
            }
            'j' => take!(1, "JH"),
            'b' => take!(1, "B"),
            'd' => take!(1, "D"),
            'f' => take!(1, "F"),
            'h' => take!(1, "HH"),
            'k' => take!(1, "K"),
            'l' => take!(1, "L"),
            'm' => take!(1, "M"),
            'n' => take!(1, "N"),
            'p' => take!(1, "P"),
            'q' => take!(1, "K"),
            'r' => take!(1, "R"),
            't' => take!(1, "T"),
            'v' => take!(1, "V"),
            'w' => take!(1, "W"),
            'z' => take!(1, "Z"),
            _ => {
                i += 1;
            }
        }
    }
    // stress: the first syllable, or the one before -tion/-sion/-ic
    let vowel_idx: Vec<usize> = out.iter().enumerate().filter(|(_, p)| is_vowel(p)).map(|(i, _)| i).collect();
    let stressed = if vowel_idx.len() >= 2 && (word.ends_with("tion") || word.ends_with("sion") || word.ends_with("ic")) {
        vowel_idx[vowel_idx.len() - 2]
    } else {
        vowel_idx.first().copied().unwrap_or(usize::MAX)
    };
    for (k, p) in out.iter_mut().enumerate() {
        if is_vowel(p) {
            p.push(if k == stressed { '1' } else { '0' });
        }
    }
    out
}

fn is_voiced_letter(c: char) -> bool {
    vowel_ch(c) || matches!(c, 'b' | 'd' | 'g' | 'l' | 'm' | 'n' | 'r' | 'v' | 'w' | 'y' | 'z')
}

/// Phonemes of one word: the profile's pronunciations first, then the dictionary, then the rules.
pub fn word_phonemes(word: &str, pron: &BTreeMap<String, String>) -> Vec<String> {
    let w = normalize_word(word);
    if w.is_empty() {
        return vec![];
    }
    if let Some(p) = pron.get(&w) {
        return p.split_whitespace().map(|s| s.to_ascii_uppercase()).collect();
    }
    if let Some(p) = dict_lookup(&w) {
        return p;
    }
    if let Ok(n) = w.parse::<u32>() {
        return number_words(n).split(' ').flat_map(|x| word_phonemes(x, pron)).collect();
    }
    // a possessive or plural of a dictionary word
    if let Some(stem) = w.strip_suffix("'s").or_else(|| w.strip_suffix('s'))
        && stem.len() > 1
            && let Some(mut p) = dict_lookup(stem) {
                let last = p.last().map(|x| base(x).to_string()).unwrap_or_default();
                p.push(if ["P", "T", "K", "F", "TH"].contains(&last.as_str()) { "S".into() } else { "Z".into() });
                return p;
            }
    rules(&w)
}

/// Lower case, letters, digits and apostrophes only.
pub fn normalize_word(w: &str) -> String {
    w.chars().map(|c| if c == '\u{2019}' { '\'' } else { c.to_ascii_lowercase() }).filter(|c| c.is_ascii_alphanumeric() || *c == '\'').collect::<String>().trim_matches('\'').to_string()
}

/// A word of the text with the punctuation that follows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub word: String,
    /// The word as written, with its punctuation (for subtitles).
    pub display: String,
    /// The punctuation after the word: "", ",", ".", "?", "!", ";", ":", "...", "-"
    pub punct: String,
}

pub fn tokenize(text: &str) -> Vec<Token> {
    let mut out: Vec<Token> = vec![];
    for raw in text.split_whitespace() {
        let core: String = raw.chars().filter(|c| c.is_alphanumeric() || *c == '\'' || *c == '\u{2019}').collect();
        let tail: String = raw.chars().rev().take_while(|c| !c.is_alphanumeric()).collect::<Vec<_>>().into_iter().rev().collect();
        let punct = if tail.contains("...") || tail.contains('\u{2026}') {
            "..."
        } else if tail.contains('?') {
            "?"
        } else if tail.contains('!') {
            "!"
        } else if tail.contains('.') {
            "."
        } else if tail.contains(',') {
            ","
        } else if tail.contains(';') || tail.contains(':') {
            ";"
        } else if tail.contains('-') || tail.contains('\u{2014}') {
            "-"
        } else {
            ""
        };
        if core.is_empty() {
            // a lone dash or ellipsis belongs to the word before
            if let Some(l) = out.last_mut()
                && !punct.is_empty() {
                    l.punct = punct.into();
                    l.display.push(' ');
                    l.display.push_str(raw);
                }
            continue;
        }
        let shown: String = raw.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'').to_string();
        out.push(Token { word: shown, display: raw.to_string(), punct: punct.into() });
    }
    out
}

/// Seconds of pause after punctuation at a neutral pace.
pub fn pause_after(punct: &str) -> f32 {
    match punct {
        "," => 0.22,
        ";" => 0.3,
        "-" => 0.25,
        "." | "!" => 0.45,
        "?" => 0.45,
        "..." => 0.7,
        _ => 0.0,
    }
}

/// A phoneme placed in time.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PhTime {
    pub p: String,
    pub start: f32,
    pub end: f32,
    /// Word index, or -1 for pauses, breaths and laughs.
    pub word: i32,
    /// Pitch target in Hz at the middle of the phoneme (0 when unvoiced).
    pub f0: f32,
    /// Loudness 0..1.5.
    pub energy: f32,
}

/// Per-frame viseme weights with coarticulation: each phoneme's mouth shape rises before it and lingers after
/// it (anticipation), lip closures (PP) and lip-teeth contacts (FF) win over neighbours, and the curves are
/// smoothed. Rows sum to 1 (the rest goes to `sil`).
pub fn viseme_frames(phs: &[PhTime], duration: f32, fps: f32) -> Vec<[f32; 15]> {
    let n = (duration * fps).ceil().max(1.0) as usize + 1;
    let mut rows = vec![[0.0f32; 15]; n];
    for (f, row) in rows.iter_mut().enumerate() {
        let t = f as f32 / fps;
        let mut w = [0.0f32; 15];
        for (j, p) in phs.iter().enumerate() {
            let v = viseme_of(&p.p);
            if v == 0 {
                continue;
            }
            let half = (p.end - p.start) * 0.5;
            let c = p.start + half;
            // reach: into the neighbours by up to 60 ms (half of theirs)
            let nb = |k: Option<&PhTime>| k.map(|q| ((q.end - q.start) * 0.5).min(0.06)).unwrap_or(0.04);
            let reach = if t < c { nb(if j > 0 { phs.get(j - 1) } else { None }) } else { nb(phs.get(j + 1)) };
            let d = (t - c).abs();
            let hold = half * 0.55;
            let x = if d <= hold { 1.0 } else { 1.0 - ((d - hold) / (half - hold + reach).max(1e-3)).clamp(0.0, 1.0) };
            let x = x * x * (3.0 - 2.0 * x);
            let strength = if p.p == "LAUGH" { 0.6 } else if is_vowel(&p.p) { p.energy.clamp(0.4, 1.0) } else { 0.9 };
            w[v] = w[v].max(x * strength);
        }
        // closures win: the lips cannot be closed and open at once
        let close = w[1].max(w[2]);
        if close > 0.3 {
            for (k, x) in w.iter_mut().enumerate() {
                if k != 1 && k != 2 {
                    *x *= 1.0 - (close - 0.3) / 0.7 * 0.8;
                }
            }
        }
        let total: f32 = w[1..].iter().sum();
        if total > 1.0 {
            for x in w[1..].iter_mut() {
                *x /= total;
            }
        }
        w[0] = (1.0 - w[1..].iter().sum::<f32>()).max(0.0);
        *row = w;
    }
    // light smoothing (the jaw and lips have mass)
    let src = rows.clone();
    for f in 1..n.saturating_sub(1) {
        for k in 0..15 {
            rows[f][k] = 0.25 * src[f - 1][k] + 0.5 * src[f][k] + 0.25 * src[f + 1][k];
        }
    }
    for r in rows.iter_mut() {
        for x in r.iter_mut() {
            *x = (*x * 1000.0).round() / 1000.0;
        }
    }
    rows
}
