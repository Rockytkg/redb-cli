# redb-cli

使用类 SQL 命令浏览和编辑 [redb](https://github.com/cberner/redb) 数据库，也可以只读分析现有文件。构建需要 Rust 1.89 或更新版本。

```sh
cargo build --release --locked
cargo install --path . --locked
```

## 只读分析

```sh
redb-cli --inspect mydata.redb
redb-cli --dump mydata.redb > database.txt
redb-cli --dump --raw mydata.redb > database-hex.txt
```

| 参数 | 输出 |
|---|---|
| `--inspect` | 文件大小以及每张用户表的类型、键值宽度、行数、树高、页数、数据量、元数据量和碎片量 |
| `--dump` | 表统计与所有键值对。每条记录包含以制表符分隔的两个带引号字段，其中的换行和控制字符会转义 |
| `--dump --raw` | 表统计与所有键值对，键和值使用十六进制保留完整原始编码 |

分析和导出在同一个只读快照中完成。导出逐行写到带缓冲的输出流，内存无需容纳整张表。Multimap 的每个键值关联占一行。只读模式要求文件已经存在且未被写进程打开，任何打开或读取错误都会报告。它不会执行数据库恢复或文件迁移。

## 交互式操作

```sh
# 打开或创建文件
redb-cli mydata.redb
# 也可以先进入 Shell，再输入 .open 路径
redb-cli
```

```sql
CREATE TABLE users (I64, STRING);
INSERT INTO users VALUES (1, 'Alice');
INSERT INTO users VALUES (2, 'Bob');
SELECT * FROM users WHERE key >= 1 ORDER BY key DESC LIMIT 10;
SELECT COUNT(*) FROM users;
DESCRIBE users;
SHOW TABLES;
DELETE FROM users WHERE key = 2;
SELECT * FROM users\G
```

- `SELECT *` 支持 `=`、`!=`、`<>`、`<`、`<=`、`>`、`>=` 和 `BETWEEN … AND …`，按键过滤。
- `ORDER BY key ASC|DESC` 使用 redb 的键顺序。默认升序。Multimap 的倒序也会反转同一键下的值顺序。
- `LIMIT n OFFSET m` 对筛选后的行分页。无过滤的 `COUNT(*)` 读取表长度。有过滤时统计匹配行，分页不影响计数。
- `DESCRIBE` 和 `SHOW TABLES` 支持普通表和 Multimap。需要引用包含空格、标点或 SQL 关键字的表名时，可以使用反引号。
- `INSERT` 按键写入或覆盖普通表记录。`DELETE` 支持按键等值删除。`DROP TABLE` 支持普通表和 Multimap。
- `BEGIN` 后，查询和表目录能看到该事务内的变更。`COMMIT` 提交，`ROLLBACK` 回滚。退出时回滚未提交事务。
- `.info` 查看数据库整体统计。`.compact` 在没有活动事务时回收空间。`.tables` 等同于 `SHOW TABLES`。`.help` 打印帮助。

## 类型与兼容范围

| 可创建的类型 | 用法 |
|---|---|
| `I8`、`I16`、`I32`、`I64`、`I128`、`U8`、`U16`、`U32`、`U64`、`U128` | 键和值。越界输入会报错 |
| `BOOL`、`CHAR`、`UNIT` | 键和值。使用 `NULL` 表示 unit `()` |
| `STRING`、`STR_KEY` | 键和值，分别对应 redb 的 `String` 和 `&str` |
| `BYTES`、`BYTES_KEY` | 键和值，对应 `&[u8]`。例如用 `'0x00ff'` 写入两个字节 |
| `F32`、`F64` | 仅用于值 |

兼容性以锁定的 **redb 4.1.0** 为准，由 redb 负责文件打开、版本检查和事务。常见内置元组、数组、`Option` 和 `Vec` 可以解码为可读内容。注册在应用程序中的自定义类型仍可读取原始字节，其语义需要应用自己的编解码器。CLI 对复合或自定义键支持沿原生顺序遍历和分页，条件查找与修改要求已知的键编码和比较器。Multimap 的键值对当前只支持读取和导出，也可整表删除。

分析范围包括 redb 可打开快照内的用户表。系统表、回收页、历史版本以及损坏文件的取证与恢复不在该命令的范围内。对于 redb 4.1 已不支持的旧文件格式，请使用对应的 redb 迁移工具。

## 实现与性能

`engine/types` 负责读取 redb 的类型元数据和选择编解码器，`engine/query` 使用 redb 的 B 树游标执行查询。等值及范围条件直接定位索引，倒序使用游标反向读取，达到 `LIMIT` 即停止。交互式表格会缓存输出行以确定列宽。大表的完整导出宜使用 `--dump`。

```sh
cargo test --locked
cargo test --release --locked benchmark_indexed_queries -- --ignored --nocapture
```

## 许可证

MIT
