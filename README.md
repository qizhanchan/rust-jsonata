# rust-jsonata

[jsonata-js](https://github.com/jsonata-js/jsonata) 的 Rust 实现。[JSONata](https://jsonata.org/) 是一种查询和转换 JSON 数据的语言。本仓库包含：

- 一个可以嵌入 Rust 程序的库；
- 命令行工具 `jsonata`；
- HTTP 规则服务 `jsonatad`：规则带版本保存在磁盘上，通过接口求值。

特点：

- **兼容**：通过 jsonata-js 2.3.3 的官方测试套件（2,030 条）。有意的差异都列在 [`docs/behavior.md`](docs/behavior.md) 第 5 节。
- **数字不丢精度**：`9007199254740993` 进出都是原值，JS 会变成 `9007199254740992`。
- **快**：在 `tools/bench` 的测试规则上，单线程约为 jsonata-js 的 9 倍（Apple 芯片笔记本，Node 22）。规则编译一次，可以由多个线程同时使用。
- **可以执行不可信的规则**：时间、内存、递归深度和正则步数都有上限。全部代码禁止 `unsafe`（只供测试的内存分配计数器除外）。
- **扩展函数**：内置 `$moment`、`$unescapeHtml`，以及可选的十进制精确求和。

目前只在 macOS（Apple 芯片）上测试过；Linux 的构建、Docker 镜像和 systemd 配置已经写好，但还没有实际运行过。

## 组成

| 目录（`crates/`） | 作用 |
|---|---|
| `jsonata-value` | 值表示、JSON 编解码、精确数字语义 |
| `jsonata-regex` | 带步数预算的 JavaScript 语义正则 |
| `jsonata-ext` | `moment`、`htmlentity` 扩展函数逻辑 |
| `jsonata-parser` | 词法、语法、AST 后处理与导出 |
| `jsonata-format` | `$formatNumber`、`$formatInteger`、日期格式化/解析 |
| `jsonata` | 求值器、内建函数和公共 Rust API |
| `jsonata-cli` | 命令行工具 `jsonata`：`batch`、`ast`、`eval` |
| `jsonatad` | HTTP 规则服务（库 + 二进制） |

## 构建

需要 Rust 1.98（edition 2024）和 Cargo；Node.js 22 只在运行检查脚本时需要。

安装 Rust 推荐使用 [rustup](https://rustup.rs/)（安装后 `cargo`、`rustc` 命令即可用）。在仓库根目录执行：

```sh
cargo build --workspace
cargo build --release --workspace --examples --locked
```

release 可执行文件在 `target/release/`，例如 `target/release/jsonata` 和 `target/release/jsonatad`。下面的脚本会构建、运行全部检查，并把可执行文件复制到 `bin/`：

```sh
tools/accept.sh all
tools/accept.sh e2e
```

## 命令行 `jsonata`

`jsonata` 有三个子命令：

- `jsonata eval EXPR`：从标准输入读取一个 JSON 文档，输出紧凑结果（一行）。
- `jsonata batch`：逐行读取请求 JSON（含 `id`、`expr`、可选的 `data`、`bindings`、`depth`、`timelimit`、`now`），逐行输出结果或错误；`id` 原样返回。
- `jsonata ast`：逐行读取 `{"id":...,"expr":"..."}`，输出 AST 或解析错误。
- 可选参数：`--profile standard|decimal`（`decimal` 只把 `$sum` 切换为十进制精确求和：元素可为数字或十进制字符串，`undefined` 视为 0，非数组参数原样返回；`$moment` 和 `$unescapeHtml` 在两种 profile 下都可用）、`--bindings DIR`（启动时加载 `<name>.json` 全局查找表）。

示例：

```text
$ echo '{"a":42}' | bin/jsonata eval 'a + 1'
43
$ printf '{"id":1,"expr":"a + 1","data":{"a":1}}
{"id":2,"expr":"$sum([1,2,3])"}
' | bin/jsonata batch
{"id":1,"result":2}
{"id":2,"result":6}
$ echo '{"id":1,"expr":"a"}' | bin/jsonata ast
{"id":1,"ast":{"type":"path","steps":[{"type":"name","value":"a","position":1}]}}
```

## HTTP 规则服务 `jsonatad`

`jsonatad` 把有版本的 JSONata 规则保存在数据目录中，通过 HTTP 管理规则并在固定工作线程池里求值；支持鉴权、请求体限制、排队与 503、Prometheus 指标、JSON 行日志和优雅退出。

```sh
./target/release/jsonatad --addr 127.0.0.1:8090 --data-dir ./data
curl -sS -X PUT http://127.0.0.1:8090/v1/rules/demo -d '{"expression":"a + 1"}'
curl -sS -X POST http://127.0.0.1:8090/v1/rules/demo/evaluate -d '{"a":41}'
```

全部参数、端点、响应格式、行为说明和 curl 示例见 [`crates/jsonatad/README.md`](crates/jsonatad/README.md)。

## 在 Rust 程序里嵌入库

`jsonata` crate 的公共 API 是 `compile`、`Session` 和 `Options`。每个线程持有自己的 `Session`，编译结果 `Expr` 可以跨线程共享。下面这个例子同时也是 `crates/jsonata/src/lib.rs` 里的文档测试（可用 `cargo test -p jsonata --doc` 验证）：

```rust
use jsonata::{Options, Session, compile};

let expr = compile(b"a + 1").expect("compile");
let mut session = Session::new();
let out = expr
    .eval_json(&mut session, br#"{"a":1}"#, &Options::default())
    .expect("evaluate");
assert_eq!(out, Some(&b"2"[..]));
```

## 开发

```sh
tools/accept.sh all     # 格式、clippy、全部测试、官方套件、数字精度
tools/accept.sh e2e     # HTTP 服务的端到端测试
```

代码规矩、随机对比脚本和性能测量方法见 [`CONTRIBUTING.md`](CONTRIBUTING.md)，内部结构见 [`docs/design.md`](docs/design.md)。

## 部署

- **Docker**：仓库根目录的 [`packaging/Dockerfile`](packaging/Dockerfile) 是多阶段构建，使用固定版本的官方 Rust 镜像构建，运行时基于 `debian:bookworm-slim`，以数字非 root 用户运行，数据目录为 `/data` 卷，内置不需要 `curl` 的健康检查，并包含 `NOTICE` 与第三方许可证文本。令牌只在运行时从环境变量读取（Dockerfile 中没有 `ARG`/`ENV` 默认值）。先生成权限为 `0600` 的环境文件，再用 `--env-file` 传入，避免令牌出现在命令行参数里：

  ```sh
  # 生成随机令牌并写入权限 0600 的文件（文件内容是一行 JSONATAD_TOKEN=<随机十六进制>）
  (umask 077; printf 'JSONATAD_TOKEN=%s\n' "$(openssl rand -hex 32)" > jsonatad.env)
  docker build -f packaging/Dockerfile -t rust-jsonata .
  docker run --rm --env-file jsonatad.env -v jsonata-data:/data -p 8090:8090 rust-jsonata
  ```

  也可以用 `-e JSONATAD_TOKEN`（值由调用者环境传入：先 `set -a; . ./jsonatad.env; set +a`，再在命令里写 `-e JSONATAD_TOKEN`），不要把令牌直接写在命令行上。

- **systemd**：[`packaging/jsonatad.service`](packaging/jsonatad.service) 使用 `DynamicUser`、`StateDirectory`、`EnvironmentFile=/etc/jsonatad/jsonatad.env` 和一组沙箱/加固选项；把 `jsonatad` 安装到 `/usr/local/bin/jsonatad` 后，把令牌文件安装为 root 所有、模式 `0600` 再启用该单元：

  ```sh
  (umask 077; printf 'JSONATAD_TOKEN=%s\n' "$(openssl rand -hex 32)" > jsonatad.env)
  sudo install -d -m 0755 /etc/jsonatad
  sudo install -m 0600 -o root -g root jsonatad.env /etc/jsonatad/jsonatad.env
  rm jsonatad.env
  sudo systemctl daemon-reload
  sudo systemctl enable --now jsonatad
  ```

- **预编译产物**：推送 `v*` 标签后，发布流程会生成压缩包，包含 `jsonata`、`jsonatad`、本 README、`NOTICE`、第三方依赖的许可证文本 `THIRD_PARTY_LICENSES.txt` 和 `SHA256SUMS`。

## 第三方声明

本项目移植或参考了 jsonata-js、moment、he、decimal.js 和 V8 的部分代码、行为与测试数据，来源和许可证见 [`NOTICE`](NOTICE)。
