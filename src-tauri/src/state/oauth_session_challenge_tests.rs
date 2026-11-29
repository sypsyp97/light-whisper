use super::OAuthSessionState;

#[test]
fn matching_pending_challenge_claims_its_login_owner() {
    let state = OAuthSessionState::<String>::default();
    let login = state.begin_login();
    let operation = login.token();

    assert_eq!(
        state.publish_challenge(operation, "device-auth\0USER-CODE"),
        Ok(true)
    );
    drop(login);
    assert!(state.snapshot_for_refresh().is_none());

    let claimed = state
        .claim_challenge("device-auth\0USER-CODE")
        .expect("matching challenge should claim its owner");
    assert_eq!(claimed.token(), operation);
    drop(claimed);
}

#[test]
fn stale_pending_challenge_is_rejected_after_logout_or_new_login() {
    let state = OAuthSessionState::<String>::default();
    let login = state.begin_login();
    assert_eq!(
        state.publish_challenge(login.token(), "device-auth\0USER-CODE"),
        Ok(true)
    );
    drop(login);

    let newer_login = state.begin_login();
    assert!(state.claim_challenge("device-auth\0USER-CODE").is_none());
    drop(newer_login);

    let login = state.begin_login();
    assert_eq!(
        state.publish_challenge(login.token(), "device-auth-2\0USER-CODE-2"),
        Ok(true)
    );
    drop(login);
    assert_eq!(state.invalidate(None, || Ok(())), Ok(true));
    assert!(state
        .claim_challenge("device-auth-2\0USER-CODE-2")
        .is_none());
}

fn publish_device(state: &OAuthSessionState<String>, binding: &str) -> super::OAuthOperation {
    let issued = state.begin_login();
    let token = issued.token();
    assert_eq!(state.publish_challenge(token, binding), Ok(true));
    token
}

#[test]
fn device_cancel_before_claim_preserves_session_and_denies_late_writes() {
    let state = OAuthSessionState::default();
    state.restore(Some("previous".to_owned()));
    let operation = publish_device(&state, "issued");
    assert!(!state.cancel_challenge("wrong"));
    assert!(state.cancel_challenge("issued"));
    assert!(!state.cancel_challenge("issued"));
    assert!(state.claim_challenge("issued").is_none());
    let (_, saved) = state.snapshot_for_refresh().expect("refresh released");
    assert_eq!(saved, "previous");
    assert_eq!(
        state.commit(operation, "stale".into(), |_| panic!("stale write")),
        Ok(false)
    );
}

#[test]
fn device_cancel_dropping_claimed_guard_releases_refresh() {
    let state = OAuthSessionState::default();
    state.restore(Some("previous".to_owned()));
    let operation = publish_device(&state, "issued");
    let claimed = state.claim_challenge("issued").unwrap();
    assert!(state.claim_challenge("issued").is_none());
    assert!(state.snapshot_for_refresh().is_none());
    drop(claimed);
    assert!(!state.cancel_challenge("issued"));
    assert!(state.claim_challenge("issued").is_none());
    assert_eq!(state.snapshot_for_refresh().unwrap().1, "previous");
    assert_eq!(
        state.commit(operation, "stale".into(), |_| panic!("stale write")),
        Ok(false)
    );
}

#[tokio::test(start_paused = true)]
async fn device_cancel_wakes_inflight_future_for_cancel_logout_and_supersession() {
    #[derive(Clone, Copy, Debug)]
    enum Action {
        Cancel,
        Logout,
        MatchingLogout,
        Supersede,
    }
    for action in [
        Action::Cancel,
        Action::Logout,
        Action::MatchingLogout,
        Action::Supersede,
    ] {
        let state = OAuthSessionState::default();
        state.restore(Some("previous".to_string()));
        let operation = publish_device(&state, "first");
        let mut claimed = state.claim_challenge("first").unwrap();
        let (entered, entry) = tokio::sync::oneshot::channel();
        let (hold, dropped) = tokio::sync::oneshot::channel::<()>();
        let wait = async {
            claimed
                .until_cancelled(async move {
                    entered.send(()).unwrap();
                    let _resource = hold;
                    std::future::pending::<Result<(), String>>().await
                })
                .await
        };
        let act = async {
            entry.await.unwrap();
            match action {
                Action::Cancel => {
                    assert!(state.cancel_challenge("first"));
                }
                Action::Logout => {
                    assert_eq!(state.invalidate(None, || Ok(())), Ok(true));
                }
                Action::MatchingLogout => {
                    assert_eq!(
                        state.invalidate_matching(|s| s == "previous", |_| Ok(())),
                        Ok(Some("previous".into()))
                    );
                }
                Action::Supersede => {
                    publish_device(&state, "replacement");
                }
            }
        };
        let (result, ()) = tokio::time::timeout(std::time::Duration::from_secs(1), async {
            tokio::join!(wait, act)
        })
        .await
        .unwrap_or_else(|_| panic!("{action:?} failed to wake held request"));
        assert!(result.is_err());
        assert!(dropped.await.is_err(), "request resource still held");
        drop(claimed);
        assert_eq!(
            state.commit(operation, "stale".into(), |_| panic!("stale write")),
            Ok(false)
        );
        assert!(!state.cancel_challenge("first"));
        match action {
            Action::Logout | Action::MatchingLogout => assert!(state.read().is_none()),
            Action::Cancel | Action::Supersede => {
                assert_eq!(state.read().as_deref(), Some("previous"))
            }
        }
        if matches!(action, Action::Supersede) {
            assert!(state.claim_challenge("replacement").is_some());
        }
        let mut fresh = state.begin_login_after_refresh().await;
        assert_eq!(fresh.until_cancelled(async { Ok(7) }).await, Ok(7));
        assert_eq!(
            state.commit(fresh.token(), "new".into(), |_| Ok(())),
            Ok(true)
        );
        drop(fresh);
        assert_eq!(state.snapshot_for_refresh().unwrap().1, "new");
    }
}

#[tokio::test(start_paused = true)]
async fn device_cancel_between_claim_and_poll_is_observed_and_clean_drop_preserves_replacement() {
    let state = OAuthSessionState::<String>::default();
    publish_device(&state, "first");
    let mut old = state.claim_challenge("first").unwrap();
    assert!(state.cancel_challenge("first"));
    publish_device(&state, "replacement");
    assert!(!state.cancel_challenge("first"));
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(1),
        old.until_cancelled(std::future::pending::<Result<(), String>>()),
    )
    .await
    .expect("cancellation predating first poll must be observed");
    assert!(result.is_err());
    drop(old);
    let mut active = state.claim_challenge("replacement").unwrap();
    assert_eq!(active.until_cancelled(async { Ok(42) }).await, Ok(42));
    assert_eq!(
        state.commit(active.token(), "new".into(), |_| Ok(())),
        Ok(true)
    );
}

#[test]
fn device_cancel_only_winning_operation_can_publish_or_claim() {
    let state = OAuthSessionState::<String>::default();
    let stale = state.begin_login();
    let active = state.begin_login();
    assert_eq!(state.publish_challenge(active.token(), ""), Ok(false));
    assert_eq!(state.publish_challenge(active.token(), "winner"), Ok(true));
    assert_eq!(state.publish_challenge(stale.token(), "stale"), Ok(false));
    drop(stale);
    drop(active);
    assert!(state.claim_challenge("wrong").is_none());
    assert!(state.claim_challenge("stale").is_none());
    assert!(state.claim_challenge("winner").is_some());
}

#[test]
fn device_cancel_disallows_progress_after_publication_or_commit_without_an_active_owner() {
    let state = OAuthSessionState::<String>::default();
    let issued = state.begin_login();
    let operation = issued.token();
    assert_eq!(state.publish_challenge(operation, "winner"), Ok(true));
    drop(issued);
    assert_eq!(state.publish_challenge(operation, "overwrite"), Ok(false));
    assert_eq!(
        state.record_login_progress(operation, || panic!("finished issuance wrote progress")),
        Ok(false)
    );
    let claimed = state.claim_challenge("winner").unwrap();
    assert_eq!(
        state.commit(operation, "saved".into(), |_| Ok(())),
        Ok(true)
    );
    assert_eq!(state.publish_challenge(operation, "late"), Ok(false));
    assert_eq!(
        state.record_login_progress(operation, || panic!("completed login wrote progress")),
        Ok(false)
    );
    drop(claimed);
    assert_eq!(state.snapshot_for_refresh().unwrap().1, "saved");
}
