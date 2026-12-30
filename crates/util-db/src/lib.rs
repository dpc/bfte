// SPDX-License-Identifier: MIT

pub mod random;

pub use ::redb_bincode;

/// Defines a typed database table and its associated types in a module.
///
/// Use unqualified names from the enclosing module, `crate::` paths, or
/// external crate paths for the key and value types. The types expand inside
/// a nested module, so avoid `self::` and `super::` paths. The names
/// `__DefTableKey` and `__DefTableValue` are reserved.
#[macro_export]
macro_rules! def_table {
    ($(#[$outer:meta])*
        $name:ident : $k:ty => $v:ty) => {
        #[allow(unused)]
        $(#[$outer])*
        pub mod $name {
            mod __def_table_types {
                use super::super::*;

                pub(super) type __DefTableKey = $k;
                pub(super) type __DefTableValue = $v;
            }
            pub type Key = __def_table_types::__DefTableKey;
            pub type Value = __def_table_types::__DefTableValue;
            pub type Definition<'a> = $crate::redb_bincode::TableDefinition<'a, Key, Value>;
            pub trait ReadableTable: $crate::redb_bincode::ReadableTable<Key, Value> {}
            impl<RT> ReadableTable for RT where RT: $crate::redb_bincode::ReadableTable<Key, Value> {}
            pub type Table<'a> = $crate::redb_bincode::Table<'a, Key, Value>;
            pub const TABLE: Definition = $crate::redb_bincode::TableDefinition::new(stringify!($name));
        }
    };
}
