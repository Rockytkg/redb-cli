# redb-cli

使用类 SQL 命令浏览和编辑 [redb](https://github.com/cberner/redb) 数据库，也可以只读分析现有文件。构建需要 Rust 1.89 或更新版本。

```sh
cargo build --release --locked
cargo install --path . --locked
```

## 只读分析

```sh
redb-cli --inspect mydata.redb
redb-cli --dump mydata.redb -o database.txt
redb-cli --dump --raw mydata.redb -o database-hex.txt
redb-cli --inspect --jsonl mydata.redb
redb-cli --dump --jsonl --table users --table tags mydata.redb -o selected.jsonl
```

| 参数 | 输出 |
|---|---|
| `--inspect` | 文件大小以及每张用户表的类型、键值宽度、行数、树高、页数、数据量、元数据量和碎片量 |
| `--dump` | 表统计与所有键值对。每条记录包含以制表符分隔的两个带引号字段，其中的换行和控制字符会转义 |
| `--dump --raw` | 表统计与所有键值对，键和值使用十六进制保留完整原始编码 |

分析和导出在同一个只读快照中完成。导出逐行写到带缓冲的输出流，内存无需容纳整张表。Multimap 的每个键值关联占一行。只读模式要求文件已经存在且未被写进程打开，任何打开或读取错误都会报告。它不会执行数据库恢复或文件迁移。

### 脚本与大库导出

- `--table NAME` 按原始表名精确匹配，可重复指定。重复项只输出一次，按表名排序。任一表缺失时，命令在输出前失败。
- `--jsonl` 每行一个 JSON 对象。`event=database` 提供文件大小、用户表总数和选中数量，接着每张表先输出 `event=table` 及统计信息。变长列的宽度为 `null`。使用 `--dump` 时，每条关联再输出一行 `event=row`，包含 `table`、`key` 和 `value`。键值统一为字符串，避免 128 位整数精度损失。需要保留字节编码时加 `--raw`。
- `-o PATH` 或 `--output PATH` 在目标目录写临时文件，成功后发布，拒绝覆盖现有文件。默认写标准输出，读取中途出错时可能已有部分输出，脚本应检查退出码。避免用 shell 的 `>` 指向已有数据库，shell 会在命令启动前截断文件。

## 离线备份与完整性校验

先关闭写入数据库的应用。两个命令都以只读方式打开源文件，复制期间持有共享锁，无法加锁时退出。成功返回 0，执行失败返回 1，参数错误返回 2。

```sh
redb-cli --backup snapshot.redb mydata.redb
redb-cli --check snapshot.redb
```

- `--backup DEST SOURCE` 逐字节复制整个文件，包括未使用空间和可能残留的旧数据。发布前用 redb 只读打开副本，拒绝覆盖已有目标。请按源库的敏感级别保护备份。可打开仅表示通过打开检查，完整校验需另行执行。
- `--check FILE` 在系统临时目录创建独立副本，再调用 redb 的 `check_integrity()`。请预留至少一个数据库大小的可用空间。需要恢复、校验失败或仅在修复后可用时均返回失败。源文件保持原样。校验范围由 redb 引擎决定，不验证业务数据含义。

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

### 交互式命令引导

默认使用中文。启动时可以指定 `redb-cli --lang en mydata.redb`，进入后用 `.lang zh` 或 `.lang en` 即时切换。切换仅影响当前进程，保留连接和事务，SQL 关键字、表名、用户数据以及 JSONL 字段保持原样。

| 操作 | 效果 |
|---|---|
| `?` | 立即显示当前光标处的帮助，保留输入与光标位置 |
| `sel?` / `SELECT ?` | 前者按前缀查找命令，后者列出下一步可选项 |
| Tab | 补全关键字、表名、类型或 `.open` 路径。多个匹配时扩展公共前缀，再按 Tab 查看列表 |
| → | 在行末接受可插入的提示。方括号内的选项和参数占位符仅供参考 |
| ↑ / ↓ | 查阅当前会话的命令历史 |
| Ctrl+C | 取消当前输入。已开始的事务仍需显式提交或回滚 |
| `.help select` | 只查看指定命令或前缀的语法 |
| `.close` | 断开数据库连接并保留命令行，活动事务期间拒绝断开 |

例如，输入 `sel` 按 Tab，再输入 `* FROM ` 后按 `?` 即可查看表名。选好表后输入空格并按 `?`，界面会显示如下选项。

```text
redb(mydata.redb)> SELECT * FROM users ?
  WHERE          按键筛选
  ORDER BY       按键排序
  LIMIT          限制行数
  OFFSET         跳过行数
  \G             纵向显示
  <cr>           执行命令
```

`<cr>` 表示可以按回车提交当前输入。帮助不会执行语句。字符串、反引号标识符和 SQL 注释内的问号保留原义。输入未闭合的 SQL 括号后按回车可续行。

写事务期间提示符变为 `redb(mydata.redb)(txn)#`。表名补全包含当前事务新建的表，并在回滚后更新。包含空格或关键字的表名自动添加反引号。含控制字符的表名不在补全列表中显示。写入和按键删除的补全列表会过滤 Multimap 表。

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

## 自动发布

将 `Cargo.toml` 的版本号和更新后的 `Cargo.lock` 一起提交，再向 GitHub 推送与版本号一致的 `v` 标签。例如，当前版本为 `0.1.0` 时执行以下命令。

```sh
git tag -a v0.1.0 -m "redb-cli v0.1.0"
git push origin v0.1.0
```

[Release 工作流](.github/workflows/release.yml) 在 Linux（glibc）和 macOS 上分别构建 x86_64、ARM64，在 Windows 上构建 x86_64。所有平台通过测试和版本检查后，工作流会自动生成发布说明，并将压缩包和 `SHA256SUMS` 上传到 GitHub Releases。形如 `v0.2.0-rc.1` 的标签会生成预发布版本。

每个压缩包包含可执行文件、README 和许可证。将下载的压缩包和校验文件放在同一目录，在 Linux 上运行 `sha256sum --check --ignore-missing SHA256SUMS`，或在 macOS 上运行 `shasum -a 256 *.tar.gz` 与 `SHA256SUMS` 逐项比对。Windows 用户可用 PowerShell 的 `Get-FileHash *.zip -Algorithm SHA256` 与校验文件逐项比对。
