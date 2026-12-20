# sorocharge-mpp

MPP's `draft-stellar-charge-00`, the `"stellar"` payment method for the `"charge"` intent.
Wire shapes are copied verbatim from `tempoxyz/mpp-specs` (`draft-stellar-charge-00`,
`draft-payment-intent-charge-00`, `draft-httpauth-payment-01`).

## Client

```rust
impl<'a> MppClient<'a> {
    pub fn new(
        rpc: &'a stellar_rpc_client::Client,
        request_timeout: std::time::Duration,
    ) -> Result<Self, MppError>;

    pub fn with_rpc_timeout(self, rpc_timeout: std::time::Duration) -> Self;

    pub async fn get_with_payment(
        &self,
        url: &str,
        signer: &dyn sorocharge_signer::Signer,
        network_passphrase: &str,
    ) -> Result<MppResponse, MppError>;

    pub async fn request_with_payment(
        &self,
        url: &str,
        method: reqwest::Method,
        headers: reqwest::header::HeaderMap,
        body: Option<Vec<u8>>,
        signer: &dyn sorocharge_signer::Signer,
        network_passphrase: &str,
    ) -> Result<MppResponse, MppError>;
}
```

`get_with_payment` is the GET convenience method. `request_with_payment` repeats the
provided method, headers, and body after the 402 challenge. For a body, it computes and
sends the RFC 9530 `Content-Digest`; if the challenge's `digest` does not match, no
payment credential is signed or sent.

```rust
pub struct MppResponse {
    pub response: reqwest::Response,
    pub receipt: Option<Receipt>,
}
```

`MppResponse` contains the original HTTP response and an optional decoded settlement
receipt. RPC calls default to a 30-second per-call timeout.

See [Paying with MPP](../guides/mpp-client.md).

## Server

```rust
impl<'a> MppServer<'a> {
    pub fn new(
        rpc: &'a stellar_rpc_client::Client,
        signer: &'a dyn sorocharge_signer::Signer,
        network_passphrase: String,
        config: MppServerConfig,
    ) -> Self;

    pub fn build_challenge_header(
        &self,
        id: &str,
        realm: &str,
        request: &ChargeRequest,
        expires: chrono::DateTime<chrono::Utc>,
    ) -> Result<String, MppError>;

    pub fn error_response(
        &self,
        error: &MppError,
        new_challenge_id: &str,
        realm: &str,
        request: &ChargeRequest,
        expires: chrono::DateTime<chrono::Utc>,
    ) -> Result<MppErrorResponse, MppError>;

    pub async fn settle_credential(
        &self,
        credential: &Credential,
        expected: &ChargeRequest,
        current_time: chrono::DateTime<chrono::Utc>,
        already_consumed: bool,
    ) -> Result<SettlementOutcome, MppError>;

    pub async fn check_pending_settlement(
        &self,
        pending: &PendingSettlement,
    ) -> Result<SettlementStatus, MppError>;
}
```

```rust
pub struct MppServerConfig {
    pub max_transaction_fee_stroops: i64,  // default 50_000 — not spec-mandated, this
                                            // crate's own conservative choice
    pub inclusion_buffer_stroops: i64,     // default 100
    pub rpc_timeout: std::time::Duration,  // per-call deadline and initial confirmation wait
}

pub enum SettlementOutcome {
    Settled(Receipt),
    Pending(PendingSettlement),
}

pub struct PendingSettlement {
    pub transaction_hash: String,
    pub external_id: Option<String>,
}

pub enum SettlementStatus {
    Pending,
    Settled(Receipt),
    Failed { transaction_hash: String, reason: String },
}

pub struct MppErrorResponse {
    pub status: u16,
    pub www_authenticate: Option<String>,
    pub problem: ProblemDetails, // RFC 9457, application/problem+json
}
```

See [Running an MPP server](../guides/mpp-server.md) for what `settle_credential`
deliberately doesn't own (challenge storage, replay protection) and why.

`Pending` means submission returned a transaction hash but did not reach a terminal
status within `rpc_timeout`. Persist the hash and call `check_pending_settlement`; do
not submit the payment again. A timeout or RPC error before `sendTransaction` returns a hash is
reported as `MppError::SettlementUnknown` because the transaction may have landed,
but cannot yet be polled by hash.

`error_response` maps each `MppError` to the Payment Authentication scheme's RFC 9457
problem type. For response types requiring a retry, it builds a new challenge; the
caller must provide a unique ID and persist the challenge with the request. Client-side
errors and otherwise unclassified errors fall back to `internal-payment-error` (500).

`encode_receipt_header(&receipt)` returns the `Payment-Receipt` value using JCS followed
by unpadded base64url. Set it as the header on a successful response.

Pull mode accepts only a plain v1 transaction envelope and rejects fee-bump envelopes.
Push mode accepts a confirmed fee-bump envelope and verifies its inner payment
transaction; fee sponsorship remains forbidden for push mode.

## Wire types

```rust
pub struct MethodDetails {
    pub network: String,   // "stellar:pubnet" | "stellar:testnet"
    pub fee_payer: bool,   // default false
}

pub struct ChargeRequest {
    pub amount: String,                  // decimal string, base units
    pub currency: String,                // SEP-41 SAC contract (C...)
    pub recipient: String,               // account (G...)
    pub description: Option<String>,
    pub external_id: Option<String>,
    pub method_details: MethodDetails,
}

pub struct Challenge {
    pub id: String,
    pub realm: String,
    pub method: String,                  // "stellar"
    pub intent: String,                  // "charge"
    pub request: String,                 // base64url-encoded ChargeRequest, still encoded
    pub description: Option<String>,
    pub opaque: Option<String>,
    pub digest: Option<String>,
    pub expires: Option<String>,         // RFC 3339
    pub header: Option<String>,          // "Payment-Authorization" if the challenge selected it
}

pub enum Payload {
    Transaction { transaction: String },  // base64 TransactionEnvelope — pull mode
    Hash { hash: String },                // 64-char hex tx hash — push mode
}

pub struct Credential {
    pub challenge: Challenge,
    pub payload: Payload,
    pub source: Option<String>,          // e.g. "did:pkh:stellar:testnet:G..."
}

pub struct Receipt {
    pub method: String,                  // "stellar"
    pub reference: String,               // settled tx hash
    pub status: String,                  // "success"
    pub timestamp: String,               // RFC 3339
    pub external_id: Option<String>,
}
```

### Headers

| Header | Direction | Content |
|---|---|---|
| `WWW-Authenticate` | Server → Client | `Payment id="...", realm="...", method="stellar", intent="charge", request="...", expires="..."` |
| `Authorization` (or `Payment-Authorization`) | Client → Server | `Payment <base64url Credential>` |
| `Payment-Receipt` | Server → Client | `<base64url Receipt>` |

## `MppError`

For what each variant usually means in practice and what to check first, see
[Troubleshooting errors](../guides/troubleshooting.md).

| Variant | Meaning |
|---|---|
| `HttpRequestFailed { reason }` | The HTTP request itself failed. |
| `UnexpectedStatus { status }` | Neither `402` nor `200`. |
| `UnexpectedStatusAfterPayment { status, problem }` | Paid retry was not `200`; payment may have settled. |
| `InvalidReceipt { reason, response }` | Malformed receipt; response status, headers, and body are retained. |
| `MissingChallenge` | No `WWW-Authenticate: Payment` on a `402`. |
| `InvalidChallenge { reason }` | Auth-params didn't parse, or a required one is missing. |
| `UnsupportedMethod { method }` / `UnsupportedIntent { intent }` | Not `"stellar"` / `"charge"`. |
| `InvalidChargeRequest { reason }` | The `request` field didn't decode to a valid charge request. |
| `UnsupportedNetwork { network }` | No CAIP-2 mapping. |
| `ChallengeExpired` | Past the `expires` timestamp. |
| `DigestMismatch { expected, actual }` | The request body does not match the challenge's RFC 9530 digest. |
| `InvalidRequestDigest { reason }` | The computed RFC 9530 digest could not be encoded as an HTTP header. |
| `Signing(SorochargeError)` | `sorocharge-signer` failed. |
| `XdrEncodingFailed { reason }` / `XdrDecodingFailed { reason }` | XDR (de)serialization failed. |
| `InvalidCredential { reason }` | The credential's JSON didn't match the expected shape. |
| `UnexpectedTransactionShape { reason }` | Not a bare SEP-41 transfer. |
| `ForbiddenCredentialType` | Anything other than legacy `sorobanCredentialsAddress` in pull mode. |
| `PushModeForbidsFeePayer` | A `type="hash"` credential against a `feePayer: true` challenge. |
| `ServerAddressConflict` | In sponsored pull mode, the server's own address is the transfer's `from` or the auth entry's credential address. |
| `RpcFailed { reason }` | A Stellar RPC call failed. |
| `RpcTimeout { method }` | A Stellar RPC call exceeded its configured deadline. |
| `SequenceNumberOverflow` | The fee-paying account's sequence number cannot be incremented. |
| `HashAlreadyConsumed` | A push-mode hash was already settled once. |
| `VerificationFailed { reason }` | The credential failed a verification check. |
| `SettlementFailed { reason }` | Verified, but on-chain submission failed. A sponsored transaction may still land before its `timeBounds.maxTime`; it cannot land after that bound expires. |
