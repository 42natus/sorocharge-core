# Running an MPP server

This is the server side: you issue `"stellar"`/`"charge"` challenges and settle whatever
credentials come back. Like `Facilitator`, `MppServer` is plain functions, not a bound HTTP
server — see
[`examples/resource_server_mpp.rs`](https://github.com/sorocharge/sorocharge-core/blob/main/crates/sorocharge-mpp/examples/resource_server_mpp.rs)
for a complete reference implementation.

## What `MppServer` deliberately doesn't own

`draft-stellar-charge-00` scopes itself to "the Stellar-specific `methodDetails`, payload,
and verification procedures for the `stellar` payment method" — challenge storage, HMAC
challenge-binding, and replay protection belong to the generic base
`draft-httpauth-payment-01` scheme, which isn't Stellar-specific and isn't this crate's
job. Concretely:

- **You track which `ChargeRequest` a challenge id was issued for.** `settle_credential`
  takes the original `ChargeRequest` as a parameter — it doesn't remember what it issued.
- **You track consumed push-mode transaction hashes.** `settle_credential` takes an
  `already_consumed: bool` you compute from your own store before calling it, and you mark
  the hash consumed yourself after a successful return.

The reference implementation uses in-memory `Mutex<HashMap>`/`Mutex<HashSet>` stores. That
is flagged in the code as demo-only: they lose all replay-protection state on restart and
are not shared between instances. Back them with a durable store that supports an atomic
check-and-mark (e.g. insert-if-absent on a unique key), so two concurrent requests for the
same hash cannot both observe it as unconsumed. See the comments on `issued` and
`consumed_hashes` in
[`examples/resource_server_mpp.rs`](https://github.com/sorocharge/sorocharge-core/blob/main/crates/sorocharge-mpp/examples/resource_server_mpp.rs).

## Issue a challenge

```rust
use chrono::{Duration, Utc};
use sorocharge_mpp::{
    encode_receipt_header, ChargeRequest, MethodDetails, MppServer, MppServerConfig,
    SettlementOutcome,
};

let server = MppServer::new(
    &rpc,
    &server_signer,                           // your fee-sponsoring key, for sponsored charges
    "Test SDF Network ; September 2015".to_string(),
    MppServerConfig::default(),
);

let charge = ChargeRequest {
    amount: "1000000".to_string(),
    currency: asset_contract.to_string(),
    recipient: server_signer.address().to_string(),
    description: Some("API access fee".to_string()),
    external_id: None,
    method_details: MethodDetails {
        network: "stellar:testnet".to_string(),
        fee_payer: true,
    },
};
let expires = Utc::now() + Duration::minutes(5);
let header = server.build_challenge_header(&challenge_id, &realm, &charge, expires)?;

// store (challenge_id -> (charge, expires)) yourself, then:
// respond 402 with `WWW-Authenticate: {header}`
```

## Settle a credential

```rust
let already_consumed = /* only relevant for push mode: your own hash-store lookup */;

let outcome = server
    .settle_credential(&credential, &stored_charge, Utc::now(), already_consumed)
    .await?;

match outcome {
    SettlementOutcome::Settled(receipt) => {
        let value = encode_receipt_header(&receipt)?;
        // respond 200 with `Payment-Receipt: {value}`
    }
    SettlementOutcome::Pending(pending) => {
        // persist `pending.transaction_hash`; do not resubmit it
    }
}
```

Use `MppServer::error_response` to build RFC 9457 problem details and, when required,
a fresh `WWW-Authenticate: Payment` challenge. Supply a unique challenge ID and save
the new challenge in your own store. Set `Content-Type: application/problem+json`.
The helper uses the canonical problem URIs from the live
[Payment Authentication draft](https://paymentauth.org/draft-httpauth-payment-01.html)
and the Stellar method's [`settlement-failed` error code](https://paymentauth.org/draft-stellar-charge-00.html#section-9-error-codes).

`settle_credential` branches on `credential.payload`:

- **Pull mode**: decodes the transaction, checks it's a bare SEP-41 transfer using the
  legacy credential type (the only type this spec permits), checks the authorization
  entry's expiration doesn't exceed the challenge's allowance, verifies signature and
  amount/asset/recipient via `sorocharge_signer::verify_entry`, re-simulates and checks
  only the expected balance moves (`sorocharge_signer::verify_transfer_effects`), then —
  sponsored only — rebuilds with your account as source, signs, submits, and polls.
  Unsponsored transactions are submitted as received, unmodified. Pull mode deliberately
  rejects fee-bump envelopes; only plain v1 envelopes are accepted.
- **Push mode**: fetches the transaction via `getTransaction`, checks its status is
  `SUCCESS` and the transfer shape matches. It unwraps a fee-bump envelope and verifies
  its inner transaction, and refuses outright if the challenge specified `feePayer: true`
  (push mode can never be fee-sponsored).

Pull settlement returns `SettlementOutcome::Pending` with the RPC transaction hash when
confirmation remains unresolved at timeout. `check_pending_settlement` checks its status
without resubmitting. A `FAILED` ledger status remains `MppError::SettlementFailed`;
RPC errors while checking an already-submitted hash are not treated as final failures.

Every Stellar RPC call is bounded by `MppServerConfig::rpc_timeout`, which defaults to 30
seconds. Set it explicitly for the latency budget of your service.

## Errors

See the [API reference](../api/mpp.md#mpperror) for the full list, including
`PushModeForbidsFeePayer`, `ServerAddressConflict`, `HashAlreadyConsumed`, and the
distinction between `VerificationFailed` (the credential itself didn't check out),
`SettlementFailed` (the transaction definitively failed), and a pending/unknown result.
