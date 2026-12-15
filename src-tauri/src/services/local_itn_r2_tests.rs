use super::{local_itn::prepare_with, local_itn_guard::accepts};
use std::{future::ready, time::Duration};

#[tokio::test]
async fn explicit_product_and_version_rewrites_reach_output() {
    for (source, candidate) in [
        ("换成iphone叉吧", "换成iPhone X吧"),
        ("iphone x s", "iPhone XS"),
        ("USB三点二、UTF八和IPv六", "USB 3.2、UTF-8和IPv6"),
        (
            "firmware version one point zero eight",
            "firmware version 1.08",
        ),
        ("Version eins Punkt null acht", "Version 1.08"),
        ("iphone十九pro", "iPhone 19 Pro"),
        (
            "iphone叉iphone x siphone19pro",
            "iPhone X iPhone XS iPhone 19 Pro",
        ),
        ("选iphone叉、iphone十九pro吧", "选iPhone X、iPhone 19 Pro吧"),
        ("版本一点八点四r二", "版本1.8.4r2"),
        (
            "请调到一点八，版本号读作一点八点四r二。",
            "请调到1.8，版本号读作1.8.4r2。",
        ),
        ("版本一点零八点零四r二", "版本1.08.04r2"),
        ("晚上十点到十一点买五元", "22:00到23:00买5元"),
    ] {
        assert!(accepts(source, candidate), "{source} => {candidate}");
        let output = prepare_with(
            source,
            true,
            Duration::from_secs(1),
            ready(Some(candidate.into())),
        )
        .await;
        assert_eq!(output, candidate, "{source}");
    }
}

#[test]
fn source_literals_and_values_bound_each_replacement() {
    for (source, candidate) in [
        ("换成iphone叉吧", "换成iPhone XS吧"),
        ("换成叉吧", "换成iPhone X吧"),
        ("iphone十九pro", "iPhone 18 Pro"),
        ("选iphone叉、iphone十九pro吧", "iPhone X、iPhone 19 Pro吧"),
        ("选iphone叉、iphone十九pro吧", "选iPhone XiPhone 19 Pro吧"),
        ("选iphone叉、iphone十九pro吧", "选iPhone X、iPhone 19 Pro"),
        ("版本一点八点四r二", "版本1.8.4r3"),
        ("版本一点八点四r二", "版本1..8.4r2"),
        ("版本一点零八点零四r二", "版本1.8.4r2"),
        ("版本一点八甲点四r二", "版本1.8.4r2"),
        ("pkg@1.8.4r2", "pkg@1.8.4r3"),
        (
            "https://example.org/版本一点八点四/iphone19pro.apk",
            "https://example.org/版本1.8点四/iphone19pro.apk",
        ),
        (
            "https://example.org/iphone/x",
            "https://example.org/iPhone X",
        ),
    ] {
        assert!(!accepts(source, candidate), "{source} => {candidate}");
    }
}

#[tokio::test]
async fn written_urls_and_package_names_survive_proposed_rewrites() {
    for source in [
        "https://example.org/iphone/x",
        "pkg@1.8.4r2",
        "https://example.org/版本一点八点四/iphone19pro.apk",
    ] {
        let output = prepare_with(
            source,
            true,
            Duration::from_secs(1),
            ready(Some("iPhone X".into())),
        )
        .await;
        assert_eq!(output, source);
    }
}

const AMBIGUOUS: &[(&str, &str)] = &[
    ("config.iphone19pro.enabled", "config.iPhone 19 Pro.enabled"),
    ("iphone19pro.rs", "iPhone 19 Pro.rs"),
    ("Move pixel one to the left.", "Move Pixel 1 to the left."),
    (
        "The windows ten feet above us are open.",
        "The windows 10 feet above us are open.",
    ),
];

#[tokio::test]
async fn ambiguous_words_and_code_identifiers_survive_fallback() {
    let mut changes = Vec::new();
    for &(source, _) in AMBIGUOUS {
        let output = prepare_with(source, true, Duration::from_secs(1), ready(None)).await;
        if output != source {
            changes.push((source, output));
        }
    }
    assert!(changes.is_empty(), "{changes:?}");
}

#[test]
fn ambiguous_word_and_code_rewrites_are_rejected() {
    let accepted: Vec<_> = AMBIGUOUS
        .iter()
        .filter(|(source, wrong)| accepts(source, wrong))
        .collect();
    assert!(accepted.is_empty(), "{accepted:?}");
}

#[tokio::test]
async fn unambiguous_devices_survive_scanner_fallback() {
    for (source, expected) in [
        ("Buy iphone19pro.", "Buy iPhone 19 Pro."),
        ("Windows 十一", "Windows 11"),
        ("Pixel 八 Pro", "Pixel 8 Pro"),
    ] {
        let output = prepare_with(source, true, Duration::from_secs(1), ready(None)).await;
        assert_eq!(output, expected);
        assert!(accepts(source, expected));
    }
}

#[tokio::test]
async fn vehicle_badges_follow_the_enabled_route() {
    let source = "宝马叉六，奥迪Q五，奥迪Q三，问界M九，奥迪 Q 五，奥迪 Q 七，奥迪 Q 八。";
    let canonical = "宝马X6，奥迪Q5，奥迪Q3，问界M9，奥迪Q5，奥迪Q7，奥迪Q8。";
    assert!(accepts(source, canonical));
    for (input, enabled, proposed, expected) in [
        (
            source,
            true,
            Some("宝马X6，奥迪Q5，奥迪Q3，问界M9，奥迪 Q 5，奥迪 Q 7，奥迪 Q 8。"),
            canonical,
        ),
        (source, false, Some(canonical), source),
        ("奥迪 Q 五", true, Some("奥迪 Q 5"), "奥迪Q5"),
        ("奥迪 Q 五", true, Some("奥迪 Q5"), "奥迪Q5"),
        ("奥迪 Q 5", true, Some("奥迪 Q 5"), "奥迪Q5"),
        ("奥迪 Q 五.", true, None, "奥迪Q5."),
        ("奥迪 Q 一", true, None, "奥迪Q1"),
        ("问界\tM\t九", true, None, "问界M9"),
    ] {
        let out = prepare_with(
            input,
            enabled,
            Duration::from_secs(1),
            ready(proposed.map(String::from)),
        )
        .await;
        assert_eq!(out, expected);
    }
}

#[tokio::test]
async fn vehicle_badges_preserve_outside_scope() {
    for input in [
        "https://example.org/奥迪Q五",
        "奥迪 Q 55",
        "奥迪 Q 5.2",
        "奔驰 Q 五",
        "奥迪 Q 五十",
        "奥迪 Q 五.5",
        "config.奥迪Q五.enabled",
        "config.奥迪Q五",
        "奥迪Q五.txt",
    ] {
        assert_eq!(super::local_itn_identifiers::normalize(input), input);
    }
}

#[test]
fn vehicle_badges_preserve_each_edit() {
    let source = "我选奥迪 Q 五。";
    // Same 16 candidates as formal/itn-badges/BadgeEdits.tla.
    for prefix in ["我选", "他选"] {
        for brand in ["奥迪", "宝马"] {
            for letter in ["Q", "X"] {
                for digit in [5, 7] {
                    let candidate = format!("{prefix}{brand}{letter}{digit}。");
                    assert_eq!(
                        accepts(source, &candidate),
                        candidate == "我选奥迪Q5。",
                        "{candidate}"
                    );
                }
            }
        }
    }
}
