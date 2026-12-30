use bfte_util_db::def_table;
use bfte_util_db::redb_bincode::TableDefinition;

type Key = u32;
type Value = u16;

def_table!(value_uses_key_alias: u64 => Key);
def_table!(both_use_caller_aliases: Key => Value);

#[test]
fn table_types_resolve_enclosing_module_aliases() {
    let _: TableDefinition<'_, u64, u32> = value_uses_key_alias::TABLE;
    let _: TableDefinition<'_, u32, u16> = both_use_caller_aliases::TABLE;
}
