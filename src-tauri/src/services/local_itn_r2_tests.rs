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
