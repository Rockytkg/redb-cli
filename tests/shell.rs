use std::{
    io::Write,
    process::{Command, Stdio},
};

#[test]
fn session_language_switch_and_transaction_catalog() {
    let dir = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_redb-cli"))
        .args(["--lang", "en"])
        .arg(dir.path().join("shell.redb"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(
            "BEGIN;
CREATE TABLE ephemeral (I64, STRING);
SELECT * FROM ?
.close
ROLLBACK;
SELECT * FROM ?
.lang zh
.help select
CREATE TABLE `订单 表` (U64, STRING);
INSERT INTO `订单 表` VALUES (1,'x?y');
.lang en
SELECT * FROM `订单 表`;
.close
SHOW TABLES;
EXIT
"
            .as_bytes(),
        )
        .unwrap();
    let output = child.wait_with_output().unwrap();
    let out = String::from_utf8(output.stdout).unwrap();
    let err = String::from_utf8(output.stderr).unwrap();
    assert!(output.status.success());
    let (active, rest) = out.split_once("Rolled back.").unwrap();
    assert_eq!(active.matches("ephemeral").count(), 2, "{out}");
    assert!(!rest.contains("ephemeral"));
    for text in [
        "查询或计数",
        "已写入表",
        "Language set to English",
        "key",
        "value",
        "x?y",
        "Disconnected",
        "Bye!",
    ] {
        assert!(out.contains(text), "{out}");
    }
    assert!(err.contains("Run COMMIT or ROLLBACK first."), "{err}");
    assert!(err.contains("No database open"), "{err}");
}
