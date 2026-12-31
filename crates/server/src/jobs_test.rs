use super::*;

#[test]
fn private_inputs_stay_out_of_public_caches() {
    let none = InputCredentials::default();
    let netrc = InputCredentials {
        netrc: Some("machine a login b password c".into()),
        ..InputCredentials::default()
    };
    let tokens = InputCredentials {
        access_tokens: Some("github.com=a".into()),
        ..InputCredentials::default()
    };
    assert!(may_cache_inputs(true, &none));
    for inputs in [netrc, tokens] {
        assert!(!may_cache_inputs(true, &inputs));
        assert!(may_cache_inputs(false, &inputs));
    }
}
