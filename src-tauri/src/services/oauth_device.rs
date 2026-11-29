use std::time::Duration;
use tokio::time::Instant;

/// Wait for the provider's polling interval and limit the entire HTTP request,
/// including its response body, to the remaining lifetime of this challenge.
pub(super) async fn next_poll_timeout(
    deadline: Instant,
    delay: Duration,
    http_timeout: Duration,
) -> Option<Duration> {
    tokio::time::sleep(delay.min(deadline.saturating_duration_since(Instant::now()))).await;
    let remaining = deadline.saturating_duration_since(Instant::now());
    (!remaining.is_zero()).then(|| remaining.min(http_timeout))
}
