//! Local context classifier. Training, encoding and export live in scripts/dictation_numbers.

use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Form {
    Integer,
    Hour,
    Decimal,
    PointFen,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Keep,
    Number,
    Time,
}

const WINDOW: usize = 10;
const RESERVED: usize = 96;
const BUCKETS: usize = 7168;
const EMB: usize = 36;
const HID: usize = 24;
const GATES: usize = 3 * HID;
const EMB_BYTES: usize = (RESERVED + BUCKETS) * EMB;
const PARAMETERS: usize = EMB_BYTES + 2 * GATES * (EMB + HID + 2) + 3 * (2 * HID + 1);
const BUNDLE: &[u8; PARAMETERS + 4 + 11 * 4 + 8] = include_bytes!("context.bin");

fn bucket(a: u32, b: u32) -> usize {
    let x = a.wrapping_mul(0x9e37_79b1) ^ b.wrapping_mul(0x85eb_ca77);
    RESERVED + ((x ^ (x >> 16)) as usize % BUCKETS)
}

fn numeral_glyph(c: char) -> char {
    match c {
        '〇' => '零',
        '壹' | '幺' => '一',
        '两' | '兩' | '贰' | '貳' => '二',
        '叁' | '參' => '三',
        '肆' => '四',
        '伍' => '五',
        '陆' | '陸' => '六',
        '柒' => '七',
        '捌' => '八',
        '玖' => '九',
        '拾' => '十',
        '佰' => '百',
        '仟' => '千',
        '萬' => '万',
        '億' => '亿',
        '點' => '点',
        _ => c,
    }
}

fn digit(c: char) -> Option<usize> {
    "零一二三四五六七八九十百千万亿"
        .chars()
        .position(|d| d == c)
}

fn shape(raw: &str, form: Form) -> usize {
    let (integer, rest) = raw.split_once(['点', '點']).unwrap_or((raw, ""));
    let mut chars = integer.chars().map(numeral_glyph);
    let first = chars.next();
    let second = chars.next();
    let third = chars.next();
    if form == Form::PointFen {
        let clock_hour = match (first, second, third, chars.next()) {
            (Some(c), None, None, None) => digit(c).is_some_and(|v| v <= 10),
            (Some('十'), Some(c), None, None) => digit(c).is_some_and(|v| v < 10),
            (Some('二'), Some('十'), None | Some('一' | '二' | '三'), None) => true,
            _ => false,
        };
        let base = if clock_hour { 49 } else { 54 };
        let mut minute = rest.trim_end_matches('分').chars().map(numeral_glyph);
        let first = minute.next();
        if first.and_then(digit).is_some_and(|v| v < 10) && minute.next().is_none() {
            return base;
        }
        return base + if first == Some('零') { 1 } else { 2 };
    }
    if form == Form::Decimal {
        return 52;
    }
    if second.is_none() {
        if let Some(v) = first.and_then(digit) {
            return v;
        }
    }
    if first == Some('十') && third.is_none() {
        if let Some(v) = second.and_then(digit).filter(|&v| v < 10) {
            return 16 + v;
        }
    }
    if chars.next().is_none() && integer.contains(['十', '拾']) {
        return 26;
    }
    "亿万千百"
        .chars()
        .position(|unit| integer.chars().map(numeral_glyph).any(|c| c == unit))
        .map_or(31, |i| 27 + i)
}

struct Direction {
    input: Vec<f32>,
    recurrent: Vec<f32>,
    input_bias: Vec<f32>,
    recurrent_bias: Vec<f32>,
}

struct Model {
    embedding: &'static [u8],
    embedding_scale: f32,
    directions: [Direction; 2],
    output: Vec<f32>,
    bias: Vec<f32>,
    keep_offset: f32,
    rival_margin: f32,
}

fn scalar_at(at: usize) -> f32 {
    f32::from_le_bytes(BUNDLE[at..at + 4].try_into().unwrap())
}

impl Model {
    fn load() -> Self {
        assert_eq!(&BUNDLE[..4], b"LWG2");
        let embedding_start = 4 + 11 * 4;
        let embedding = &BUNDLE[embedding_start..embedding_start + EMB_BYTES];
        let mut data_at = embedding_start + EMB_BYTES;
        let mut scale_at = 8;
        let mut tensor = |len| {
            let scale = scalar_at(scale_at);
            let values = BUNDLE[data_at..data_at + len]
                .iter()
                .map(|&b| (b as i8) as f32 * scale)
                .collect();
            data_at += len;
            scale_at += 4;
            values
        };
        Self {
            embedding,
            embedding_scale: scalar_at(4),
            directions: std::array::from_fn(|_| Direction {
                input: tensor(GATES * EMB),
                recurrent: tensor(GATES * HID),
                input_bias: tensor(GATES),
                recurrent_bias: tensor(GATES),
            }),
            output: tensor(3 * HID * 2),
            bias: tensor(3),
            keep_offset: scalar_at(BUNDLE.len() - 8),
            rival_margin: scalar_at(BUNDLE.len() - 4),
        }
    }

    fn token(&self, a: usize, b: usize) -> [f32; EMB] {
        let a = &self.embedding[a * EMB..][..EMB];
        let b = &self.embedding[b * EMB..][..EMB];
        std::array::from_fn(|i| ((a[i] as i8) as f32 + (b[i] as i8) as f32) * self.embedding_scale)
    }

    fn side(
        &self,
        direction: usize,
        nearest_first: impl Iterator<Item = char>,
        center: &[f32; EMB],
    ) -> [f32; HID] {
        let mut chars = [0; WINDOW];
        for (slot, c) in chars.iter_mut().zip(nearest_first) {
            *slot = c.to_ascii_lowercase() as u32;
        }
        let mut prev = 0;
        let mut state = [0.; HID];
        for c in chars.into_iter().rev() {
            let token = if c == 0 {
                [0.; EMB]
            } else {
                self.token(bucket(c, 0), if prev == 0 { 0 } else { bucket(c, prev) })
            };
            self.directions[direction].step(&token, &mut state);
            prev = c;
        }
        self.directions[direction].step(center, &mut state);
        state
    }
}

fn dot(row: &[f32], input: &[f32]) -> f32 {
    row.iter().zip(input).map(|(w, x)| w * x).sum()
}

fn sigmoid(x: f32) -> f32 {
    1. / (1. + (-x).exp())
}

impl Direction {
    fn step(&self, x: &[f32; EMB], state: &mut [f32; HID]) {
        let mut input = [0.; GATES];
        let mut rec = [0.; GATES];
        for (i, (iw, hw)) in self
            .input
            .chunks_exact(EMB)
            .zip(self.recurrent.chunks_exact(HID))
            .enumerate()
        {
            input[i] = self.input_bias[i] + dot(iw, x);
            rec[i] = self.recurrent_bias[i] + dot(hw, state);
        }
        for i in 0..HID {
            let reset = sigmoid(input[i] + rec[i]);
            let update = sigmoid(input[HID + i] + rec[HID + i]);
            let candidate = (input[2 * HID + i] + reset * rec[2 * HID + i]).tanh();
            state[i] = (1. - update) * candidate + update * state[i];
        }
    }
}

pub(super) fn decide(left: &str, raw: &str, right: &str, form: Form) -> Action {
    static MODEL: OnceLock<Model> = OnceLock::new();
    let model = MODEL.get_or_init(Model::load);
    let id = |c: char| c.to_ascii_lowercase() as u32;
    let adjacent =
        |a: Option<char>, b: Option<char>| a.zip(b).map_or(0, |(a, b)| bucket(id(a), id(b)));
    let mut center = model.token(1 + form as usize, 8 + shape(raw, form));
    let edges = model.token(
        adjacent(
            raw.chars().next().map(numeral_glyph),
            left.chars().next_back(),
        ),
        adjacent(
            right.chars().next(),
            raw.chars().next_back().map(numeral_glyph),
        ),
    );
    for (x, edge) in center.iter_mut().zip(edges) {
        *x += edge;
    }
    let forward = model.side(0, left.chars().rev(), &center);
    let backward = model.side(1, right.chars(), &center);
    let score = |i: usize| {
        let row = &model.output[i * 2 * HID..][..2 * HID];
        model.bias[i] + dot(&row[..HID], &forward) + dot(&row[HID..], &backward)
    };
    let keep = score(0) + model.keep_offset;
    let number = score(1);
    let time = score(2);
    if keep >= number.max(time) || (number - time).abs() <= model.rival_margin {
        Action::Keep
    } else if number >= time {
        Action::Number
    } else {
        Action::Time
    }
}
