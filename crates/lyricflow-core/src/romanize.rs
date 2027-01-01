//! Korean, Cyrillic and Greek in Latin letters, without a service. Adapted from Prism's
//! Hangul.kt and Scripts.kt (GPL-3.0), https://github.com/Yigder/Prism.

use crate::language::non_latin;

/// `None` when there is nothing to do, or letters are left that only a service can read.
pub(crate) fn romanize(text: &str) -> Option<String> {
    if !non_latin(text) {
        return None;
    }
    let out = greek(&cyrillic(&hangul(text)));
    (!non_latin(&out)).then_some(out)
}

const INITIALS: [char; 19] = ['ㄱ', 'ㄲ', 'ㄴ', 'ㄷ', 'ㄸ', 'ㄹ', 'ㅁ', 'ㅂ', 'ㅃ', 'ㅅ', 'ㅆ', 'ㅇ', 'ㅈ', 'ㅉ', 'ㅊ', 'ㅋ', 'ㅌ', 'ㅍ', 'ㅎ'];
const INITIAL_ROMAN: [&str; 19] = ["g", "kk", "n", "d", "tt", "r", "m", "b", "pp", "s", "ss", "", "j", "jj", "ch", "k", "t", "p", "h"];
const MEDIAL_ROMAN: [&str; 21] = ["a", "ae", "ya", "yae", "eo", "e", "yeo", "ye", "o", "wa", "wae", "oe", "yo", "u", "wo", "we", "wi", "yu", "eu", "ui", "i"];
/// Final consonants by index (0 is none), compound ones as their two letters.
const FINALS: [&str; 28] = [
    "", "ㄱ", "ㄲ", "ㄱㅅ", "ㄴ", "ㄴㅈ", "ㄴㅎ", "ㄷ", "ㄹ", "ㄹㄱ", "ㄹㅁ", "ㄹㅂ", "ㄹㅅ", "ㄹㅌ", "ㄹㅍ", "ㄹㅎ", "ㅁ", "ㅂ", "ㅂㅅ", "ㅅ", "ㅆ", "ㅇ", "ㅈ", "ㅊ", "ㅋ", "ㅌ",
    "ㅍ", "ㅎ",
];
const I_VOWEL: usize = 20;

#[derive(Clone, Copy)]
struct Syllable {
    initial: char,
    medial: usize,
    last: &'static str,
}

fn syllable(c: char) -> Option<Syllable> {
    let code = (c as u32).checked_sub(0xAC00).filter(|c| *c < 11172)? as usize;
    Some(Syllable { initial: INITIALS[code / 588], medial: code % 588 / 28, last: FINALS[code % 28] })
}

fn initial(c: char) -> &'static str {
    INITIALS.iter().position(|i| *i == c).map_or("", |i| INITIAL_ROMAN[i])
}

/// How a final sounds when nothing, or a consonant, follows.
fn alone(f: &str) -> &'static str {
    match f {
        "ㄱ" | "ㄲ" | "ㅋ" | "ㄱㅅ" | "ㄹㄱ" => "k",
        "ㄴ" | "ㄴㅈ" | "ㄴㅎ" => "n",
        "ㄷ" | "ㅅ" | "ㅆ" | "ㅈ" | "ㅊ" | "ㅌ" | "ㅎ" => "t",
        "ㄹ" | "ㄹㅂ" | "ㄹㅅ" | "ㄹㅌ" | "ㄹㅎ" => "l",
        "ㅁ" | "ㄹㅁ" => "m",
        "ㅂ" | "ㅍ" | "ㅂㅅ" | "ㄹㅍ" => "p",
        "ㅇ" => "ng",
        _ => "",
    }
}

/// Where one syllable's final `f` meets the next's initial `i`: what is written for each.
fn boundary(f: &'static str, i: char, medial: usize) -> (&'static str, &'static str) {
    if f.is_empty() {
        return ("", initial(i));
    }
    let rep = alone(f);
    let mut letters = f.chars();
    let (first, second) = (letters.next().unwrap_or(' '), letters.next());
    if i == 'ㅇ' {
        // A vowel follows: the consonant moves over to start the next syllable.
        return match (f, second) {
            ("ㅇ", _) => ("ng", ""),
            ("ㅎ", _) => ("", ""),
            ("ㄷ", _) if medial == I_VOWEL => ("", "j"),
            ("ㅌ", _) if medial == I_VOWEL => ("", "ch"),
            ("ㄴㅎ", _) => ("", "n"),
            ("ㄹㅎ", _) => ("", "r"),
            (_, Some(second)) => (if first == 'ㄹ' { "l" } else { alone(&f[..first.len_utf8()]) }, initial(second)),
            _ => ("", initial(first)),
        };
    }
    match (f, i) {
        ("ㅎ", 'ㅅ') => return ("", "s"),
        ("ㄹㄱ", 'ㅎ') => return ("l", "k"),
        ("ㄴㅈ", 'ㅎ') => return ("n", "ch"),
        ("ㄹㅂ", 'ㅎ') => return ("l", "p"),
        _ => {}
    }
    if i == 'ㅎ' {
        return match rep {
            "k" => ("", "k"),
            "t" => ("", if f == "ㅈ" || f == "ㅊ" { "ch" } else { "t" }),
            "p" => ("", "p"),
            _ => (rep, "h"),
        };
    }
    // ㅎ before ㄱ ㄷ ㅈ: the pair is said aspirated.
    if f.ends_with('ㅎ') && matches!(i, 'ㄱ' | 'ㄷ' | 'ㅈ') {
        let left = match f {
            "ㄴㅎ" => "n",
            "ㄹㅎ" => "l",
            _ => "",
        };
        return (
            left,
            match i {
                'ㄱ' => "k",
                'ㄷ' => "t",
                _ => "ch",
            },
        );
    }
    // k t p before ㄴ ㅁ ㄹ are said through the nose.
    if matches!(rep, "k" | "t" | "p") && matches!(i, 'ㄴ' | 'ㅁ' | 'ㄹ') {
        let nasal = match rep {
            "k" => "ng",
            "t" => "n",
            _ => "m",
        };
        return (nasal, if i == 'ㄹ' { "n" } else { initial(i) });
    }
    if (rep == "l" && matches!(i, 'ㄴ' | 'ㄹ')) || (rep == "n" && i == 'ㄹ') {
        return ("l", "l");
    }
    if matches!(rep, "m" | "ng") && i == 'ㄹ' {
        return (rep, "n");
    }
    (rep, initial(i))
}

/// The Revised Romanization, with the sound changes between syllables that it writes down.
fn hangul(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    // The initial the syllable before has decided on, within a word.
    let mut carried = None;
    while let Some(c) = chars.next() {
        let Some(s) = syllable(c) else {
            out.push(c);
            continue;
        };
        out.push_str(carried.take().unwrap_or_else(|| initial(s.initial)));
        out.push_str(MEDIAL_ROMAN[s.medial]);
        match chars.peek().and_then(|c| syllable(*c)) {
            Some(next) => {
                let (last, first) = boundary(s.last, next.initial, next.medial);
                out.push_str(last);
                carried = Some(first);
            }
            None => out.push_str(alone(s.last)),
        }
    }
    out
}

fn lower(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// `roman`, starting with a capital when `c` is one.
fn cased(out: &mut String, c: char, roman: &str) {
    let mut letters = roman.chars();
    match letters.next() {
        Some(first) if c.is_uppercase() => {
            out.extend(first.to_uppercase());
            out.push_str(letters.as_str());
        }
        _ => out.push_str(roman),
    }
}

// ponytail: one table for every Cyrillic language, so Ukrainian е and и come out the Russian way.
fn cyrillic(text: &str) -> String {
    let mut out = String::new();
    let mut before: Option<char> = None;
    for c in text.chars() {
        let low = lower(c);
        // "е" sounds "ye" at the start of a word, and after a vowel or a hard or soft sign.
        let ye = low == 'е' && before.is_none_or(|p| !p.is_alphabetic() || "аеёиоуыэюяіїєъь".contains(p));
        before = Some(low);
        let roman = match low {
            'е' if ye => "ye",
            'а' | 'ә' => "a",
            'б' => "b",
            'в' => "v",
            'г' | 'ґ' => "g",
            'д' => "d",
            'е' | 'э' => "e",
            'ё' => "yo",
            'ж' => "zh",
            'з' => "z",
            'и' | 'і' => "i",
            'й' | 'ы' => "y",
            'к' => "k",
            'л' => "l",
            'м' => "m",
            'н' => "n",
            'о' | 'ө' => "o",
            'п' => "p",
            'р' => "r",
            'с' => "s",
            'т' => "t",
            'у' | 'ұ' | 'ү' => "u",
            'ф' => "f",
            'х' => "kh",
            'ц' => "ts",
            'ч' => "ch",
            'ш' => "sh",
            'щ' => "shch",
            'ъ' | 'ь' => "",
            'ю' => "yu",
            'я' => "ya",
            'ї' => "yi",
            'є' => "ye",
            'ў' => "w",
            'ђ' => "dj",
            'ј' => "j",
            'љ' => "lj",
            'њ' => "nj",
            'ћ' => "c",
            'џ' | 'ѕ' => "dz",
            'ѓ' => "gj",
            'ќ' => "kj",
            'ғ' => "gh",
            'қ' => "q",
            'ң' => "ng",
            'һ' => "h",
            _ => {
                out.push(c);
                continue;
            }
        };
        cased(&mut out, c, roman);
    }
    out
}

fn without_tonos(c: char) -> char {
    match c {
        'ά' => 'α',
        'έ' => 'ε',
        'ή' => 'η',
        'ί' => 'ι',
        'ό' => 'ο',
        'ύ' => 'υ',
        'ώ' => 'ω',
        c => c,
    }
}

/// After ELOT 743, simplified.
// ponytail: modern accents only. Polytonic Greek is left to the online services.
fn greek(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let low = lower(c);
        // An accent on the first letter, or two dots on the second, keeps them apart.
        let pair = chars.peek().and_then(|next| {
            Some(match (low, without_tonos(lower(*next))) {
                ('ο', 'υ') => "ou",
                ('α', 'υ') => "av",
                ('ε', 'υ') => "ev",
                ('η', 'υ') => "iv",
                ('α', 'ι') => "ai",
                ('ε', 'ι') => "ei",
                ('ο', 'ι') => "oi",
                ('γ', 'γ') => "ng",
                ('γ', 'κ') => "gk",
                ('γ', 'ξ') => "nx",
                ('γ', 'χ') => "nch",
                ('μ', 'π') => "mp",
                ('ν', 'τ') => "nt",
                ('τ', 'σ') => "ts",
                ('τ', 'ζ') => "tz",
                _ => return None,
            })
        });
        if let Some(roman) = pair {
            chars.next();
            cased(&mut out, c, roman);
            continue;
        }
        let roman = match without_tonos(low) {
            'α' => "a",
            'β' => "v",
            'γ' => "g",
            'δ' => "d",
            'ε' => "e",
            'ζ' => "z",
            'η' | 'ι' | 'ϊ' | 'ΐ' => "i",
            'θ' => "th",
            'κ' => "k",
            'λ' => "l",
            'μ' => "m",
            'ν' => "n",
            'ξ' => "x",
            'ο' | 'ω' => "o",
            'π' => "p",
            'ρ' => "r",
            'σ' | 'ς' => "s",
            'τ' => "t",
            'υ' | 'ϋ' | 'ΰ' => "y",
            'φ' => "f",
            'χ' => "ch",
            'ψ' => "ps",
            _ => {
                out.push(c);
                continue;
            }
        };
        cased(&mut out, c, roman);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn says(text: &str, roman: &str) {
        assert_eq!(romanize(text).as_deref(), Some(roman), "{text}");
    }

    #[test]
    fn korean() {
        says("사랑해", "saranghae");
        says("사랑해요 같이 가요", "saranghaeyo gachi gayo");
        says("합니다", "hamnida");
        says("신라", "silla");
        says("좋고", "joko");
        says("좋아", "joa");
        says("I love 봄", "I love bom");
    }

    #[test]
    fn cyrillic_and_greek() {
        says("Я тебя люблю", "Ya tebya lyublyu");
        says("Её ель", "Yeyo yel");
        says("Σ' αγαπώ", "S' agapo");
        says("Ουρανός και Μάιος", "Ouranos kai Maios");
    }

    #[test]
    fn what_it_cannot_read_is_left_to_the_services() {
        assert_eq!(romanize("hello"), None);
        assert_eq!(romanize("사랑 你好"), None);
        assert_eq!(romanize("مرحبا"), None);
    }
}
