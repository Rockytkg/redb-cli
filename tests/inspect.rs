use redb::{Database, Key, TableDefinition, TypeName, Value};
use std::process::Command;

// The same textual name as a native type must not select its codec.
#[derive(Debug)]
struct Custom;

impl Value for Custom {
    type SelfType<'a> = [u8; 2];
    type AsBytes<'a> = [u8; 2];

    fn type_name() -> TypeName {
        TypeName::new("u64")
    }

    fn fixed_width() -> Option<usize> {
        Some(2)
    }

    fn as_bytes<'a, 'b: 'a>(value: &'a [u8; 2]) -> [u8; 2]
    where
        Self: 'b,
    {
        *value
    }

    fn from_bytes<'a>(data: &'a [u8]) -> [u8; 2]
    where
        Self: 'a,
    {
        data.try_into().unwrap()
    }
}

impl Key for Custom {
    fn compare(left: &[u8], right: &[u8]) -> std::cmp::Ordering {
        right.cmp(left)
    }
}

#[test]
fn read_only_cli_preserves_custom_bytes_and_order() {
    let path = std::env::temp_dir().join(format!("redb_cli_custom_{}.redb", std::process::id()));
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_redb-cli"))
            .args(args)
            .arg(&path)
            .output()
            .unwrap()
    };
    assert!(!run(&["--inspect"]).status.success());
    assert!(!path.exists());
    {
        let db = Database::create(&path).unwrap();
        let txn = db.begin_write().unwrap();
        {
            let mut table = txn
                .open_table(TableDefinition::<Custom, u16>::new("opaque"))
                .unwrap();
            table.insert([0, 0], 1).unwrap();
            table.insert([255, 0], 258).unwrap();
        }
        txn.commit().unwrap();
    }
    let before = std::fs::read(&path).unwrap();
    for (args, expected) in [
        (&["--inspect"][..], "行数 2"),
        (&["--dump"], "\"0xff00\"\t\"258\"\n\"0x0000\"\t\"1\""),
        (
            &["--dump", "--raw"],
            "\"0xff00\"\t\"0x0201\"\n\"0x0000\"\t\"0x0100\"",
        ),
    ] {
        let output = run(args);
        assert!(output.status.success(), "{output:?}");
        assert!(String::from_utf8(output.stdout).unwrap().contains(expected));
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    std::fs::remove_file(path).unwrap();
}
