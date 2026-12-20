#[cfg(test)]
#[test]
fn ssh_user_signature_cannot_replay_across_sessions() {
    let signing = ssh_crypto::SigningKey::new(&[21; 32]);
    let key = ssh_wire::key_blob(&signing.public);
    let original = ssh_wire::signed_user_request(&[42; 32], b"sae", &key);
    let signed = signing.sign(&original);
    assert!(ssh_crypto::verify(&signing.public, &original, &signed));
    for request in [
        ssh_wire::signed_user_request(&[88; 32], b"sae", &key),
        ssh_wire::signed_user_request(&[42; 32], b"other", &key),
    ] {
        assert!(!ssh_crypto::verify(&signing.public, &request, &signed));
    }
}

#[path = "../coreutils/src/bav.rs"]
pub mod bav;
#[cfg(test)]
mod bav_tests;
#[cfg(test)]
mod line_edit_tests;
#[path = "../sh/src/line_edit.rs"]
pub mod sh_line_edit;
#[path = "../sh/src/parse.rs"]
pub mod sh_parse;
#[cfg(test)]
mod sh_tests;
#[cfg(test)]
#[path = "../sshd/src/crypto.rs"]
mod ssh_crypto;
#[cfg(test)]
mod ssh_exchange_tests;
#[cfg(test)]
#[path = "../sshd/src/privilege.rs"]
mod ssh_privilege;
#[cfg(test)]
#[allow(dead_code)]
#[path = "../sshd/src/wire.rs"]
mod ssh_wire;
#[path = "../coreutils/src/wav.rs"]
pub mod wav;
#[cfg(test)]
#[path = "../coreutils/src/http.rs"]
mod http;
#[cfg(test)]
mod http_tests;
