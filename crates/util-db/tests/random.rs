use bfte_util_db::random::get_random;
use redb_bincode::{Database, TableDefinition, redb};

const TABLE: TableDefinition<u8, u8> = TableDefinition::new("random_selection");

fn database(entries: &[(u8, u8)]) -> Database {
    let db = Database::from(
        redb::Database::builder()
            .create_with_backend(redb::backends::InMemoryBackend::new())
            .unwrap(),
    );
    let tx = db.begin_write().unwrap();
    {
        let mut table = tx.open_table(&TABLE).unwrap();
        for &(key, value) in entries {
            table.insert(&key, &value).unwrap();
        }
    }
    tx.commit().unwrap();
    db
}

#[test]
fn selects_directional_neighbors_at_boundaries() {
    let db = database(&[(10, 110), (20, 120), (30, 130)]);
    let tx = db.begin_read().unwrap();
    let table = tx.open_table(&TABLE).unwrap();

    for (pivot, forward, backward) in [
        (5, (10, 110), (10, 110)),
        (10, (10, 110), (10, 110)),
        (20, (20, 120), (10, 110)),
        (25, (30, 130), (20, 120)),
        (30, (30, 130), (20, 120)),
        (35, (30, 130), (30, 130)),
    ] {
        for (coin_flip, expected) in [(true, forward), (false, backward)] {
            assert_eq!(
                get_random(&table, pivot, coin_flip).unwrap(),
                Some(expected),
                "pivot={pivot}, coin_flip={coin_flip}",
            );
        }
    }
}

#[test]
fn empty_table_has_no_selection() {
    let db = database(&[]);
    let tx = db.begin_read().unwrap();
    let table = tx.open_table(&TABLE).unwrap();

    for coin_flip in [true, false] {
        assert_eq!(get_random(&table, 20, coin_flip).unwrap(), None);
    }
}

#[test]
fn singleton_is_selected_from_either_direction() {
    let db = database(&[(20, 120)]);
    let tx = db.begin_read().unwrap();
    let table = tx.open_table(&TABLE).unwrap();

    for pivot in [10, 20, 30] {
        for coin_flip in [true, false] {
            assert_eq!(
                get_random(&table, pivot, coin_flip).unwrap(),
                Some((20, 120)),
                "pivot={pivot}, coin_flip={coin_flip}",
            );
        }
    }
}
