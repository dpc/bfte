use std::collections::BTreeSet;

/// TODO: This is not great for our purposes.
#[test]
fn test_btreeset_decode_with_duplicate_keys() {
    // First, let's see how a normal BTreeSet encodes
    let mut normal_set = BTreeSet::new();
    normal_set.insert("apple".to_string());
    normal_set.insert("banana".to_string());
    normal_set.insert("cherry".to_string());

    let encoded_normal = bincode::encode_to_vec(&normal_set, bincode::config::standard()).unwrap();
    println!("Normal BTreeSet encoded: {:?}", encoded_normal);

    // Decode it back to verify it works
    let decoded_normal: BTreeSet<String> =
        bincode::decode_from_slice(&encoded_normal, bincode::config::standard())
            .unwrap()
            .0;
    assert_eq!(normal_set, decoded_normal);

    // Now let's manually create a Vec with duplicates and encode it
    let vec_with_duplicates = vec![
        "apple".to_string(),
        "banana".to_string(),
        "apple".to_string(), // duplicate
        "cherry".to_string(),
        "banana".to_string(), // another duplicate
    ];

    let encoded_vec =
        bincode::encode_to_vec(&vec_with_duplicates, bincode::config::standard()).unwrap();
    println!("Vec with duplicates encoded: {:?}", encoded_vec);

    // Try to decode the Vec as a BTreeSet - this should handle duplicates
    // gracefully
    let result: Result<(BTreeSet<String>, usize), bincode::error::DecodeError> =
        bincode::decode_from_slice(&encoded_vec, bincode::config::standard());

    match result {
        Ok((decoded_set, _)) => {
            println!(
                "Successfully decoded BTreeSet with {} elements: {:?}",
                decoded_set.len(),
                decoded_set
            );
            // BTreeSet should automatically deduplicate
            assert_eq!(decoded_set.len(), 3);
            assert!(decoded_set.contains("apple"));
            assert!(decoded_set.contains("banana"));
            assert!(decoded_set.contains("cherry"));
        }
        Err(e) => {
            println!("Failed to decode Vec as BTreeSet: {:?}", e);
            panic!("Decoding failed: {:?}", e);
        }
    }
}
