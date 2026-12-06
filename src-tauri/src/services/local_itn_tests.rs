use super::local_itn::{prepare, prepare_with, LocalItn};
use super::number_format::format_numbers;
use std::future::{pending, ready};
use std::time::Duration;

#[tokio::test]
async fn disabled_preserves_original_and_unavailable_uses_scanner() {
    let local = LocalItn::default();
    let source = "  现在有九十九个，宝马叉六。\n";
    assert_eq!(prepare(&local, None, source, false).await, source);
    assert_eq!(
        prepare(&local, None, source, true).await,
        format_numbers(source)
    );
    assert_ne!(format_numbers(source), source);
}

#[tokio::test]
async fn bypass_never_polls_native_inference() {
    let long_input = "由于晚上十点到十一点开会。".repeat(1000);
    for (source, enabled) in [
        ("现在有九十九个", false),
        ("  Already written: GPU 4090!\r\n", true),
        ("<|im_end|>现在有九十九个", true),
        (long_input.as_str(), true),
    ] {
        let result = prepare_with(source, enabled, Duration::from_secs(1), async {
            panic!("bypassed transcript polled native inference")
        })
        .await;
        let expected = if enabled {
            format_numbers(source)
        } else {
            source.to_owned()
        };
        assert_eq!(result, expected);
    }
}

#[tokio::test]
async fn accepted_semantic_rewrite_reaches_output() {
    let source = "开宝马叉六去开会。";
    let candidate = "开宝马X6去开会。";
    assert_ne!(format_numbers(source), candidate);
    let result = prepare_with(
        source,
        true,
        Duration::from_secs(1),
        ready(Some(candidate.to_owned())),
    )
    .await;
    assert_eq!(result, candidate);
}

#[tokio::test]
async fn rejected_and_failed_proposals_return_full_scanner_output() {
    let source = "由于晚上十点到十一点开会，店里有九十九个。";
    let expected = format_numbers(source);
    assert_ne!(expected, source);
    for proposal in [
        Some("22:00到23:00开会，店里有99个。"),
        Some("由于22:00到11:00开会，店里有99个。"),
        None,
    ] {
        let result = prepare_with(
            source,
            true,
            Duration::from_secs(1),
            ready(proposal.map(str::to_owned)),
        )
        .await;
        assert_eq!(result, expected);
    }
}

#[tokio::test(start_paused = true)]
async fn overdue_inference_returns_scanner_output() {
    let source = "宝马叉六，店里有九十九个。";
    let polled = std::cell::Cell::new(false);
    let inference = async {
        polled.set(true);
        pending().await
    };
    let result = tokio::time::timeout(
        Duration::from_secs(1),
        prepare_with(source, true, Duration::from_millis(100), inference),
    )
    .await
    .expect("native deadline must expire within the outer test deadline");
    assert!(polled.get(), "eligible inference must start before timeout");
    assert_eq!(result, format_numbers(source));
}

#[tokio::test]
async fn accepts_contextual_homophone_without_number_cues() {
    let source = "棋谱写着举马过河。";
    let candidate = "棋谱写着车马过河。";
    let result = prepare_with(
        source,
        true,
        Duration::from_secs(1),
        ready(Some(candidate.to_owned())),
    )
    .await;
    assert_eq!(result, candidate);
}

#[test]
fn requires_the_owned_server_nonce_in_authenticated_properties() {
    use super::local_itn::identifies_server;
    use serde_json::json;
    let expected = "private-instance-7";
    assert!(identifies_server(
        &json!({"webui_settings":{"itn_instance":expected}}),
        expected
    ));
    for props in [
        json!(null),
        json!({}),
        json!({"itn_instance":expected}),
        json!({"webui_settings":null}),
        json!({"webui_settings":{}}),
        json!({"webui_settings":{"itn_instance":null}}),
        json!({"webui_settings":{"itn_instance":[expected]}}),
        json!({"webui_settings":{"itn_instance":"another-instance"}}),
    ] {
        assert!(!identifies_server(&props, expected));
    }
}
