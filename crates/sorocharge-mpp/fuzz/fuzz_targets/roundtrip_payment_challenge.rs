#![no_main]

use libfuzzer_sys::fuzz_target;
use sorocharge_mpp::fuzzing::{build_challenge_header, parse_payment_auth_params};

fn printable_ascii(data: &[u8], limit: usize) -> Option<String> {
    let mut value = String::with_capacity(limit);
    for &byte in data.iter().take(limit) {
        if !(0x20..=0x7e).contains(&byte) {
            continue;
        }
        value.push(char::from(byte));
    }
    if value.len() > limit {
        value.truncate(limit);
    }
    Some(value)
}

fuzz_target!(|data: &[u8]| {
    let split = data.len() / 4;
    let id = match printable_ascii(&data[..split], 64) {
        Some(value) => value,
        None => return,
    };
    let realm = match printable_ascii(&data[split..split * 2], 64) {
        Some(value) => value,
        None => return,
    };
    let request = match printable_ascii(&data[split * 2..split * 3], 64) {
        Some(value) => value,
        None => return,
    };
    let expires = match printable_ascii(&data[split * 3..], 64) {
        Some(value) => value,
        None => return,
    };

    let Ok(header) = build_challenge_header(&id, &realm, &request, Some(&expires)) else {
        return;
    };
    let Ok(params) = parse_payment_auth_params(&header) else {
        panic!("built challenge header did not parse");
    };
    assert_eq!(params.get("id").map(String::as_str), Some(id.as_str()));
    assert_eq!(params.get("realm").map(String::as_str), Some(realm.as_str()));
    assert_eq!(params.get("request").map(String::as_str), Some(request.as_str()));
    assert_eq!(params.get("expires").map(String::as_str), Some(expires.as_str()));
});
