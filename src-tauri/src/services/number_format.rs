//! Local Chinese inverse text normalization for final dictation text.
//! Training, feature layout and calibration: scripts/number_format/train.py.

use std::fmt::Write;

const MODEL: &[u8] = include_bytes!("number_format/weights.i8");
const LEGACY_CLOCK: &[u8] = include_bytes!("number_format/legacy-clock.i8");
const CUES: &str = include_str!("number_format/cues.txt");
const HEADER: usize = 4;
const CORE: usize = 128;
const _: () = assert!(matches!(MODEL.len() - HEADER, 2048 | 4096 | 6144 | 8192));
const WINDOW: usize = 14;
const EXTRA_CUES: &str = include_str!("number_format/context_cues.txt");

fn cue(group: usize) -> impl Iterator<Item = &'static str> {
    static WORDS: std::sync::LazyLock<Vec<Vec<&str>>> = std::sync::LazyLock::new(|| {
        CUES.lines()
            .chain(EXTRA_CUES.lines())
            .filter(|line| !line.is_empty())
            .map(|line| line.split_ascii_whitespace().collect())
            .collect()
    });
    WORDS[group].iter().copied()
}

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
    let raw = if left {
        let start = text
            .char_indices()
            .rev()
            .take(WINDOW)
            .take_while(|&(_, c)| !clause_break(c))
            .last()
            .map_or(text.len(), |(i, _)| i);
        &text[start..]
    } else {
        let end = text
            .char_indices()
            .take(WINDOW)
            .take_while(|&(_, c)| !clause_break(c))
            .last()
            .map_or(0, |(i, c)| i + c.len_utf8());
        &text[..end]
    };
    raw.trim_matches([' ', '\t']).to_ascii_lowercase()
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

fn clock_evidence(left: &str, right: &str) -> (bool, bool) {
    let risk = right.contains('评') || cue(22).any(|w| left.contains(w) || right.contains(w));
    let after = ["准时", "正式", "统一", "再", "就", "将", "要", "才"]
        .iter()
        .find_map(|prefix| right.strip_prefix(prefix))
        .unwrap_or(right);
    let linked = [
        "时间为",
        "时间是",
        "改在",
        "定在",
        "推迟到",
        "在",
        "是",
        "于",
    ]
    .iter()
    .find_map(|link| left.strip_suffix(link))
    .is_some_and(|stem| cue(21).chain(cue(10)).any(|w| stem.ends_with(w)));
    let strong =
        linked || cue(20).any(|w| left.ends_with(w)) || cue(21).any(|w| after.starts_with(w));
    (strong, risk)
}

fn hash_bucket(slot: u32, chars: &[char], width: usize) -> usize {
    let mut h = (2166136261u32 ^ slot).wrapping_mul(16777619);
    for &c in chars {
        h = (h ^ u32::from(c)).wrapping_mul(16777619);
    }
    (h ^ (h >> 16)) as usize % width
}

// The earlier, frozen classifier acts only as corroboration for a weak clock.
// Sparse triplets preserve all nonzero coefficients of its shared hash table.
fn legacy_clock(left: &str, right: &str, shape: usize) -> bool {
    let (entries, _) = LEGACY_CLOCK[4..].as_chunks::<3>();
    let mut used = Vec::with_capacity(32);
    let mut total = 0;
    let mut add = |slot: u32, chars: &[char]| {
        let bucket = hash_bucket(128 + slot, chars, 8192) as u16;
        if !used.contains(&bucket) {
            used.push(bucket);
            if let Ok(i) =
                entries.binary_search_by_key(&bucket, |e| u16::from_le_bytes([e[0], e[1]]))
            {
                total += i16::from(entries[i][2] as i8);
            }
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
        for n in 1..=zone.len().min(4) {
            add(1 + side, &zone[..n]);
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
    let signals = [
        cue(4).any(|w| left.contains(w)),
        cue(5).any(|w| right.starts_with(w)),
        cue(6).any(|w| left.contains(w) || right.contains(w)),
    ];
    let mut mask = 0;
    for (i, on) in signals.iter().enumerate() {
        if *on {
            add(9 + i as u32, &[]);
            mask |= 1 << i;
        }
    }
    add(12 + mask, &[]);
    add(21 + shape as u32, &[]);
    let i = shape * 2;
    total >= i16::from_le_bytes([LEGACY_CLOCK[i], LEGACY_CLOCK[i + 1]])
}

fn rating_by_period(prefix: &str, left: &str) -> bool {
    if !cue(20).any(|w| w == left) {
        return false;
    }
    let start = prefix
        .char_indices()
        .rev()
        .take(40)
        .take_while(|&(_, c)| !"。！？!?；;\r\n".contains(c))
        .last()
        .map_or(prefix.len(), |(i, _)| i);
    cue(23).any(|w| prefix[start..].contains(w))
}

fn score(clock: bool, prefix: &str, right: &str, span: &str) -> (i16, usize) {
    let left = context(prefix, true);
    let right = context(right, false);
    let temporal_prep = clock && cue(14).any(|w| left.ends_with(w));
    let event_after = clock && cue(10).any(|w| right.contains(w));
    let event_adjacent = clock && cue(6).chain(cue(10)).any(|w| right.starts_with(w));
    let score_verb = clock && cue(13).any(|w| left.ends_with(w));
    let time_word = |zone: &str| {
        cue(6)
            .chain(cue(10))
            .chain(cue(11))
            .any(|w| zone.contains(w))
    };
    let flags = if clock {
        [
            score_verb || cue(4).chain(cue(18)).any(|w| left.contains(w)),
            cue(9).any(|w| right.contains(w)),
            cue(5).any(|w| right.starts_with(w)),
            temporal_prep || time_word(&left) || cue(19).any(|w| left.contains(w)),
            event_after || time_word(&right),
        ]
    } else {
        [
            cue(0).chain(cue(1)).any(|w| matches_word(&left, w, true)),
            cue(2).chain(cue(3)).any(|w| matches_word(&right, w, false)),
            cue(7).any(|w| right.starts_with(w)),
            cue(8).any(|w| left.contains(w)),
            cue(12).any(|w| right.contains(w)),
        ]
    };
    let shape = usize::from(group(clock, span) == 2);
    let mask = flags
        .iter()
        .enumerate()
        .fold(0, |bits, (i, &v)| bits | (usize::from(v) << i));
    let support = if clock {
        flags[3] || flags[4]
    } else {
        flags[0] || flags[1] || flags[3] || flags[4]
    };
    let contrary = if clock {
        flags[0] || flags[1] || flags[2]
    } else {
        flags[2]
    };
    let route = usize::from(clock);

    let direct = !clock && cue(15).any(|w| left.ends_with(w));
    let noun = right
        .strip_prefix(['型', '号', '代', '款'])
        .unwrap_or(&right);
    let device = !clock && cue(16).any(|w| noun.starts_with(w));
    let counter =
        !clock && (flags[2] || left.ends_with('第') || cue(17).any(|w| right.starts_with(w)));
    // Require affirmative grammatical evidence before scoring a product and
    // decline measurements, scores and unanchored decimal-like clock forms.
    let admitted = if clock {
        !flags[1]
            && !flags[2]
            && !score_verb
            && (!flags[0] || temporal_prep || event_adjacent)
            && (shape == 1 || support || (left.is_empty() && right.is_empty()))
    } else {
        !counter && (flags[0] || flags[1] || direct || device)
    };
    if !admitted {
        return (0, route);
    }
    let half = (MODEL.len() - HEADER - 2 * CORE) / 2;
    let head = HEADER + usize::from(clock) * half;
    let second = HEADER + 2 * half + usize::from(clock) * CORE;
    let weight = |slot| i16::from(MODEL[head + slot] as i8);
    let mut semantic = vec![
        0,
        1 + mask,
        33 + 32 * shape + mask,
        106 + shape,
        108 + shape * 4 + usize::from(support) * 2 + usize::from(contrary),
    ];
    for (i, flag) in flags.iter().enumerate() {
        if *flag {
            semantic.push(97 + i);
        }
    }
    if temporal_prep {
        semantic.push(116 + shape);
    }
    if event_after {
        semantic.push(118 + shape);
    }
    if event_adjacent {
        semantic.push(120 + shape);
    }
    if direct {
        semantic.push(124);
    }
    if device {
        semantic.push(125);
    }
    let mut sum = 0;
    let mut used = Vec::with_capacity(56);
    for (side, zone) in [
        left.chars().rev().collect::<Vec<_>>(),
        right.chars().collect(),
    ]
    .iter()
    .enumerate()
    {
        if zone.is_empty() {
            semantic.push(102 + side);
        } else if zone[0].is_ascii_alphanumeric() {
            semantic.push(104 + side);
        }
        let mut add = |slot: usize, chars: &[char]| {
            let index = hash_bucket(slot as u32, chars, half - CORE);
            if !used.contains(&index) {
                used.push(index);
                sum += weight(CORE + index);
            }
        };
        for size in 1..=zone.len().min(4) {
            add(1 + side, &zone[..size]);
        }
        for size in 1..=3 {
            for segment in zone.windows(size).take(8) {
                add(8 + 3 * side + size, segment);
            }
        }
    }
    let mut structural = 0;
    for slot in semantic {
        sum += weight(slot);
        structural += i16::from(MODEL[second + slot] as i8);
    }
    // Both independently fitted views must favor the edit.
    if sum <= 0 || structural <= 0 {
        return (0, route);
    }
    if clock && (shape == 0 || span.contains("点零") || span.contains("点〇")) {
        let (anchored, risk) = clock_evidence(&left, &right);
        if risk
            || rating_by_period(prefix, &left)
            || !(anchored
                || (left.is_empty() && right.is_empty())
                || legacy_clock(&left, &right, shape))
        {
            return (0, route);
        }
    }
    (sum + structural, route)
}

fn selected(clock: bool, left: &str, right: &str, span: &str) -> bool {
    let (score, route) = score(clock, left, right, span);
    let i = 2 * route;
    score >= i16::from_le_bytes([MODEL[i], MODEL[i + 1]])
}

pub(super) fn visit_candidates(text: &str, mut visit: impl FnMut(usize, usize, u8, Option<u8>)) {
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
        {
            continue;
        }
        visit(start, cursor, value, minute);
    }
}

pub(crate) fn format_numbers(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut copied = 0;
    visit_candidates(text, |start, cursor, value, minute| {
        if !selected(
            minute.is_some(),
            &text[..start],
            &text[cursor..],
            &text[start..cursor],
        ) {
            return;
        }
        output.push_str(&text[copied..start]);
        write!(&mut output, "{value}").expect("writing to a String");
        if let Some(m) = minute {
            write!(&mut output, ":{m:02}").expect("writing to a String");
        }
        copied = cursor;
    });
    output.push_str(&text[copied..]);
    output
}
