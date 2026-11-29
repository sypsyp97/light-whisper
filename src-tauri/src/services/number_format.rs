//! Local Chinese inverse text normalization for final dictation text.
//! Training, feature layout and calibration: scripts/number_format/train.py.

use std::fmt::Write;

const MODEL: &[u8] = include_bytes!("number_format/weights.i8");
const CUES: &str = include_str!("number_format/cues.txt");
const WINDOW: usize = 14;

fn digit(c: char) -> Option<u8> {
    match c {
        '零' | '〇' => Some(0),
        '一' => Some(1),
        '二' | '两' | '兩' => Some(2),
        '三' => Some(3),
        '四' => Some(4),
        '五' => Some(5),
        '六' => Some(6),
        '七' => Some(7),
        '八' => Some(8),
        '九' => Some(9),
        _ => None,
    }
}

fn numeral(c: char) -> bool {
    digit(c).is_some() || "十百千万萬亿億兆廿卅".contains(c)
}

// Consume the whole run even if it is too large or malformed. A suffix of an
// unsupported number must never become a second, shorter candidate.
fn numeral_end(text: &str) -> usize {
    text.find(|c| !numeral(c)).unwrap_or(text.len())
}

fn cardinal(text: &str, padded_minute: bool) -> Option<u8> {
    let mut chars = text.chars();
    let first = chars.next()?;
    if first == '十' {
        let units = chars
            .next()
            .map_or(Some(0), |c| digit(c).filter(|n| *n > 0))?;
        return chars.next().is_none().then_some(10 + units);
    }
    let tens = digit(first)?;
    let Some(second) = chars.next() else {
        return Some(tens);
    };
    if tens == 0 && padded_minute && chars.next().is_none() {
        return digit(second);
    }
    if second != '十' || tens == 0 {
        return None;
    }
    let units = chars
        .next()
        .map_or(Some(0), |c| digit(c).filter(|n| *n > 0))?;
    chars.next().is_none().then_some(tens * 10 + units)
}

fn clause_break(c: char) -> bool {
    "，,。！？!?；;\r\n、：:《》“”".contains(c)
}

fn context(text: &str, left: bool) -> String {
    let mut chars: Vec<_> = if left {
        text.chars()
            .rev()
            .take(WINDOW)
            .take_while(|&c| !clause_break(c))
            .collect()
    } else {
        text.chars()
            .take(WINDOW)
            .take_while(|&c| !clause_break(c))
            .collect()
    };
    if left {
        chars.reverse();
    }
    let s: String = chars.into_iter().map(|c| c.to_ascii_lowercase()).collect();
    s.trim_matches([' ', '\t']).to_owned()
}

fn matches_word(zone: &str, word: &str, left: bool) -> bool {
    if left {
        zone.strip_suffix(word).is_some_and(|rest| {
            !word.as_bytes()[0].is_ascii_alphanumeric()
                || !rest
                    .as_bytes()
                    .last()
                    .is_some_and(u8::is_ascii_alphanumeric)
        })
    } else {
        zone.strip_prefix(word).is_some_and(|rest| {
            !word.as_bytes()[word.len() - 1].is_ascii_alphanumeric()
                || !rest
                    .as_bytes()
                    .first()
                    .is_some_and(u8::is_ascii_alphanumeric)
        })
    }
}

fn group(clock: bool, span: &str) -> usize {
    if !clock {
        return 0;
    }
    let minute = span.split_once('点').unwrap().1.strip_suffix('分').unwrap();
    if minute == "十" || minute.chars().nth(1).is_some() {
        2
    } else {
        1
    }
}

fn score(clock: bool, left: &str, right: &str, span: &str) -> i16 {
    let left = context(left, true);
    let right = context(right, false);
    let cue = |line| CUES.lines().nth(line).unwrap().split_ascii_whitespace();
    let signals = if clock {
        [
            cue(4).any(|w| left.contains(w)),
            cue(5).any(|w| right.starts_with(w)),
            cue(6).any(|w| left.contains(w) || right.contains(w)),
        ]
    } else {
        [
            cue(0).chain(cue(1)).any(|w| matches_word(&left, w, true)),
            cue(2).chain(cue(3)).any(|w| matches_word(&right, w, false)),
            cue(7).any(|w| right.starts_with(w)),
        ]
    };

    // Quantized binary features. Count a shared hash bucket once, exactly as
    // the training CSR matrix does. The first six bytes store the thresholds.
    let mut used = Vec::with_capacity(32);
    let mut total = 0;
    let mut add = |slot: u32, value: &[char]| {
        let mut hash = (2166136261u32 ^ (u32::from(clock) * 128 + slot)).wrapping_mul(16777619);
        for &c in value {
            hash = (hash ^ u32::from(c)).wrapping_mul(16777619);
        }
        let index = (hash ^ (hash >> 16)) as usize % (MODEL.len() - 6);
        if !used.contains(&index) {
            used.push(index);
            total += i16::from(MODEL[6 + index] as i8);
        }
    };

    add(0, &[]);
    for (side, zone) in [
        left.chars().rev().collect::<Vec<_>>(),
        right.chars().collect(),
    ]
    .iter()
    .enumerate()
    {
        let side = side as u32;
        for len in 1..=4.min(zone.len()) {
            add(1 + side, &zone[..len]);
        }
        for pair in zone.windows(2).take(7) {
            add(3 + side, pair);
        }
        if zone.is_empty() {
            add(5 + side, &[]);
        } else if zone[0].is_ascii_alphanumeric() {
            add(7 + side, &[]);
        }
    }
    let mut mask = 0;
    for (i, present) in signals.into_iter().enumerate() {
        if present {
            mask |= 1 << i;
            add(9 + i as u32, &[]);
        }
    }
    add(12 + mask, &[]);
    if clock {
        add(20 + group(clock, span) as u32, &[]);
    }
    total
}

fn selected(clock: bool, left: &str, right: &str, span: &str) -> bool {
    let i = group(clock, span) * 2;
    score(clock, left, right, span) >= i16::from_le_bytes([MODEL[i], MODEL[i + 1]])
}

pub(crate) fn format_numbers(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut copied = 0;
    let mut cursor = 0;
    while let Some(offset) = text[cursor..].find(numeral) {
        let start = cursor + offset;
        let run_end = start + numeral_end(&text[start..]);
        let integer = &text[start..run_end];
        let left = &text[..start];
        cursor = run_end;
        let mut minute = None;
        if let Some(after_point) = text[run_end..].strip_prefix('点') {
            let length = numeral_end(after_point);
            cursor += '点'.len_utf8() + length;
            let Some(after_fen) = after_point[length..].strip_prefix('分') else {
                continue;
            };
            cursor = text.len() - after_fen.len();
            minute = cardinal(&after_point[..length], true).filter(|n| *n < 60);
            if minute.is_none() {
                continue;
            }
        }
        let clock = minute.is_some();
        let Some(value) = cardinal(integer, false) else {
            continue;
        };
        let right = &text[cursor..];
        if (clock && value > 23)
            || (!clock && value == 0)
            || left.ends_with(|c: char| c.is_ascii_digit() || "点.．负負−-".contains(c))
            || right.starts_with(|c: char| c.is_ascii_digit() || c == '点')
            || !selected(clock, left, right, &text[start..cursor])
        {
            continue;
        }
        output.push_str(&text[copied..start]);
        write!(&mut output, "{value}").expect("writing to a String");
        if let Some(m) = minute {
            write!(&mut output, ":{m:02}").expect("writing to a String");
        }
        copied = cursor;
    }
    output.push_str(&text[copied..]);
    output
}
