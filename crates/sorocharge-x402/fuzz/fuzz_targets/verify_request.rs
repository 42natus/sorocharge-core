#![no_main]

//! Fuzz target for `sorocharge-x402`'s `VerifyRequest` JSON deserialization
//! and Facilitator validation's pure (non-RPC) part.

use libfuzzer_sys::fuzz_target;
use sorocharge_x402::fuzzing::{VerifyRequest, validate_request_offline};

fuzz_target!(|data: &[u8]| {
    let Ok(s) = std::str::from_utf8(data) else {
        return;
    };
    let Ok(request) = serde_json::from_str::<VerifyRequest>(s) else {
        return;
    };

    let _ = std::hint::black_box(validate_request_offline(&request, "Test SDF Network ; September 2015"));
});
