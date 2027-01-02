use crate::models::LyricLine;

/// Returns true when the lyrics sample is predominantly non-Latin script.
pub fn needs_romanization(lines: &[LyricLine]) -> bool {
    let mut total_letters = 0usize;
    let mut non_ascii_letters = 0usize;
    for line in lines.iter().take(20) {
        for ch in line.text.chars() {
            if ch.is_alphabetic() {
                total_letters += 1;
                if !ch.is_ascii() {
                    non_ascii_letters += 1;
                }
            }
        }
    }
    total_letters > 0 && non_ascii_letters * 2 > total_letters
}

/// Transliterates non-Latin scripts (Tamil, Hindi/Devanagari, Telugu, Kannada, Malayalam,
/// Korean Hangul, Japanese Kana, Cyrillic, Greek) into readable Latin characters without diacritics.
pub fn romanize(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len() * 2);
    let mut i = 0;

    while i < chars.len() {
        let ch = chars[i];
        let code = ch as u32;

        // Korean Hangul Syllables (U+AC00..=U+D7A3)
        if (0xAC00..=0xD7A3).contains(&code) {
            out.push_str(&romanize_hangul_syllable(code));
            i += 1;
            continue;
        }

        // Tamil (U+0B80..=U+0BFF)
        if (0x0B80..=0x0BFF).contains(&code) {
            let (s, adv) = romanize_indic(&chars[i..], IndicScript::Tamil);
            out.push_str(&s);
            i += adv;
            continue;
        }

        // Devanagari / Hindi (U+0900..=U+097F)
        if (0x0900..=0x097F).contains(&code) {
            let (s, adv) = romanize_indic(&chars[i..], IndicScript::Devanagari);
            out.push_str(&s);
            i += adv;
            continue;
        }

        // Telugu (U+0C00..=U+0C7F)
        if (0x0C00..=0x0C7F).contains(&code) {
            let (s, adv) = romanize_indic(&chars[i..], IndicScript::Telugu);
            out.push_str(&s);
            i += adv;
            continue;
        }

        // Kannada (U+0C80..=U+0CFF)
        if (0x0C80..=0x0CFF).contains(&code) {
            let (s, adv) = romanize_indic(&chars[i..], IndicScript::Kannada);
            out.push_str(&s);
            i += adv;
            continue;
        }

        // Malayalam (U+0D00..=U+0D7F)
        if (0x0D00..=0x0D7F).contains(&code) {
            let (s, adv) = romanize_indic(&chars[i..], IndicScript::Malayalam);
            out.push_str(&s);
            i += adv;
            continue;
        }

        // Japanese Hiragana / Katakana (U+3040..=U+30FF)
        if (0x3040..=0x30FF).contains(&code) {
            let (s, adv) = romanize_kana(&chars[i..]);
            out.push_str(&s);
            i += adv;
            continue;
        }

        // Cyrillic (U+0400..=U+04FF)
        if (0x0400..=0x04FF).contains(&code) {
            out.push_str(romanize_cyrillic(ch));
            i += 1;
            continue;
        }

        // Greek (U+0370..=U+03FF)
        if (0x0370..=0x03FF).contains(&code) {
            out.push_str(romanize_greek(ch));
            i += 1;
            continue;
        }

        out.push(ch);
        i += 1;
    }
    out
}

fn romanize_hangul_syllable(code: u32) -> String {
    const CHO: [&str; 19] = [
        "g", "kk", "n", "d", "tt", "r", "m", "b", "pp", "s", "ss", "", "j", "jj", "ch", "k", "t",
        "p", "h",
    ];
    const JUNG: [&str; 21] = [
        "a", "ae", "ya", "yae", "eo", "e", "yeo", "ye", "o", "wa", "wae", "oe", "yo", "u", "wo",
        "we", "wi", "yu", "eu", "ui", "i",
    ];
    const JONG: [&str; 28] = [
        "", "k", "k", "k", "n", "n", "n", "t", "l", "l", "l", "l", "l", "l", "l", "l", "m", "p",
        "p", "t", "t", "ng", "t", "t", "k", "t", "p", "t",
    ];

    let s = code - 0xAC00;
    let cho = (s / (21 * 28)) as usize;
    let jung = ((s % (21 * 28)) / 28) as usize;
    let jong = (s % 28) as usize;

    format!("{}{}{}", CHO[cho], JUNG[jung], JONG[jong])
}

#[derive(Clone, Copy)]
enum IndicScript {
    Devanagari,
    Tamil,
    Telugu,
    Kannada,
    Malayalam,
}

impl IndicScript {
    fn base(self) -> u32 {
        match self {
            IndicScript::Devanagari => 0x0900,
            IndicScript::Tamil => 0x0B80,
            IndicScript::Telugu => 0x0C00,
            IndicScript::Kannada => 0x0C80,
            IndicScript::Malayalam => 0x0D00,
        }
    }
}

fn romanize_indic(slice: &[char], script: IndicScript) -> (String, usize) {
    let base = script.base();
    let offset = (slice[0] as u32) - base;

    // Independent vowels (0x05..=0x14)
    if let Some(v) = indic_vowel(offset, script) {
        return (v.to_string(), 1);
    }

    // Special signs
    match offset {
        0x01 | 0x02 => {
            let next_is_letter = slice
                .get(1)
                .is_some_and(|c| c.is_alphabetic() && !c.is_whitespace());
            let nasal = match script {
                IndicScript::Telugu | IndicScript::Kannada | IndicScript::Malayalam
                    if !next_is_letter =>
                {
                    "m"
                }
                _ => "n",
            };
            return (nasal.to_string(), 1);
        }
        0x03 => return ("h".to_string(), 1), // visarga
        0x4D => return (String::new(), 1),   // virama/pulli standalone
        _ => {}
    }

    // Consonants (0x15..=0x39)
    if let Some(cons) = indic_consonant(offset, script) {
        let mut idx = 1;
        // Handle Devanagari nukta (0x3C)
        let mut cons_str = cons.to_string();
        if matches!(script, IndicScript::Devanagari) && idx < slice.len() {
            let next_off = (slice[idx] as u32).wrapping_sub(base);
            if next_off == 0x3C {
                cons_str = match cons {
                    "k" => "q".to_string(),
                    "kh" => "kh".to_string(),
                    "g" => "gh".to_string(),
                    "j" => "z".to_string(),
                    "d" | "dd" => "r".to_string(),
                    "dh" | "ddh" => "rh".to_string(),
                    "ph" => "f".to_string(),
                    _ => cons_str,
                };
                idx += 1;
            }
        }

        // Check following vowel sign or virama (0x4D)
        if idx < slice.len() {
            let next_code = slice[idx] as u32;
            if next_code >= base && next_code < base + 0x80 {
                let next_off = next_code - base;
                if next_off == 0x4D {
                    // Virama suppresses inherent 'a'
                    return (cons_str, idx + 1);
                }
                if let Some(matra) = indic_matra(next_off, script) {
                    return (format!("{cons_str}{matra}"), idx + 1);
                }
            }
        }

        // Default inherent vowel 'a'
        return (format!("{cons_str}a"), idx);
    }

    // Digit / other block symbol
    if (0x66..=0x6F).contains(&offset) {
        let d = char::from_u32('0' as u32 + (offset - 0x66)).unwrap_or('0');
        return (d.to_string(), 1);
    }

    (slice[0].to_string(), 1)
}

fn indic_vowel(off: u32, script: IndicScript) -> Option<&'static str> {
    let s = match off {
        0x05 => "a",
        0x06 => "aa",
        0x07 => "i",
        0x08 => "ee",
        0x09 => "u",
        0x0A => "oo",
        0x0B => "ri",
        0x0E => "e",
        0x0F => match script {
            IndicScript::Tamil
            | IndicScript::Telugu
            | IndicScript::Kannada
            | IndicScript::Malayalam => "ae",
            IndicScript::Devanagari => "e",
        },
        0x10 => "ai",
        0x12 => "o",
        0x13 => match script {
            IndicScript::Tamil
            | IndicScript::Telugu
            | IndicScript::Kannada
            | IndicScript::Malayalam => "oo",
            IndicScript::Devanagari => "o",
        },
        0x14 => "au",
        _ => return None,
    };
    Some(s)
}

fn indic_matra(off: u32, script: IndicScript) -> Option<&'static str> {
    let s = match off {
        0x3E => "aa",
        0x3F => "i",
        0x40 => "ee",
        0x41 => "u",
        0x42 => "oo",
        0x43 => "ri",
        0x46 => "e",
        0x47 => match script {
            IndicScript::Tamil
            | IndicScript::Telugu
            | IndicScript::Kannada
            | IndicScript::Malayalam => "ae",
            IndicScript::Devanagari => "e",
        },
        0x48 => "ai",
        0x4A => "o",
        0x4B => match script {
            IndicScript::Tamil
            | IndicScript::Telugu
            | IndicScript::Kannada
            | IndicScript::Malayalam => "oo",
            IndicScript::Devanagari => "o",
        },
        0x4C => "au",
        _ => return None,
    };
    Some(s)
}

fn indic_consonant(off: u32, script: IndicScript) -> Option<&'static str> {
    let c = match off {
        0x15 => "k",
        0x16 => "kh",
        0x17 => "g",
        0x18 => "gh",
        0x19 => "ng",
        0x1A => "ch",
        0x1B => "chh",
        0x1C => "j",
        0x1D => "jh",
        0x1E => "ny",
        0x1F => "t",
        0x20 => "th",
        0x21 => "d",
        0x22 => "dh",
        0x23 => "n",
        0x24 => match script {
            IndicScript::Tamil => "th",
            _ => "t",
        },
        0x25 => "th",
        0x26 => "d",
        0x27 => "dh",
        0x28 | 0x29 => "n",
        0x2A => "p",
        0x2B => "ph",
        0x2C => "b",
        0x2D => "bh",
        0x2E => "m",
        0x2F => "y",
        0x30 | 0x31 => "r",
        0x32 | 0x33 => "l",
        0x34 => "zh",
        0x35 => match script {
            IndicScript::Tamil | IndicScript::Devanagari => "v",
            _ => "v",
        },
        0x36 => "sh",
        0x37 => "sh",
        0x38 => "s",
        0x39 => "h",
        _ => return None,
    };
    Some(c)
}

fn romanize_kana(slice: &[char]) -> (String, usize) {
    let normalize_hira = |c: char| -> char {
        let u = c as u32;
        if (0x30A1..=0x30F6).contains(&u) {
            char::from_u32(u - 0x60).unwrap_or(c)
        } else {
            c
        }
    };
    let c0 = normalize_hira(slice[0]);
    if c0 == 'っ' && slice.len() > 1 {
        let (next, _) = romanize_kana(&slice[1..]);
        if let Some(first) = next.chars().next() {
            if first.is_ascii_alphabetic() {
                return (first.to_string(), 1);
            }
        }
    }
    if c0 == 'ー' {
        return (String::new(), 1);
    }
    let rom = match c0 {
        'あ' | 'ぁ' => "a",
        'い' | 'ぃ' => "i",
        'う' | 'ぅ' => "u",
        'え' | 'ぇ' => "e",
        'お' | 'ぉ' => "o",
        'か' => "ka",
        'き' => "ki",
        'く' => "ku",
        'け' => "ke",
        'こ' => "ko",
        'が' => "ga",
        'ぎ' => "gi",
        'ぐ' => "gu",
        'げ' => "ge",
        'ご' => "go",
        'さ' => "sa",
        'し' => "shi",
        'す' => "su",
        'せ' => "se",
        'そ' => "so",
        'ざ' => "za",
        'じ' => "ji",
        'ず' => "zu",
        'ぜ' => "ze",
        'ぞ' => "zo",
        'た' => "ta",
        'ち' => "chi",
        'つ' => "tsu",
        'て' => "te",
        'と' => "to",
        'だ' => "da",
        'ぢ' => "ji",
        'づ' => "zu",
        'で' => "de",
        'ど' => "do",
        'な' => "na",
        'に' => "ni",
        'ぬ' => "nu",
        'ね' => "ne",
        'の' => "no",
        'は' => "ha",
        'ひ' => "hi",
        'ふ' => "fu",
        'へ' => "he",
        'ほ' => "ho",
        'ば' => "ba",
        'び' => "bi",
        'ぶ' => "bu",
        'べ' => "be",
        'ぼ' => "bo",
        'ぱ' => "pa",
        'ぴ' => "pi",
        'ぷ' => "pu",
        'ぺ' => "pe",
        'ぽ' => "po",
        'ま' => "ma",
        'み' => "mi",
        'む' => "mu",
        'め' => "me",
        'も' => "mo",
        'や' | 'ゃ' => "ya",
        'ゆ' | 'ゅ' => "yu",
        'よ' | 'ょ' => "yo",
        'ら' => "ra",
        'り' => "ri",
        'る' => "ru",
        'れ' => "re",
        'ろ' => "ro",
        'わ' | 'ゎ' => "wa",
        'を' => "o",
        'ん' => "n",
        _ => return (slice[0].to_string(), 1),
    };
    (rom.to_string(), 1)
}

fn romanize_cyrillic(ch: char) -> &'static str {
    match ch {
        'а' | 'А' => "a",
        'б' | 'Б' => "b",
        'в' | 'В' => "v",
        'г' | 'Г' => "g",
        'д' | 'Д' => "d",
        'е' | 'Е' => "e",
        'ё' | 'Ё' => "yo",
        'ж' | 'Ж' => "zh",
        'з' | 'З' => "z",
        'и' | 'И' => "i",
        'й' | 'Й' => "y",
        'к' | 'К' => "k",
        'л' | 'Л' => "l",
        'м' | 'М' => "m",
        'н' | 'Н' => "n",
        'о' | 'О' => "o",
        'п' | 'П' => "p",
        'р' | 'Р' => "r",
        'с' | 'С' => "s",
        'т' | 'Т' => "t",
        'у' | 'У' => "u",
        'ф' | 'Ф' => "f",
        'х' | 'Х' => "kh",
        'ц' | 'Ц' => "ts",
        'ч' | 'Ч' => "ch",
        'ш' | 'Ш' => "sh",
        'щ' | 'Щ' => "shch",
        'ы' | 'Ы' => "y",
        'э' | 'Э' => "e",
        'ю' | 'Ю' => "yu",
        'я' | 'Я' => "ya",
        _ => "",
    }
}

fn romanize_greek(ch: char) -> &'static str {
    match ch {
        'α' | 'Α' | 'ά' => "a",
        'β' | 'Β' => "v",
        'γ' | 'Γ' => "g",
        'δ' | 'Δ' => "d",
        'ε' | 'Ε' | 'έ' => "e",
        'ζ' | 'Ζ' => "z",
        'η' | 'Η' | 'ή' => "i",
        'θ' | 'Θ' => "th",
        'ι' | 'Ι' | 'ί' => "i",
        'κ' | 'Κ' => "k",
        'λ' | 'Λ' => "l",
        'μ' | 'Μ' => "m",
        'ν' | 'Ν' => "n",
        'ξ' | 'Ξ' => "x",
        'ο' | 'Ο' | 'ό' => "o",
        'π' | 'Π' => "p",
        'ρ' | 'Ρ' => "r",
        'σ' | 'ς' | 'Σ' => "s",
        'τ' | 'Τ' => "t",
        'υ' | 'Υ' | 'ύ' => "y",
        'φ' | 'Φ' => "f",
        'χ' | 'Χ' => "ch",
        'ψ' | 'Ψ' => "ps",
        'ω' | 'Ω' | 'ώ' => "o",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn romanizes_tamil_hindi_telugu_korean() {
        assert_eq!(romanize("வணக்கம்"), "vanakkam");
        assert_eq!(romanize("नमस्ते"), "namaste");
        assert_eq!(romanize("안녕"), "annyeong");
        assert_eq!(romanize("నమస్కారం"), "namaskaaram");
    }
}
