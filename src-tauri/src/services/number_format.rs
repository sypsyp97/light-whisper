use text_processing_rs::itn::zh::cardinal::{is_zh_numeral, zh_digit, zh_to_number};

#[path = "number_format/gate.rs"]
mod gate;
use gate::{decide, Action, Form};

// These are complete words in which a numeral has a lexical meaning. Match on the
// original text so that, for example, 十二生肖 and 十二个生肖摆件 remain distinct.
pub(super) const FIXED_WORDS: &[&str] = &[
    "一共",
    "一般",
    "一下",
    "一直",
    "一旦",
    "一定",
    "一起",
    "一切",
    "一并",
    "一律",
    "一致",
    "一样",
    "一边",
    "一方面",
    "一点儿",
    "一点也",
    "一点都",
    "一会儿",
    "一模一样",
    "一心一意",
    "一举两得",
    "一五一十",
    "万一",
    "三心二意",
    "十二生肖",
    "七上八下",
    "三文鱼",
    "五花肉",
    "五花八门",
    "四面八方",
    "三三两两",
    "二氧化碳",
    "一氧化碳",
    "二十四节气",
    "四书五经",
    "九牛一毛",
    "三角形",
    "三角函数",
    "五十步笑百步",
    "零件",
    "一个劲",
];

fn numeral(c: char) -> bool {
    is_zh_numeral(c) || c == '幺'
}

fn run_len(text: &str) -> usize {
    text.find(|c| !numeral(c)).unwrap_or(text.len())
}

fn digits(text: &str) -> Option<String> {
    if text.is_empty() {
        return None;
    }
    text.chars()
        .map(|c| {
            let value = if c == '幺' { 1 } else { zh_digit(c)? };
            char::from_digit(value as u32, 10)
        })
        .collect()
}

fn identifier(left: &str, right: &str, count: usize) -> bool {
    (count == 4 && right.starts_with('年'))
        || [
            "编号",
            "号码",
            "尾号",
            "工号",
            "代码",
            "序列号",
            "验证码",
            "编号是",
            "号码是",
            "尾号是",
        ]
        .iter()
        .any(|cue| left.ends_with(cue))
}

fn cardinal(text: &str) -> Option<i64> {
    // 一千二 and 一百二 can imply an omitted scale. Preserve the complete
    // expression rather than using the literal parser's value for that reading.
    let mut end = text.chars().rev();
    if end.next().and_then(zh_digit).is_some_and(|v| v != 0)
        && end.next().is_some_and(|c| "百佰千仟万萬亿億".contains(c))
    {
        return None;
    }
    // Repeated unscaled digits denote an identifier or an approximation;
    // the caller handles an explicitly identified digit sequence separately.
    if text.chars().nth(1).is_some() && text.chars().all(|c| zh_digit(c).is_some() || c == '幺') {
        return None;
    }
    zh_to_number(text)
}

struct Candidate<'a> {
    integer: &'a str,
    fraction: &'a str,
    form: Form,
    end: usize,
}

fn candidate(input: &str) -> Candidate<'_> {
    let n = run_len(input);
    let integer = &input[..n];
    let Some(rest) = input[n..].strip_prefix(['点', '點']) else {
        return Candidate {
            integer,
            fraction: "",
            form: Form::Integer,
            end: n,
        };
    };
    let m = run_len(rest);
    let fraction = &rest[..m];
    let after = &rest[m..];
    let (form, suffix) = if m == 0 {
        (Form::Hour, 0)
    } else if after.starts_with('分') {
        (Form::PointFen, '分'.len_utf8())
    } else if after.starts_with('刻') {
        (Form::Decimal, '刻'.len_utf8())
    } else {
        (Form::Decimal, 0)
    };
    Candidate {
        integer,
        fraction,
        form,
        end: input.len() - after.len() + suffix,
    }
}

fn arabic_digit(c: char) -> bool {
    c.is_ascii_digit() || ('０'..='９').contains(&c)
}

fn number_piece(c: char) -> bool {
    arabic_digit(c) || numeral(c)
}

fn joined_numeric_expression(left: &str, right: &str) -> bool {
    left.ends_with(arabic_digit)
        || right.starts_with(arabic_digit)
        || (left.ends_with(['点', '點'])
            && left.trim_end_matches(['点', '點']).ends_with(number_piece))
        || right.starts_with(['点', '點'])
        || left
            .strip_suffix(['.', '．'])
            .is_some_and(|s| s.ends_with(number_piece))
        || right
            .strip_prefix(['.', '．'])
            .is_some_and(|s| s.starts_with(number_piece))
}

// A second formatting pass must see the same evidence for a previously
// retained candidate. Adjacent numbers change spelling, and converting H点M分
// can also remove the trailing 分. Keep only the intervening clause text.
fn gate_context<'a>(left: &'a str, right: &'a str) -> (&'a str, &'a str) {
    const WINDOW: usize = 10;
    let boundary = |c| number_piece(c) || "。！？!?，,；;：:\n\r".contains(c);
    let mut start = left.len();
    for (at, c) in left.char_indices().rev().take(WINDOW + 1) {
        if boundary(c) {
            start = at + c.len_utf8();
            if number_piece(c) && left[start..].starts_with('分') {
                start += '分'.len_utf8();
            }
            break;
        }
        start = at;
    }
    let end = right
        .char_indices()
        .take(WINDOW + 1)
        .find(|(_, c)| boundary(*c))
        .map_or(right.len(), |(at, _)| at);
    (&left[start..], &right[..end])
}

fn starts_with_counter(right: &str) -> bool {
    right.starts_with(|c: char| {
        "个個本台分天条件次箱克元人号號米岁歲份步间間辆處处张張颗顆段行朵年只块秒层層倍套组組项項页頁章节節片笔枚根集席票度罐包盏瓶斤款折楼樓月日时時周吨户戶册首位篇盘盤名封把双雙".contains(c)
    })
}

// A numeral inside a name or a word is not by itself evidence of a count.
// Require a counter, an explicit numeric slot, or a standalone utterance.
pub(super) fn integer_slot(left: &str, right: &str) -> bool {
    let left = left.trim_end();
    let right = right.trim_start();
    let counter = starts_with_counter(right);
    let unit = [
        "公斤", "公里", "厘米", "毫米", "千米", "毫升", "小时", "微秒", "万亿",
    ]
    .iter()
    .any(|s| right.starts_with(s));
    let cue = [
        "第",
        "共",
        "有",
        "剩",
        "约",
        "為",
        "为",
        "达到",
        "等于",
        "编号",
        "型号",
        "版本",
        "苹果",
        "小米",
        "华为",
        "数量是",
        "总数是",
        "答案是",
    ]
    .iter()
    .any(|s| left.ends_with(s));
    let device = left
        .rsplit(|c: char| !c.is_ascii_alphabetic())
        .next()
        .unwrap_or("");
    let model_prefix = ["iphone", "pixel", "rtx", "galaxy"]
        .iter()
        .any(|s| device.eq_ignore_ascii_case(s));
    let suffix = right
        .split(|c: char| !c.is_ascii_alphabetic())
        .next()
        .unwrap_or("");
    let model_suffix = [
        "pro", "max", "ultra", "plus", "mini", "gb", "kg", "mb", "tb",
    ]
    .iter()
    .any(|s| suffix.eq_ignore_ascii_case(s));
    let edge = |s: &str| {
        s.is_empty()
            || s.chars()
                .all(|c| "。！？!?，,；;：:、.（）()「」“”".contains(c))
    };
    counter || unit || cue || model_prefix || model_suffix || (edge(left) && edge(right))
}

fn clock_minute(text: &str) -> Option<i64> {
    let minute = if text.chars().count() <= 2 {
        digits(text)
            .and_then(|s| s.parse().ok())
            .or_else(|| cardinal(text))?
    } else {
        cardinal(text)?
    };
    (minute < 60).then_some(minute)
}

fn clock_anchor(left: &str) -> bool {
    [
        "凌晨",
        "清晨",
        "早上",
        "上午",
        "中午",
        "下午",
        "傍晚",
        "晚上",
        "半夜",
        "今早",
        "明早",
        "今晚",
        "昨晚",
        "明晚",
        "闹钟设在",
        "闹钟定在",
        "时间是",
        "时间为",
    ]
    .iter()
    .any(|cue| left.ends_with(cue))
}

fn implicit_clock(left: &str, right: &str) -> bool {
    let event = [
        "出发", "到站", "发车", "到场", "开会", "集合", "起床", "下班", "开门", "关门", "见面",
    ];
    let countdown = right
        .strip_prefix("还有")
        .or_else(|| right.strip_prefix("还剩"))
        .is_some_and(|s| {
            let duration: String = s
                .chars()
                .take_while(|c| !"。，；！？,.!?".contains(*c))
                .take(8)
                .collect();
            ["分钟", "小时", "秒"].iter().any(|u| duration.contains(u))
        });
    event.iter().any(|e| right.starts_with(e))
        || countdown
        || (clock_anchor(left)
            && (right.is_empty()
                || right.starts_with("开始")
                || right.starts_with("结束")
                || right.starts_with(|c: char| "。！？!?，,；;".contains(c))))
}

fn replacement(left: &str, raw: &str, part: &Candidate<'_>, right: &str) -> Option<String> {
    if joined_numeric_expression(left, right)
        || left.ends_with("分之")
        || right.starts_with("分之")
        || (part.form == Form::PointFen && right.starts_with('之'))
    {
        return None;
    }
    if part.form == Form::Integer {
        let count = part.integer.chars().count();
        if count > 1 && identifier(left, right, count) {
            if let Some(serial) = digits(part.integer) {
                return Some(serial);
            }
        }
    }
    let value = cardinal(part.integer)?;
    if raw.ends_with('刻') {
        let quarter = cardinal(part.fraction)?;
        return (value < 24 && (1..=3).contains(&quarter))
            .then(|| format!("{value}:{:02}", quarter * 15));
    }
    // A tens unit after 点 is the spoken minute count in 上午九点十五.
    // Decimal fractional digits are spoken individually.
    if part.form == Form::Decimal
        && (implicit_clock(left, right)
            || (clock_anchor(left) && part.fraction.contains(['十', '拾'])))
    {
        let minute = clock_minute(part.fraction)?;
        return (value < 24).then(|| format!("{value}:{minute:02}"));
    }
    let (before, after) = gate_context(left, right);
    if part.form == Form::Integer && !integer_slot(before, after) {
        return None;
    }
    // Without an explicit count, 一 + classifier often just introduces a noun.
    // Reuse the scanner's classifier inventory so each new classifier receives
    // the same protection.
    if raw == "一" && starts_with_counter(after.trim_start()) {
        let counted = [
            "共",
            "共计",
            "合计",
            "总计",
            "总共",
            "盘点",
            "清点",
            "点验",
            "核定",
            "剩下",
            "剩余",
            "还剩",
            "仅剩",
            "只剩",
            "只有",
            "恰好",
            "正好",
            "计数为",
            "次数为",
            "数量为",
            "数量是",
            "总数是",
        ]
        .iter()
        .any(|cue| before.ends_with(cue));
        let scored = after.starts_with('分')
            && ["得了", "扣了", "拿了"]
                .iter()
                .any(|cue| before.ends_with(cue));
        if !counted && !scored {
            return None;
        }
    }
    // 一点 is also a degree word. Admit an hour reading only with affirmative
    // time evidence. This covers unfamiliar motion verbs without listing them.
    if part.form == Form::Hour && value == 1 {
        let timed = clock_anchor(before)
            || after.starts_with(['钟', '鐘'])
            || (before.is_empty() && implicit_clock(before, after));
        let nearby: String = after.chars().take(10).collect();
        if !timed
            || ["也没", "都没", "也不", "都不", "也无", "都无"]
                .iter()
                .any(|negative| nearby.contains(negative))
        {
            return None;
        }
    }
    let action = decide(before, raw, after, part.form);
    match (part.form, action) {
        (Form::Integer, Action::Number) => Some(value.to_string()),
        (Form::Hour, Action::Time) if value < 24 => Some(format!("{value}点")),
        (Form::PointFen, Action::Time)
            if value < 24 && !right.starts_with(['钟', '鐘', '贝', '貝', '米']) =>
        {
            Some(format!("{value}:{:02}", clock_minute(part.fraction)?))
        }
        (Form::Decimal | Form::PointFen, Action::Number) => {
            let frac = digits(part.fraction)?;
            let unit = if part.form == Form::PointFen {
                "分"
            } else {
                ""
            };
            Some(format!("{value}.{frac}{unit}"))
        }
        _ => None,
    }
}

pub(crate) fn format_numbers(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    let mut cursor = 0;
    while let Some(offset) = text[cursor..].find(numeral) {
        let start = cursor + offset;
        let input = &text[start..];
        if let Some(word) = FIXED_WORDS.iter().find(|w| input.starts_with(**w)) {
            cursor = start + word.len();
            continue;
        }
        let part = candidate(input);
        cursor = start + part.end;
        if let Some(rendered) =
            replacement(&text[..start], &text[start..cursor], &part, &text[cursor..])
        {
            out.push_str(&text[copied..start]);
            out.push_str(&rendered);
            copied = cursor;
        }
    }
    out.push_str(&text[copied..]);
    out
}
