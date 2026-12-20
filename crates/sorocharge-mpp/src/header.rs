//! Parsing and building the `WWW-Authenticate: Payment` challenge,
//! `Authorization: Payment` credential, and `Payment-Receipt` header values
//! defined by `draft-httpauth-payment-01`, plus the JCS + base64url
//! encoding those specs require for the `request` and credential/receipt
//! payloads.

use base64::engine::general_purpose::URL_SAFE_NO_PAD as BASE64URL;
use base64::Engine;
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::collections::BTreeMap;

use crate::error::MppError;

/// Splits `s` on `sep`, treating any run between two `"` characters as
/// opaque. Handles RFC 9110 quoted-pair escapes (`\"` and `\\`) so that
/// escaped quotes and backslashes within quoted strings do not interfere
/// with the split position.
fn split_respecting_quotes(s: &str, sep: char) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut in_quotes = false;
    let mut start = 0;
    let mut escape_next = false;
    for (i, c) in s.char_indices() {
        if escape_next {
            // This character is escaped (preceded by `\}); it does not toggle
            // the quote state. Just reset the flag.
            escape_next = false;
            continue;
        }

        if c == '\\' {
            // Mark the next character as escaped.
            escape_next = true;
            continue;
        }

        if c == '"' {
            in_quotes = !in_quotes;
        } else if c == sep && !in_quotes {
            parts.push(&s[start..i]);
            start = i + 1;
        }
    }

    parts.push(&s[start..]);
    parts
}

/// Unescape a value that was quoted per RFC 9110: strip the outer double‑quote
/// pair and turn `\"` into `"` and `\\` into `\`.
fn unquote(value: &str) -> String {
    let value = value.trim();
    if value.len() >= 2 && value.starts_with('"') && value.ends_with('"') {
        let mut result = String::with_capacity(value.len() - 2);
        let chars: Vec<char> = value[1..value.len() - 1].chars().collect();
        let n = chars.len();
        let mut i = 0;

        while i < n {
            let c = chars[i];
            if c == '\\' && i + 1 < n {
                let next = chars[i + 1];
                match next {
                    '"' => {
                        result.push('"');
                        i += 2;
                    }
                    '\\' => {
                        result.push('\\');
                        i += 2;
                    }
                    _ => {
                        // Keep the backslash and the following character as-is;
                        // this handles edge cases gracefully.
                        result.push('\\');
                        result.push(next);
                        i += 2;
                    }
                }
            } else {
                result.push(c);
                i += 1;
            }
        }
        result
    } else {
        value.to_string()
    }
}

/// Parses a `WWW-Authenticate` (or credential) header's `Payment
/// auth-param-list` into a `key -> value` map, with `quoted-string` values
/// unquoted.
pub fn parse_payment_auth_params(header_value: &str) -> Result<BTreeMap<String, String>, MppError> {
    let rest = header_value.trim();
    let rest = rest
        .strip_prefix("Payment")
        .ok_or_else(|| MppError::InvalidChallenge {
            reason: "expected the \"Payment\" auth scheme".to_string(),
        })?
        .trim_start();
    let mut params = BTreeMap::new();
    if rest.is_empty() {
        return Ok(params);
    }
    for part in split_respecting_quotes(rest, ',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let (key, value) = part
            .split_once('=')
            .ok_or_else(|| MppError::InvalidChallenge {
                reason: format!("malformed auth-param: {part}"),
            })?;
        params.insert(key.trim().to_string(), unquote(value));
    }
    Ok(params)
}

/// Escapes a value for use inside an RFC 9110 `quoted-string`.
///
/// Per RFC 9110 section 3.2.6, a `quoted-string` may contain:
/// - VCHAR (any printable ASCII except `"` and `\`)
/// - RWS (space `%x20`, tab `%x09`)
/// - Escaped characters: `\"` (double-quote) and `\\` (backslash)
///
/// Control characters (0x00-0x1F, 0x7F) are rejected since they must not
/// appear unescaped in a quoted-string.
fn escape_quoted_string(value: &str) -> Result<String, MppError> {
    let escaped = value.replace('\\', "\\\\").replace('\"', "\\\"");
    // The crate emits the ASCII subset of RFC 9110 quoted-strings. Reject
    // controls and non-ASCII bytes rather than silently producing a header
    // that HTTP parsers may reinterpret.
    for byte in value.as_bytes() {
        if !(0x20..=0x7e).contains(byte) {
            return Err(MppError::InvalidChallenge {
                reason: format!("unsupported character in quoted-string value: `{value}`"),
            });
        }
    }
    Ok(escaped)
}

/// Builds a `WWW-Authenticate: Payment ...` header value for a `"stellar"`
/// `"charge"` challenge.
///
/// Values for `id`, `realm`, and `expires` are escaped per RFC 9110 so that
/// characters like `"` and `\` do not break the header syntax.
pub fn build_www_authenticate_header(
    id: &str,
    realm: &str,
    request_b64: &str,
    expires: Option<&str>,
) -> Result<String, MppError> {
    let escaped_id = escape_quoted_string(id)?;
    let escaped_realm = escape_quoted_string(realm)?;
    let mut header = format!(
        "Payment id=\"{escaped_id}\", realm=\"{escaped_realm}\", method=\"stellar\", intent=\"charge\", request=\"{request_b64}\""
    );
    if let Some(expires) = expires {
        let escaped_expires = escape_quoted_string(expires)?;
        header.push_str(&format!(", expires=\"{escaped_expires}\""));
    }
    Ok(header)
}

/// Encodes `value` per the spec's requirement for the `request` param and
/// the credential/receipt payloads: JSON Canonicalization Scheme (RFC
/// 8785), then base64url without padding.
pub(crate) fn encode_base64url_jcs<T: Serialize>(value: &T) -> Result<String, MppError> {
    let bytes = serde_jcs::to_vec(value).map_err(|e| MppError::InvalidChargeRequest {
        reason: e.to_string(),
    })?;
    Ok(BASE64URL.encode(bytes))
}

/// Decodes a base64url (no padding) JSON value. Accepts ordinary JSON on
/// decode (JCS is a canonical *output* form; any conforming JSON parser
/// reads it back without needing to know it was canonicalized).
pub(crate) fn decode_base64url_json<T: DeserializeOwned>(encoded: &str) -> Result<T, String> {
    let bytes = BASE64URL
        .decode(encoded.trim())
        .map_err(|e| format!("base64url decode failed: {e}"))?;
    serde_json::from_slice(&bytes).map_err(|e| format!("JSON decode failed: {e}"))
}

/// Finds the first Stellar charge challenge among one or more header values.
pub(crate) fn find_payment_challenge(
    headers: &[reqwest::header::HeaderValue],
) -> Result<BTreeMap<String, String>, MppError> {
    for header in headers {
        let Ok(header) = header.to_str() else {
            continue;
        };
        if !header
            .trim_start()
            .to_ascii_lowercase()
            .starts_with("payment")
        {
            continue;
        }
        let params = parse_payment_auth_params(header)?;
        return Ok(params);
    }
    Err(MppError::MissingChallenge)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// Verbatim (line-folding joined, as an HTTP client would hand it to
    /// us) from `draft-httpauth-payment-01`'s "Example Challenge".
    const EXAMPLE_CHALLENGE: &str = "Payment id=\"x7Tg2pLqR9mKvNwY3hBcZa\", realm=\"api.example.com\", method=\"example\", intent=\"charge\", expires=\"2025-01-15T12:05:00Z\", request=\"eyJhbW91bnQiOiIxMDAwIiwiY3VycmVuY3kiOiJVU0QiLCJyZWNpcGllbnQiOiJhY2N0XzEyMyJ9\"";

    #[test]
    fn parses_the_spec_example_challenge() {
        let params = parse_payment_auth_params(EXAMPLE_CHALLENGE).unwrap();
        assert_eq!(params.get("id").unwrap(), "x7Tg2pLqR9mKvNwY3hBcZa");
        assert_eq!(params.get("realm").unwrap(), "api.example.com");
        assert_eq!(params.get("method").unwrap(), "example");
        assert_eq!(params.get("intent").unwrap(), "charge");
        assert_eq!(params.get("expires").unwrap(), "2025-01-15T12:05:00Z");
        assert_eq!(
            params.get("request").unwrap(),
            "eyJhbW91bnQiOiIxMDAwIiwiY3VycmVuY3kiOiJVU0QiLCJyZWNpcGllbnQiOiJhY2N0XzEyMyJ9"
        );

        let decoded: serde_json::Value =
            decode_base64url_json(params.get("request").unwrap()).unwrap();
        assert_eq!(decoded["amount"], "1000");
        assert_eq!(decoded["currency"], "USD");
        assert_eq!(decoded["recipient"], "acct_123");
    }

    #[test]
    fn build_then_parse_round_trips_a_challenge_header() {
        let header = build_www_authenticate_header(
            "abc123",
            "api.example.com",
            "eyJhbW91bnQiOiIxMDAwIn0",
            Some("2025-01-15T12:05:00Z"),
        )
        .unwrap();
        let params = parse_payment_auth_params(&header).unwrap();
        assert_eq!(params.get("id").unwrap(), "abc123");
        assert_eq!(params.get("realm").unwrap(), "api.example.com");
        assert_eq!(params.get("method").unwrap(), "stellar");
        assert_eq!(params.get("intent").unwrap(), "charge");
        assert_eq!(params.get("request").unwrap(), "eyJhbW91bnQiOiIxMDAwIn0");
        assert_eq!(params.get("expires").unwrap(), "2025-01-15T12:05:00Z");
    }

    #[test]
    fn decode_base64url_json_rejects_invalid_base64url() {
        // Not valid base64url (contains invalid chars)
        let result = decode_base64url_json::<serde_json::Value>("!!!invalid!!!");
        assert!(result.is_err());
        let err = result.unwrap_err();
        assert!(err.contains("base64url decode failed"));
    }

    #[test]
    fn decode_base64url_json_rejects_valid_base64url_but_invalid_json() {
        // Valid base64url encoding of "not json"
        let encoded = BASE64URL.encode(b"not json");
        let result = decode_base64url_json::<serde_json::Value>(&encoded);
        assert!(result.is_err());
        let err = result.unwrap_err();
        assert!(err.contains("JSON decode failed"));
    }

    #[test]
    fn decode_base64url_json_rejects_valid_json_but_wrong_shape_for_charge_request() {
        // Valid JSON but missing required fields for ChargeRequest
        let encoded = BASE64URL.encode(br#"{"foo": "bar"}"#);
        let result = decode_base64url_json::<crate::types::ChargeRequest>(&encoded);
        assert!(result.is_err());
        let err = result.unwrap_err();
        assert!(err.contains("JSON decode failed"));
    }

    proptest! {
        #[test]
        fn challenge_header_round_trips_ascii_quoted_string_values(
            id in "[ -~]{0,64}",
            realm in "[ -~]{0,64}",
            expires in "[ -~]{0,64}",
        ) {
            let request = "eyJhbW91bnQiOiIxMDAwIn0";
            let header = match build_www_authenticate_header(&id, &realm, request, Some(&expires)) {
                Ok(header) => header,
                Err(_) => {
                    prop_assert!(id.bytes().any(|byte| byte < 0x20 || byte == 0x7f)
                        || realm.bytes().any(|byte| byte < 0x20 || byte == 0x7f)
                        || expires.bytes().any(|byte| byte < 0x20 || byte == 0x7f));
                    return Ok(());
                }
            };
            let params = parse_payment_auth_params(&header).unwrap();
            prop_assert_eq!(params.get("id").map(String::as_str), Some(id.as_str()));
            prop_assert_eq!(params.get("realm").map(String::as_str), Some(realm.as_str()));
            prop_assert_eq!(params.get("expires").map(String::as_str), Some(expires.as_str()));
        }
    }

    #[test]
    fn builder_rejects_non_ascii_quoted_string_values() {
        assert!(build_www_authenticate_header("réalm", "api.example", "request", None).is_err());
    }
}
