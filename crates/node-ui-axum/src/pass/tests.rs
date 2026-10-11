use super::{UiState, gen_random_pass};

#[test]
fn hash_helper_trims_only_edge_whitespace() {
    for (input, normalized) in [
        ("secret", "secret"),
        (" \tsecret\r\n", "secret"),
        ("\u{2003}secret\u{00a0}", "secret"),
        (" two words ", "two words"),
        (" \u{2003}\t", ""),
        ("", ""),
    ] {
        assert!(UiState::pass_hash(input).0 == *blake3::hash(normalized.as_bytes()).as_bytes());
    }
}

#[test]
fn generated_temporary_tokens_share_hash_policy() {
    let generated = gen_random_pass();
    assert_eq!(generated.len(), 10);
    assert!(generated.chars().all(|c| c.is_ascii_alphanumeric()));
    assert!(
        UiState::pass_hash(&generated) == UiState::pass_hash(&format!(" \t{generated}\u{2003}"))
    );
}
