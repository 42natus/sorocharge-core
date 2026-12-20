#![no_main]

use libfuzzer_sys::fuzz_target;
use sorocharge_mpp::fuzzing::parse_payment_auth_params;

fuzz_target!(|data: &[u8]| {
    if let Ok(header) = std::str::from_utf8(data) {
        let _ = std::hint::black_box(parse_payment_auth_params(header));
    }
});
