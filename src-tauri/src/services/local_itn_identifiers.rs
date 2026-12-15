use std::borrow::Cow;
use std::sync::LazyLock;

use regex::{Captures, Regex};

use super::{
    local_itn_guard::{integer, is_number},
    number_format,
};

const PROTECTED: &str = r"`[^`\r\n]+`|(?i:https?://)[^\s，。！？；、]+|(?:[[:alnum:]_.-]+[/\\])+[[:alnum:]_.@+-]+|(?:[[:alnum:]_.-]+@)[[:alnum:]_.+-]+|[[:alnum:]_.-]+_(?:[[:alnum:]_.-]+)|(?i:[[:alnum:]_.-]+\.(?:exe|apk|zip|json|txt|dll|wav|msi|tar|gz|gguf))|(?:[[:alpha:]_][[:alnum:]_-]*\.)+[[:alpha:]_][[:alnum:]_-]*";
const ZH: &str = "[零〇一二两三四五六七八九十百千万亿]+";
const EN_DIGIT: &str = "zero|one|two|three|four|five|six|seven|eight|nine";
const DE_DIGIT: &str = "null|eins|ein|zwei|drei|vier|fünf|sechs|sieben|acht|neun";
const EN_CARDINAL: &str =
    "ten|eleven|twelve|thirteen|fourteen|fifteen|sixteen|seventeen|eighteen|nineteen|twenty";
const DE_CARDINAL: &str =
    "zehn|elf|zwölf|dreizehn|vierzehn|fünfzehn|sechzehn|siebzehn|achtzehn|neunzehn|zwanzig";
const AFFIX: &str = r"(?i:pro[ \t]*max|pro|mini|plus|ultra)";
const BRANDS: &[&str] = &["iphone", "爱疯", "ipad", "pixel", "galaxy", "macbook"];
const SEPARATOR: &str = r"[ \t]*(?:[.点點]|(?i:point|dot|punkt))[ \t]*";
const CONTEXT: &str = r"(?i:(?:软件|固件|系统)?版本(?:号|字段|前缀)?|固件号|software version|firmware version|softwareversion|firmwareversion|versionsnummer|version|release)";
const TECH: &str = r"(?i:USB|HDMI|TLS|Python|Windows|Wi-Fi|UTF|IPv|SHA|RS)";

static PROTECTED_SPANS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(PROTECTED).expect("valid protected ITN patterns"));
static SEPARATORS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(SEPARATOR).expect("valid version divider"));
static PATTERNS: LazyLock<Regex> = LazyLock::new(|| {
    let digit = format!("(?i:{EN_DIGIT}|{DE_DIGIT})");
    let number = format!(
        r"(?:[0-9]+|{ZH}|(?i:{EN_CARDINAL}|{DE_CARDINAL})|{digit}(?:[ \t]+{digit}){{0,5}})"
    );
    let value = format!(r"{number}(?:{SEPARATOR}{number}){{1,4}}");
    let revision = format!(r"(?:[ \t]*-?(?i:rc|beta|alpha|r)[ \t]*\.?[ \t]*{number})?");
    let phone = r"(?i:(?:艾克斯|叉|x)(?:[ \t]*(?:艾斯|s|r))?)";
    let badge = r"(?P<badge>奥迪[ \t]*Q|问界[ \t]*M)[ \t]*(?P<badge_digit>[一二三四五六七八九1-9])";
    Regex::new(&format!(
        r"(?P<protected>{PROTECTED})|{badge}|(?P<phone>(?i:iphone|爱疯)[ \t]*(?P<phone_model>{phone}|{number})(?:[ \t]*(?P<phone_suffix>{AFFIX}))?)|(?P<device>(?P<device_name>(?i:ipad[ \t]*air|pixel|galaxy[ \t]*s|macbook[ \t]+air[ \t]*m))[ \t]*(?P<device_number>{number})(?:[ \t]*(?P<device_suffix>{AFFIX}))?)|(?P<technical>(?P<tech_name>{TECH})[ \t]*(?P<tech_number>{value}|{number}))|(?P<version>(?P<version_cue>{CONTEXT}(?:[ \t]*(?:读作|填|为|是|auf))?[ \t]*[:：]?[ \t]*[vV]?|[vV])?(?P<version_value>{value})(?P<revision>{revision}))"
    )).expect("valid typed identifier patterns")
});
static REVISION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[ \t]*(?P<label>-?(?i:rc|beta|alpha|r))(?P<separator>\.?)[ \t]*(?P<number>.+)$")
        .expect("valid version suffix")
});

fn read_number(text: &str) -> Option<String> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    if let Some(number) = integer(text, true) {
        return Some(number);
    }
    for table in [EN_CARDINAL, DE_CARDINAL] {
        if let Some(at) = table
            .split('|')
            .position(|word| text.eq_ignore_ascii_case(word))
        {
            return Some((10 + at).to_string());
        }
    }
    let read_digit = |name: &str| {
        let name = name.to_lowercase();
        let digit = match name.as_str() {
            "zero" | "oh" | "null" => '0',
            "one" | "eins" | "ein" => '1',
            "two" | "zwei" => '2',
            "three" | "drei" => '3',
            "four" | "vier" => '4',
            "five" | "fünf" => '5',
            "six" | "sechs" => '6',
            "seven" | "sieben" => '7',
            "eight" | "acht" => '8',
            "nine" | "neun" => '9',
            _ => return None,
        };
        Some(digit)
    };
    text.split_whitespace().map(read_digit).collect()
}

fn read_version(text: &str) -> Option<String> {
    let parts: Option<Vec<_>> = SEPARATORS.split(text).map(read_number).collect();
    Some(parts?.join("."))
}

fn title_affix(text: &str) -> &str {
    match text.to_ascii_lowercase().replace([' ', '\t'], "").as_str() {
        "promax" => " Pro Max",
        "pro" => " Pro",
        "plus" => " Plus",
        "mini" => " mini",
        "ultra" => " Ultra",
        _ => "",
    }
}

fn field<'a>(fields: &Captures<'a>, name: &str) -> &'a str {
    fields.name(name).map_or("", |item| item.as_str())
}

fn product(fields: &Captures<'_>) -> Option<String> {
    if fields.name("phone").is_some() {
        let model = field(fields, "phone_model");
        let badge = match model.to_ascii_lowercase().replace([' ', '\t'], "").as_str() {
            "x" | "叉" | "艾克斯" => Some("X"),
            "xs" | "叉s" | "叉艾斯" | "艾克斯s" | "艾克斯艾斯" => Some("XS"),
            "xr" | "叉r" | "艾克斯r" => Some("XR"),
            _ => None,
        };
        let model = match badge {
            Some(badge) => badge.to_owned(),
            None => read_number(model)?,
        };
        return Some(format!(
            "iPhone {model}{}",
            title_affix(field(fields, "phone_suffix"))
        ));
    }
    let name = field(fields, "device_name")
        .to_ascii_lowercase()
        .replace([' ', '\t'], "");
    let suffix = title_affix(field(fields, "device_suffix"));
    let title = match name.as_str() {
        "ipadair" => "iPad Air ",
        "pixel" if !suffix.is_empty() => "Pixel ",
        "galaxys" => "Galaxy S",
        "macbookairm" => "MacBook Air M",
        _ => return None,
    };
    Some(format!(
        "{title}{}{}",
        read_number(field(fields, "device_number"))?,
        suffix
    ))
}

fn technical(fields: &Captures<'_>, right: &str) -> Option<String> {
    let name = field(fields, "tech_name");
    let written = read_version(field(fields, "tech_number"))?;
    let join = match name.to_ascii_lowercase().as_str() {
        "utf" if matches!(written.as_str(), "8" | "16" | "32") => "-",
        "ipv" if matches!(written.as_str(), "4" | "6") => "",
        "sha" if matches!(written.as_str(), "1" | "224" | "256" | "384" | "512") => "-",
        "rs" if matches!(written.as_str(), "232" | "422" | "485") => "-",
        "windows"
            if name == "Windows"
                && matches!(written.as_str(), "7" | "8" | "8.1" | "10" | "11")
                && !["feet", "foot", "inch", "metre", "meter", "cm"]
                    .iter()
                    .any(|unit| right.trim_start().to_ascii_lowercase().starts_with(unit)) =>
        {
            " "
        }
        "usb" | "hdmi" | "tls" | "python" | "wi-fi" => " ",
        _ => return None,
    };
    Some(format!("{name}{join}{written}"))
}

fn explicit_version(fields: &Captures<'_>, inherited: bool) -> Option<String> {
    let cue = field(fields, "version_cue");
    let raw = field(fields, "version_value");
    let revision = field(fields, "revision");
    let written = read_version(raw)?;
    if cue.is_empty() && !inherited && (revision.is_empty() || written.matches('.').count() < 2) {
        return None;
    }
    if revision.is_empty() {
        return Some(format!("{cue}{written}"));
    }
    // Keep the spelling, case, dash and optional dot of the release marker.
    let fields = REVISION.captures(revision.trim_start())?;
    let leading = &revision[..revision.len() - revision.trim_start().len()];
    Some(format!(
        "{cue}{written}{leading}{}{}{}",
        field(&fields, "label"),
        field(&fields, "separator"),
        read_number(field(&fields, "number"))?
    ))
}

fn next_brand(text: &str) -> bool {
    BRANDS.iter().any(|name| {
        text.get(..name.len())
            .is_some_and(|value| value.eq_ignore_ascii_case(name))
    })
}

fn joins_versions(text: &str) -> bool {
    matches!(
        text.trim(),
        "和" | "与" | "及" | "、" | "and" | "und" | "or" | "oder" | "/"
    )
}

pub(super) fn normalize(source: &str) -> Cow<'_, str> {
    let mut output = String::new();
    let mut copied = 0;
    let mut product_end = None;
    let mut version_end = None;
    for fields in PATTERNS.captures_iter(source) {
        if fields.name("protected").is_some() {
            continue;
        }
        let span = fields.get(0).expect("full identifier");
        let left = &source[..span.start()];
        let right = &source[span.end()..];
        let adjacent = product_end == Some(span.start());
        if !adjacent && left.ends_with(|c: char| c.is_ascii_alphanumeric() || "_/@".contains(c)) {
            continue;
        }
        let device = fields.name("phone").is_some() || fields.name("device").is_some();
        let next_device = device && next_brand(right);
        if !next_device
            && right.starts_with(|c: char| c.is_ascii_alphanumeric() || "_/@".contains(c))
            || right.starts_with(|c: char| "点點".contains(c))
        {
            continue;
        }
        let replacement = if device {
            let label = product(&fields);
            if label.is_some() {
                product_end = Some(span.end());
            }
            label
        } else if let Some(badge) = fields.name("badge") {
            if left.ends_with('.')
                || right.starts_with(is_number)
                || right.strip_prefix('.').is_some_and(|s| {
                    s.starts_with(|c: char| c.is_ascii_alphabetic() || is_number(c))
                })
            {
                continue;
            }
            let series = badge.as_str().replace([' ', '\t'], "");
            read_number(field(&fields, "badge_digit")).map(|digit| format!("{series}{digit}"))
        } else if fields.name("technical").is_some() {
            technical(&fields, right)
        } else {
            let inherited = version_end.is_some_and(|at| joins_versions(&source[at..span.start()]));
            let label = explicit_version(&fields, inherited);
            if label.is_some() {
                version_end = Some(span.end());
            }
            label
        };
        if let Some(replacement) = replacement {
            if adjacent || replacement != span.as_str() {
                output.push_str(&source[copied..span.start()]);
                if adjacent {
                    output.push(' ');
                }
                output.push_str(&replacement);
                copied = span.end();
            }
        }
    }
    if copied == 0 {
        Cow::Borrowed(source)
    } else {
        output.push_str(&source[copied..]);
        Cow::Owned(output)
    }
}

pub(super) fn same_protected(source: &str, candidate: &str) -> bool {
    let pieces = |text| PROTECTED_SPANS.find_iter(text).map(|span| span.as_str());
    pieces(source).eq(pieces(candidate))
}

pub(super) fn fallback(text: &str) -> String {
    let mut written = String::new();
    let mut at = 0;
    for span in PROTECTED_SPANS.find_iter(text) {
        written.push_str(&number_format::format_numbers(&text[at..span.start()]));
        written.push_str(span.as_str());
        at = span.end();
    }
    written.push_str(&number_format::format_numbers(&text[at..]));
    written
}
