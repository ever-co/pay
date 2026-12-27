// SPDX-License-Identifier: Apache-2.0
//! The transport: a token bucket sized from `economics.request_budget_per_second`, retries on
//! 429/5xx and on transport failures **with the same `Idempotency-Key`**, and the error mapping from
//! Stripe's vocabulary to [`RailError`]'s.
//!
//! The caller's idempotency key is sent on every write, on every attempt; a retry is therefore
//! the same request to Stripe, never a second charge.

use std::future::Future;
use std::time::Duration as StdDuration;

use stripe::StripeError;
use stripe_shared::{ApiErrors, ApiErrorsCode, ApiErrorsType};
use tokio::sync::Mutex;

use ever_pay_rail_api::RailError;

/// One request's worth of tokens, in micro-tokens (integer arithmetic only).
const ONE: u64 = 1_000_000;

/// A token bucket: `rate` requests per second, bursts of up to `rate`.
#[derive(Debug)]
pub(crate) struct TokenBucket {
    rate: u64,
    state: Mutex<BucketState>,
}

#[derive(Debug)]
struct BucketState {
    micro_tokens: u64,
    last: std::time::Instant,
}

impl TokenBucket {
    pub(crate) fn new(rate_per_second: u32) -> Self {
        let rate = u64::from(rate_per_second.max(1));
        Self {
            rate,
            state: Mutex::new(BucketState {
                micro_tokens: rate * ONE,
                last: std::time::Instant::now(),
            }),
        }
    }

    /// Wait until one request may go.
    pub(crate) async fn acquire(&self) {
        loop {
            let wait_micros = {
                let mut st = self.state.lock().await;
                let now = std::time::Instant::now();
                let elapsed = u64::try_from(now.saturating_duration_since(st.last).as_micros())
                    .unwrap_or(u64::MAX);
                st.micro_tokens = st
                    .micro_tokens
                    .saturating_add(elapsed.saturating_mul(self.rate))
                    .min(self.rate * ONE);
                st.last = now;
                if st.micro_tokens >= ONE {
                    st.micro_tokens -= ONE;
                    return;
                }
                (ONE - st.micro_tokens).div_ceil(self.rate)
            };
            tokio::time::sleep(StdDuration::from_micros(wait_micros)).await;
        }
    }
}

/// Whether a failure is worth the same request again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Retry {
    /// 429, 5xx, a transport failure or a timeout.
    Yes,
    /// Everything else reproduces on every attempt.
    No,
}

/// Stripe's answer, classified.
pub(crate) fn retry_of(error: &StripeError) -> Retry {
    match error {
        StripeError::Stripe(_, status) if *status == 429 || *status >= 500 => Retry::Yes,
        StripeError::Stripe(api, _) if matches!(api.type_, ApiErrorsType::ApiError) => Retry::Yes,
        StripeError::ClientError(_) | StripeError::Timeout => Retry::Yes,
        _ => Retry::No,
    }
}

/// The backoff before attempt `n + 1` (0-based `n`): 250 ms, 500 ms, 1 s, 2 s, capped at 4 s.
pub(crate) fn backoff(n: u32) -> StdDuration {
    StdDuration::from_millis(250u64.saturating_mul(1u64 << n.min(4)))
}

/// Run `attempt` under the bucket, retrying transient failures up to `max_attempts` in total.
/// `attempt` must rebuild the same request — with the same idempotency key — each time.
pub(crate) async fn with_retries<T, F, Fut>(
    bucket: &TokenBucket,
    max_attempts: u32,
    what: &str,
    mut attempt: F,
) -> Result<T, StripeError>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T, StripeError>>,
{
    let mut n = 0;
    loop {
        bucket.acquire().await;
        match attempt().await {
            Ok(v) => return Ok(v),
            Err(e) if retry_of(&e) == Retry::Yes && n + 1 < max_attempts => {
                tracing::warn!(
                    call = what,
                    attempt = n + 1,
                    "stripe call failed transiently; retrying with the same idempotency key"
                );
                tokio::time::sleep(backoff(n)).await;
                n += 1;
            }
            Err(e) => return Err(e),
        }
    }
}

/// The neutral code of a declined payment: Stripe's decline code (`insufficient_funds`,
/// `expired_card`, …), else its error code, else `card_declined`.
pub(crate) fn decline_code(api: &ApiErrors) -> String {
    api.decline_code
        .clone()
        .or_else(|| api.code.as_ref().map(|c| c.as_str().to_owned()))
        .unwrap_or_else(|| "card_declined".to_owned())
}

fn needs_authentication(api: &ApiErrors) -> bool {
    matches!(api.code, Some(ApiErrorsCode::AuthenticationRequired))
        || api.decline_code.as_deref() == Some("authentication_required")
}

/// Fold a Stripe failure into the contract's vocabulary. Messages name the call and Stripe's code
/// or message; never a key.
pub(crate) fn map_error(what: &str, error: StripeError) -> RailError {
    match error {
        StripeError::Stripe(api, status) => {
            let detail = api
                .message
                .clone()
                .or_else(|| api.code.as_ref().map(|c| c.as_str().to_owned()))
                .unwrap_or_else(|| format!("status {status}"));
            if matches!(api.type_, ApiErrorsType::CardError) {
                if needs_authentication(&api) {
                    return RailError::NeedsPayer {
                        code: "authentication_required".into(),
                        url: None,
                        rail_ref: None,
                    };
                }
                return RailError::Declined {
                    code: decline_code(&api),
                };
            }
            if status == 429 || status >= 500 || matches!(api.type_, ApiErrorsType::ApiError) {
                return RailError::Transient(format!("{what}: {detail}"));
            }
            if status == 401 {
                return RailError::NotConfigured(format!(
                    "{what}: Stripe refused the platform key"
                ));
            }
            if matches!(api.code, Some(ApiErrorsCode::AccountInvalid)) || status == 403 {
                return RailError::PayeeUnavailable(format!("{what}: {detail}"));
            }
            RailError::Invalid(format!("{what}: {detail}"))
        }
        StripeError::ClientError(m) => RailError::Transient(format!("{what}: {m}")),
        StripeError::Timeout => RailError::Transient(format!("{what}: timed out")),
        StripeError::ConfigError(m) => RailError::NotConfigured(format!("{what}: {m}")),
        StripeError::JSONDeserialize(m) => RailError::Invalid(format!(
            "{what}: Stripe's answer could not be read ({m}); the call may have taken effect — a retry with the same \
             idempotency key is safe and returns the same answer"
        )),
    }
}

/// The idempotency key Stripe accepts (1–255 characters).
pub(crate) fn idempotency(key: &str) -> Result<stripe::RequestStrategy, RailError> {
    stripe::IdempotencyKey::new(key)
        .map(stripe::RequestStrategy::Idempotent)
        .map_err(|e| RailError::Invalid(format!("idempotency key refused: {e}")))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    fn api(type_: ApiErrorsType) -> Box<ApiErrors> {
        Box::new(ApiErrors {
            advice_code: None,
            charge: None,
            code: None,
            decline_code: None,
            doc_url: None,
            message: Some("detail".into()),
            network_advice_code: None,
            network_decline_code: None,
            param: None,
            payment_intent: None,
            payment_method: None,
            payment_method_type: None,
            request_log_url: None,
            setup_intent: None,
            source: None,
            type_,
        })
    }

    #[test]
    fn transient_failures_retry_and_the_rest_do_not() {
        assert_eq!(
            retry_of(&StripeError::Stripe(
                api(ApiErrorsType::InvalidRequestError),
                429
            )),
            Retry::Yes
        );
        assert_eq!(
            retry_of(&StripeError::Stripe(api(ApiErrorsType::ApiError), 500)),
            Retry::Yes
        );
        assert_eq!(
            retry_of(&StripeError::Stripe(api(ApiErrorsType::ApiError), 503)),
            Retry::Yes
        );
        assert_eq!(
            retry_of(&StripeError::ClientError("reset".into())),
            Retry::Yes
        );
        assert_eq!(retry_of(&StripeError::Timeout), Retry::Yes);
        assert_eq!(
            retry_of(&StripeError::Stripe(api(ApiErrorsType::CardError), 402)),
            Retry::No
        );
        assert_eq!(
            retry_of(&StripeError::Stripe(
                api(ApiErrorsType::InvalidRequestError),
                400
            )),
            Retry::No
        );
        assert_eq!(
            retry_of(&StripeError::Stripe(
                api(ApiErrorsType::IdempotencyError),
                400
            )),
            Retry::No
        );
    }

    #[test]
    fn card_errors_map_to_declines_and_authentication_to_the_payer() {
        let mut declined = api(ApiErrorsType::CardError);
        declined.decline_code = Some("insufficient_funds".into());
        assert!(matches!(
            map_error("authorize", StripeError::Stripe(declined, 402)),
            RailError::Declined { code } if code == "insufficient_funds"
        ));
        let mut auth = api(ApiErrorsType::CardError);
        auth.code = Some(ApiErrorsCode::AuthenticationRequired);
        assert!(matches!(
            map_error("authorize", StripeError::Stripe(auth, 402)),
            RailError::NeedsPayer { code, .. } if code == "authentication_required"
        ));
        let mut gone = api(ApiErrorsType::InvalidRequestError);
        gone.code = Some(ApiErrorsCode::AccountInvalid);
        assert!(matches!(
            map_error("capture", StripeError::Stripe(gone, 400)),
            RailError::PayeeUnavailable(_)
        ));
        assert!(matches!(
            map_error(
                "x",
                StripeError::Stripe(api(ApiErrorsType::InvalidRequestError), 401)
            ),
            RailError::NotConfigured(_)
        ));
        assert!(matches!(
            map_error(
                "x",
                StripeError::Stripe(api(ApiErrorsType::InvalidRequestError), 400)
            ),
            RailError::Invalid(_)
        ));
        assert!(matches!(
            map_error("x", StripeError::Timeout),
            RailError::Transient(_)
        ));
    }

    #[tokio::test]
    async fn with_retries_repeats_transient_failures_then_gives_up() {
        let bucket = TokenBucket::new(100);
        let calls = AtomicU32::new(0);
        let ok: Result<u32, StripeError> = with_retries(&bucket, 3, "t", || async {
            let n = calls.fetch_add(1, Ordering::SeqCst);
            if n < 2 {
                Err(StripeError::Stripe(api(ApiErrorsType::ApiError), 503))
            } else {
                Ok(n)
            }
        })
        .await;
        assert_eq!(ok.ok(), Some(2), "succeeds on the third attempt");

        let calls = AtomicU32::new(0);
        let gave_up: Result<u32, StripeError> = with_retries(&bucket, 3, "t", || async {
            calls.fetch_add(1, Ordering::SeqCst);
            Err(StripeError::Stripe(
                api(ApiErrorsType::InvalidRequestError),
                429,
            ))
        })
        .await;
        assert!(gave_up.is_err());
        assert_eq!(calls.load(Ordering::SeqCst), 3, "three attempts in total");

        let calls = AtomicU32::new(0);
        let final_: Result<u32, StripeError> = with_retries(&bucket, 3, "t", || async {
            calls.fetch_add(1, Ordering::SeqCst);
            Err(StripeError::Stripe(api(ApiErrorsType::CardError), 402))
        })
        .await;
        assert!(final_.is_err());
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "a decline is never retried"
        );
    }

    #[tokio::test]
    async fn the_bucket_paces_requests_to_the_budget() {
        let bucket = TokenBucket::new(25);
        let start = std::time::Instant::now();
        for _ in 0..30 {
            bucket.acquire().await;
        }
        // 25 go at once (the burst); the next 5 need 5/25 s = 200 ms.
        assert!(
            start.elapsed() >= StdDuration::from_millis(180),
            "{:?}",
            start.elapsed()
        );
    }

    #[test]
    fn backoff_doubles_and_caps() {
        assert_eq!(backoff(0), StdDuration::from_millis(250));
        assert_eq!(backoff(1), StdDuration::from_millis(500));
        assert_eq!(backoff(4), StdDuration::from_secs(4));
        assert_eq!(backoff(9), StdDuration::from_secs(4));
    }
}
