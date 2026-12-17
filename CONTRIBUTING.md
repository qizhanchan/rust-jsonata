# 开发指南

先读 [`docs/design.md`](docs/design.md)（结构）和 [`docs/behavior.md`](docs/behavior.md)（行为）。语义拿不准时以 jsonata-js 的源码为准，不要猜，也不要为了让某个用例通过而写特判。

## 代码规矩

- 禁止 `unsafe`。非测试代码不用 `unwrap`/`expect`/`panic!`；由外部输入决定的下标用 `get`。
- 可能溢出的整数运算用 `checked_*`（发布版也开着溢出检查，溢出会 panic）。`f64 as i64` 会饱和，先判断范围。
- 不要用 `format!`/`to_string()` 输出规则里的 `f64`，一律用 `jsonata_value::append_number`。两个最短写法一样近时，Rust 向上取，JS 取偶数：`1637105180416256.25` 在 Rust 里是 `….3`，在 JS 里是 `….2`。
- 字符串内容可能是 WTF-8（含落单代理），内部用 `&[u8]`；不要用 `from_utf8_lossy` 悄悄改数据。
- 借用冲突时先取出下标或标量再改，不要靠克隆大对象绕过。热路径上不分配。
- 不写重复一遍通用路径语义的快速路径，两处逻辑迟早会不一致。
- 公共项写文档注释。一个文件一般不超过 800 行。

## 检查

```sh
tools/accept.sh all     # 格式、clippy、全部测试、AST、官方套件、数字精度
tools/accept.sh e2e     # HTTP 服务的端到端测试
```

`tools/accept.sh` 也可以只跑一部分：`lint`、`value`、`regex`、`ext`、`format`、`parser`、`suite [组名]`、`precision`。
环境变量 `JSONATA_POISON=1` 会把释放的内存填成垃圾，`JSONATA_FROZEN_INPUT=1` 把输入放进只读共享区；改动内存管理后，用它们重跑 `node tools/check-suite.mjs bin/jsonata`。

## 随机对比与恶意输入

`tools/fuzz/` 里的脚本把本项目和 jsonata-js、V8、moment、he 逐条对比，或者检查恶意输入是否会变慢、崩溃。每个脚本开头写了用法。改了哪部分就跑对应的脚本：

| 改动 | 脚本 |
|---|---|
| 数字、JSON 编解码 | `value-fuzz.mjs`、`value-ties.mjs`、`value-strings.py`、`value-collide.py` |
| 语法解析 | `ast-fuzz.mjs`、`parser-hostile.py` |
| 正则、数字和日期格式化 | `regexfmt/` |
| `$moment`、`$unescapeHtml` | `moment/` |
| 求值器 | `eval/fuzzeval.mjs`、`edge.mjs`、`hostile.py`、`cpu.py`、`collide.py` |
| 只改性能、不改行为 | `eval/oldnew.mjs 旧程序 新程序`：输出必须逐字节相同 |

对比脚本需要参考实现的源码，放在不入库的 `third_party/` 下：

- `third_party/jsonata-js`：jsonata-js 2.3.3 的仓库；
- `third_party/npm/{moment,he,decimal.js}`：moment 2.29.4、he 1.2.0、decimal.js 10.4.3 的 npm 包。

## 性能

```sh
cargo build --release -p jsonata --example bench
target/release/examples/bench tools/bench/data/rules.json tools/bench/data/cases.jsonl tools/bench/data/bindings 1000 1
python3 tools/bench/scale.py target/release/examples/bench tools/bench/data     # 多线程扩展性
```

最后一个参数是线程数。比较两个版本时交替运行，取中位数。
