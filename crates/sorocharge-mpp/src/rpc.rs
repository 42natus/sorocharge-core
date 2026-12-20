use std::future::Future;
use std::time::Duration;

use crate::error::MppError;

pub(crate) async fn call_with_timeout<T, E>(
    timeout: Duration,
    method: &'static str,
    call: impl Future<Output = Result<T, E>>,
    map_error: impl FnOnce(E) -> MppError,
) -> Result<T, MppError> {
    tokio::time::timeout(timeout, call)
        .await
        .map_err(|_| MppError::RpcTimeout {
            method: method.to_string(),
        })?
        .map_err(map_error)
}
