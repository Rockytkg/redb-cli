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

#[test]
fn maintenance_preserves_source_and_never_replaces_destination() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("source.redb");
    let backup = dir.path().join("copy.redb");
    let run = |mode: &str| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_redb-cli"));
        cmd.current_dir(dir.path()).arg(mode);
        if mode == "--backup" {
            cmd.arg("copy.redb");
        }
        cmd.arg(&path).output().unwrap()
    };
    let db = Database::create(&path).unwrap();
    let txn = db.begin_write().unwrap();
    txn.open_table(TableDefinition::<u64, &str>::new("users"))
        .unwrap()
        .insert(1, "Alice")
        .unwrap();
    txn.commit().unwrap();
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    {
        assert!(!run("--backup").status.success());
        assert!(!run("--check").status.success());
        assert!(!backup.exists());
    }
    drop(db);
    let before = std::fs::read(&path).unwrap();
    for mode in ["--check", "--backup"] {
        let output = run(mode);
        assert!(output.status.success(), "{output:?}");
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
    assert_eq!(std::fs::read(&backup).unwrap(), before);
    std::fs::write(&backup, b"keep").unwrap();
    assert!(!run("--backup").status.success());
    assert_eq!(std::fs::read(&backup).unwrap(), b"keep");
    std::fs::remove_file(&backup).unwrap();
    std::fs::write(&path, b"invalid database").unwrap();
    for mode in ["--check", "--backup"] {
        let output = run(mode);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
    }
    assert!(!backup.exists());
    assert_eq!(std::fs::read(&path).unwrap(), b"invalid database");
}

#[test]
fn jsonl_filters_tables_and_escapes_multimap_rows() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.redb");
    let name = "tags\n\"中文";
    {
        let db = Database::create(&path).unwrap();
        let txn = db.begin_write().unwrap();
        txn.open_table(TableDefinition::<u8, u8>::new("skip"))
            .unwrap();
        {
            let mut table = txn
                .open_multimap_table(redb::MultimapTableDefinition::<u128, &str>::new(name))
                .unwrap();
            table.insert(u128::MAX, "a\n\t\"").unwrap();
            table.insert(u128::MAX, "b").unwrap();
        }
        txn.commit().unwrap();
    }
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_redb-cli"))
            .args(args)
            .arg(&path)
            .output()
            .unwrap()
    };
    let output = run(&["--dump", "--jsonl", "--table", name, "--table", name]);
    assert!(output.status.success(), "{output:?}");
    let lines: Vec<serde_json::Value> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    let dest = dir.path().join("report.jsonl");
    let file = dest.to_str().unwrap();
    let failed = run(&["--inspect", "--table", "missing", "-o", file]);
    assert!(!failed.status.success());
    assert!(!dest.exists());
    let saved = run(&["--dump", "--jsonl", "--table", name, "--output", file]);
    assert!(saved.status.success(), "{saved:?}");
    assert!(saved.stdout.is_empty());
    assert!(!run(&["--inspect", "-o", file]).status.success());
    assert_eq!(
        std::fs::read(&dest).unwrap(),
        run(&["--dump", "--jsonl", "--table", name]).stdout
    );
    assert_eq!(lines.len(), 4);
    assert_eq!(lines[0]["tables"], 2);
    assert_eq!(lines[0]["selected"], 1);
    assert_eq!(lines[1]["kind"], "MULTIMAP");
    assert_eq!(lines[1]["rows"], 2);
    assert_eq!(lines[2]["table"], name);
    assert_eq!(lines[2]["key"], u128::MAX.to_string());
    assert_eq!(lines[2]["value"], "a\n\t\"");
    assert_eq!(lines[3]["value"], "b");
    for args in [
        &["--inspect", "--table", name, "--table", "missing"][..],
        &["--check", "--dump"],
        &["--jsonl"],
        &["--table", "skip"],
        &["--backup", "foo", "--check"],
    ] {
        let output = run(args);
        assert!(!output.status.success(), "{args:?}");
        assert!(output.stdout.is_empty());
    }
}
