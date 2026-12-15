use std::sync::LazyLock;

use regex::{Captures, Regex};
use text_processing_rs::itn::zh::cardinal::{zh_digit, zh_to_number};

use super::number_format::{integer_slot, FIXED_WORDS};

const DIGIT: &str = "[0-9零〇一二两三四五六七八九]";
const NUMBER: &str = "[0-9零〇一二两三四五六七八九十百千万亿]+";
const PERIOD: &str = "凌晨|清晨|早上|上午|今早|明早|中午|下午|傍晚|晚上|今晚|昨晚|夜里|晚间|正午|晌午|天刚亮|上半夜|前半夜|午后|明晚|后半夜|下半夜|半夜|大清早|一大早|深夜";
const JOIN: &str = "[到至–—－~～-]";
const SUFFIX: &str = "毫升|升|的平方|的立方| ?(?:XXXL|XXL|XXS|XL|XS)|乘以|除以";
const BRANDS: &str =
    "阿斯顿马丁 劳斯莱斯 兰博基尼 玛莎拉蒂 凯迪拉克 雪佛兰 雷克萨斯 英菲尼迪 保时捷
    法拉利 迈凯伦 布加迪 沃尔沃 斯巴鲁 雪铁龙 克莱斯勒 依维柯 宝马 奥迪 奔驰 大众
    丰田 本田 日产 别克 福特 现代 起亚 捷豹 路虎 林肯 宾利 铃木 三菱 马自达 标致
    菲亚特 道奇 吉普 特斯拉 比亚迪 吉利 长城 蔚来 小鹏 理想 五菱 红旗 奇瑞 长安
    哈弗 荣威 名爵 领克 极氪 问界 阿维塔 零跑 哪吒 欧拉 坦克 宝骏 江淮 东风 解放
    陕汽 福田 众泰 陆风 华晨 极狐 深蓝 智己 岚图 腾势 捷达 斯柯达 西雅特";
const IDIOMS: &str =
    "一心一意 三心二意 七上八下 十全十美 九牛一毛 一举两得 一五一十 五花八门 四面八方
    千军万马 万无一失 一毛不拔 两全其美 半斤八两 三顾茅庐 四面楚歌 五体投地 六神无主
    七嘴八舌 八面玲珑 九死一生 十拿九稳 百发百中 千方百计 万紫千红 一清二楚 一石二鸟
    三长两短 三番五次 四通八达 五光十色 六亲不认 七零八落 八仙过海 九霄云外 十恶不赦
    百思不得其解 千载难逢 万众一心 一帆风顺 一丝不苟 一鸣惊人 一针见血 一塌糊涂
    一鼓作气 一目了然 一视同仁 一知半解 一劳永逸 一脉相承 一言为定 一举一动
    一朝一夕 一来一往 一分为二 一如既往 一应俱全 一尘不染 一无所有 一唱一和
    一板一眼 一模一样 一干二净 一刀两断 一箭双雕 一落千丈 一泻千里 一日千里
    一掷千金 一诺千金 一发千钧 一呼百应 一了百了 一败涂地 一本万利 一网打尽
    一目十行 二话不说 二龙戏珠 三三两两 三头六臂 三令五申 三教九流 三思而行
    三足鼎立 三生有幸 三位一体 三纲五常 四大皆空 四平八稳 四分五裂
    四海为家 五湖四海 五颜六色 五脏六腑 六根清净 六道轮回 七情六欲 七拼八凑
    七手八脚 八面威风 八斗之才 九曲回肠 九牛二虎 十指连心 十有八九 百无聊赖
    百感交集 百折不挠 百依百顺 百花齐放 百炼成钢 千秋万代 千变万化 千真万确
    千钧一发 千篇一律 千辛万苦 万古长青 万籁俱寂 万象更新 万不得已 一二三四
    不三不四 丢三落四 推三阻四 朝三暮四 颠三倒四 说一不二 举一反三 接二连三
    数一数二 独一无二 一日三秋 一波三折 一板三眼 一国三公 一隅三反 一唱三叹
    一而再再而三 一不做二不休 三下五除二 不管三七二十一 五十步笑百步
    十万八千里 八字没一撇 二一添作五 十万火急 十之八九 一差二错 一长两短
    一高二低 三三五五 四四六六 七七八八 千千万万 万万千千 两两三三
    一了百当 一日万机 一岁三迁 一暴十寒 一传十十传百 一蟹不如一蟹
    一针一线 一草一木 一言一行 一生一世 一心一德 一遍 一两 大一 大二 大三 大四";
const SCORE_CUES: &[&str] = &[
    "评委给了",
    "这一轮得了",
    "平均分是",
    "评分是",
    "得分是",
    "只拿到",
    "打出了",
    "综合成绩是",
    "技术分是",
    "总分是",
    "扣了",
    "加了",
];

static SPANS: LazyLock<Regex> = LazyLock::new(|| {
    let mut fixed: Vec<_> = IDIOMS
        .split_whitespace()
        .chain(FIXED_WORDS.iter().copied())
        .collect();
    fixed.sort_by_key(|word| std::cmp::Reverse(word.len()));
    let fixed = fixed.join("|");
    let brands = BRANDS.split_whitespace().collect::<Vec<_>>().join("|");
    let minute = format!("半|整|一刻|{NUMBER}分");
    let hour = format!("(?:{PERIOD})?{NUMBER}点");
    let clock = format!("{hour}(?:{minute})?");
    let decimal = format!(r"{NUMBER}(?:\.点|点|\.){DIGIT}+");
    Regex::new(&format!(
        r"(?P<range>{clock}{JOIN}{clock})|(?P<qq>QQ(?:号码|号){NUMBER})|(?P<badge>(?:{brands})[叉Q]{DIGIT})|(?P<homophone>举马过河)|(?P<fixed>{fixed})|(?P<ratio>{NUMBER}比{NUMBER})|(?P<clock_with_minutes>{hour}(?:{minute}))|(?P<decimal>(?:百分之)?{decimal}(?:{SUFFIX})?)|(?P<clock>{hour})|(?P<quantity>(?:百分之)?{NUMBER}(?:{SUFFIX})?)"
    )).expect("valid ITN span pattern")
});
static CLOCK_PARTS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        "^(?P<period>{PERIOD})?(?P<hour>{NUMBER})点(?P<minute>半|整|一刻|{NUMBER}分)?$"
    ))
    .expect("valid ITN clock pattern")
});
static QUANTITY_PARTS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"^(?P<percent>百分之)?(?P<integer>{NUMBER})(?:(?:\.点|点|\.)(?P<fraction>{DIGIT}+))?(?P<suffix>{SUFFIX})?$"
    )).expect("valid ITN quantity pattern")
});

fn digits(text: &str) -> Option<String> {
    text.chars()
        .map(|c| {
            if c.is_ascii_digit() {
                Some(c)
            } else {
                char::from_digit(zh_digit(c)? as u32, 10)
            }
        })
        .collect()
}

// Require the same canonical cardinal spelling used by the training data.
// For instance 一千二 may be shorthand for either 1002 or 1200.
fn spoken(value: i64) -> String {
    const CHINESE: [char; 10] = ['零', '一', '二', '三', '四', '五', '六', '七', '八', '九'];
    if value < 10 {
        return CHINESE[value as usize].to_string();
    }
    if value < 100 {
        let mut result = String::new();
        if value >= 20 {
            result.push(CHINESE[(value / 10) as usize]);
        }
        result.push('十');
        if value % 10 != 0 {
            result.push(CHINESE[(value % 10) as usize]);
        }
        return result;
    }
    let (unit, glyph) = [
        (100_000_000, '亿'),
        (10_000, '万'),
        (1000, '千'),
        (100, '百'),
    ]
    .into_iter()
    .find(|(unit, _)| value >= *unit)
    .expect("value is at least 100");
    let rest = value % unit;
    let mut result = spoken(value / unit);
    result.push(glyph);
    if rest != 0 {
        if rest < unit / 10 {
            result.push('零');
        } else if (10..=19).contains(&rest) {
            result.push('一');
        }
        result.push_str(&spoken(rest));
    }
    result
}

pub(super) fn integer(text: &str, serial: bool) -> Option<String> {
    if let Some(digits) = digits(text) {
        let ambiguous = digits.len() == 2
            && !digits.starts_with('0')
            && text.chars().all(|c| zh_digit(c).is_some())
            && !serial;
        return (!ambiguous).then_some(digits);
    }
    if text.chars().count() > 24 {
        return None;
    }
    let normalized = text.replace('〇', "零").replace('两', "二");
    let value = zh_to_number(&normalized)?;
    (value >= 0 && spoken(value) == normalized).then(|| value.to_string())
}

struct Clock<'a> {
    period: &'a str,
    hour: u8,
    minute: u8,
    part: &'a str,
}

impl<'a> Clock<'a> {
    fn parse(text: &'a str) -> Option<Self> {
        let fields = CLOCK_PARTS.captures(text)?;
        let period = field(&fields, "period");
        let hour: u8 = integer(field(&fields, "hour"), false)?.parse().ok()?;
        let part = field(&fields, "minute");
        let minute: u8 = match part {
            "" | "整" => 0,
            "半" => 30,
            "一刻" => 15,
            _ => integer(part.strip_suffix('分')?, false)?.parse().ok()?,
        };
        (hour <= 23 && minute <= 59).then_some(Self {
            period,
            hour,
            minute,
            part,
        })
    }

    fn timestamp(&self, inherited: &str) -> String {
        let period = if self.period.is_empty() {
            inherited
        } else {
            self.period
        };
        let hour = match period {
            "凌晨" | "上半夜" | "前半夜" | "半夜" | "后半夜" | "下半夜" | "深夜"
                if self.hour == 12 =>
            {
                0
            }
            "中午" | "正午" | "晌午" if (1..=10).contains(&self.hour) => self.hour + 12,
            "下午" | "午后" if (1..=11).contains(&self.hour) => self.hour + 12,
            "傍晚" | "晚上" | "今晚" | "昨晚" | "夜里" | "晚间" | "明晚" if self.hour == 12 => {
                0
            }
            "傍晚" | "晚上" | "今晚" | "昨晚" | "夜里" | "晚间" | "明晚"
                if (1..=11).contains(&self.hour) =>
            {
                self.hour + 12
            }
            _ => self.hour,
        };
        let day = match self.period {
            "今早" | "今晚" => "今天",
            "明早" | "明晚" => "明天",
            "昨晚" => "昨天",
            _ => "",
        };
        format!("{day}{hour}:{:02}", self.minute)
    }

    fn written_hour(&self) -> String {
        let part = match self.part {
            part if part.starts_with('零') => format!("{:02}分", self.minute),
            part if part.ends_with('分') => format!("{}分", self.minute),
            part => part.to_owned(),
        };
        format!("{}{}点{part}", self.period, self.hour)
    }
}

fn field<'a>(fields: &Captures<'a>, key: &str) -> &'a str {
    fields.name(key).map_or("", |m| m.as_str())
}

fn range(text: &str) -> Option<Vec<String>> {
    let (at, join) = text
        .char_indices()
        .find(|(_, c)| "到至–—－~～-".contains(*c))?;
    let left = Clock::parse(&text[..at])?;
    let right = Clock::parse(&text[at + join.len_utf8()..])?;
    Some(vec![
        format!(
            "{}{join}{}",
            left.timestamp(""),
            right.timestamp(left.period)
        ),
        format!("{}{join}{}", left.written_hour(), right.written_hour()),
    ])
}

fn quantity(text: &str, preceding: &str, following: &str) -> Option<Vec<String>> {
    let fields = QUANTITY_PARTS.captures(text)?;
    let mut written = integer(field(&fields, "integer"), false)?;
    let fraction = field(&fields, "fraction");
    if !fraction.is_empty() {
        written.push('.');
        written.push_str(&digits(fraction)?);
    }
    let suffix = field(&fields, "suffix");
    if !field(&fields, "percent").is_empty() {
        return suffix.is_empty().then(|| vec![format!("{written}%")]);
    }
    if text == "十"
        && (following.starts_with('足')
            || following.strip_prefix('分').is_some_and(|after| {
                !after.starts_with(['钟', '贝', '米', '钱'])
                    && !SCORE_CUES.iter().any(|cue| preceding.ends_with(cue))
            }))
    {
        return None;
    }
    let numeric_context = integer_slot(preceding, following)
        || following.starts_with("英寸")
        || (text != "一" && following.starts_with('门'))
        || (text == "十" && preceding.ends_with("罗斯福"))
        || ["乘以", "除以"].iter().any(|operator| {
            preceding
                .strip_suffix(operator)
                .is_some_and(|before| before.ends_with(is_number))
        });
    if suffix.is_empty()
        && fraction.is_empty()
        && !text.is_ascii()
        && text.chars().count() == 1
        && !numeric_context
    {
        return None;
    }
    let converted = match suffix {
        "毫升" => "ml",
        "升" => "L",
        "的平方" => "²",
        "的立方" => "³",
        "乘以" if following.starts_with(is_number) => "×",
        "除以" if following.starts_with(is_number) => "÷",
        size if size.trim_start().starts_with('X')
            && !following.starts_with(|c: char| c.is_ascii_alphabetic()) =>
        {
            size.trim_start()
        }
        _ => suffix,
    };
    Some(vec![
        format!("{written}{suffix}"),
        format!("{written}{converted}"),
    ])
}

pub(super) fn is_number(c: char) -> bool {
    c.is_ascii_digit() || zh_digit(c).is_some() || "十百千万亿".contains(c)
}

fn options(fields: &Captures<'_>, left: &str, right: &str) -> Option<Vec<String>> {
    let original = fields.get(0)?.as_str();
    if fields.name("range").is_some() {
        if right.starts_with(is_number)
            || original.ends_with('分') && right.starts_with(['钟', '之'])
        {
            return None;
        }
        return range(original);
    }
    if fields.name("clock").is_some() || fields.name("clock_with_minutes").is_some() {
        if right.starts_with(is_number)
            || original.ends_with('分') && right.starts_with(['钟', '之'])
        {
            return None;
        }
        let clock = Clock::parse(original)?;
        if clock.period.is_empty() && clock.part.is_empty() {
            return (clock.hour != 1).then(|| vec![clock.written_hour()]);
        }
        if clock.period.is_empty()
            && clock.part.chars().count() == 2
            && clock.part.ends_with('分')
            && SCORE_CUES.iter().any(|cue| left.ends_with(cue))
        {
            return Some(vec![format!("{}.{}分", clock.hour, clock.minute)]);
        }
        return Some(vec![clock.timestamp(""), clock.written_hour()]);
    }
    if fields.name("quantity").is_some() || fields.name("decimal").is_some() {
        return quantity(original, left, right);
    }
    if fields.name("ratio").is_some() {
        let (left, right) = original.split_once('比')?;
        return Some(vec![format!(
            "{}比{}",
            integer(left, false)?,
            integer(right, false)?
        )]);
    }
    if fields.name("qq").is_some() {
        let number = original
            .strip_prefix("QQ号码")
            .or_else(|| original.strip_prefix("QQ号"))?;
        return Some(vec![format!("QQ {}", integer(number, true)?)]);
    }
    if fields.name("badge").is_some() && !right.starts_with(is_number) {
        let at = original.rfind(['叉', 'Q'])?;
        let badge = &original[at..];
        let (letter, number) = badge.strip_prefix('叉').map_or_else(
            || badge.strip_prefix('Q').map(|number| ('Q', number)),
            |number| Some(('X', number)),
        )?;
        return Some(vec![format!(
            "{}{letter}{}",
            &original[..at],
            digits(number)?
        )]);
    }
    if fields.name("homophone").is_some() {
        return Some(vec!["车马过河".to_owned()]);
    }
    None
}

pub(super) fn accepts(source: &str, candidate: &str) -> bool {
    if source == candidate {
        return true;
    }
    use super::local_itn_identifiers::{normalize, same_protected};
    if !same_protected(source, candidate) {
        return false;
    }
    let source = normalize(source);
    let candidate = normalize(candidate);
    if source == candidate {
        return true;
    }
    // Byte offsets mark candidate prefixes reconstructed exclusively from
    // unchanged literal slices and validated spellings of source spans.
    let mut offsets = vec![0];
    let mut previous = 0;
    for fields in SPANS.captures_iter(&source) {
        let span = fields.get(0).expect("full span");
        let literal = &source[previous..span.start()];
        let choices = options(&fields, &source[..span.start()], &source[span.end()..]);
        let mut next = Vec::new();
        for offset in offsets {
            if let Some(rest) = candidate[offset..].strip_prefix(literal) {
                for choice in std::iter::once(span.as_str())
                    .chain(choices.iter().flatten().map(String::as_str))
                {
                    if rest.starts_with(choice) {
                        next.push(offset + literal.len() + choice.len());
                    }
                }
            }
        }
        if next.is_empty() {
            return false;
        }
        next.sort_unstable();
        next.dedup();
        offsets = next;
        previous = span.end();
    }
    offsets
        .into_iter()
        .any(|at| candidate[at..] == source[previous..])
}
