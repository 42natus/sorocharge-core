#![no_main]

use libfuzzer_sys::fuzz_target;
use sorocharge_mpp::types::{Credential, ChargeRequest};
use sorocharge_mpp::header::decode_base64url_json;

fuzz_target!(|data: &[u8]| {
    if let Ok(s) = std::str::from_utf8(data) {
        let _ = serde_json::from_str::<Credential>(s);
        let _ = serde_json::from_str::<ChargeRequest>(s);
        let _ = decode_base64url_json::<ChargeRequest>(s);
    }
});
