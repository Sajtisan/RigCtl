use std::{future::Future, time::Duration};

/// Drop the entire scenario on timeout, including both sides of `join!`.
pub async fn bounded<T>(contract: &str, scenario: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(5), scenario)
        .await
        .unwrap_or_else(|_| panic!("{contract}: exceeded five-second test deadline"))
}
