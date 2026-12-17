# 设计

rust-jsonata 是 [jsonata-js](https://github.com/jsonata-js/jsonata) 的 Rust 实现：一个可嵌入的库、一个命令行工具和一个 HTTP 规则服务。
对外行为见 [`behavior.md`](behavior.md)，本文件说明内部结构和这样设计的原因。

## 1. 目标

1. 通过 jsonata-js 的官方测试套件；有意的差异都写进 behavior.md 第 5 节。
2. 数字不丢精度（behavior.md 第 1 节）。
3. 规则编译一次、多线程只读共享；求值 shared nothing，稳态零分配（第 5 节）。
4. 不可信的规则和输入不能让进程崩溃、卡死或耗尽内存。
5. 能长期维护：依赖少、没有 `unsafe`、每个 crate 可单独测试。

## 2. 工作区

edition 2024，单一 workspace，版本和 lint 统一写在根 `Cargo.toml`，提交 `Cargo.lock`。

| crate（`crates/`） | 内容 | 依赖 |
|---|---|---|
| `jsonata-value` | `Val`、`Store`、JSON 编解码、数字语义 | — |
| `jsonata-regex` | JS 语义的回溯正则，带步数预算 | — |
| `jsonata-ext` | 扩展函数的纯逻辑：`moment`、`htmlentity` 两个模块 | — |
| `jsonata-parser` | 词法、语法、AST 后处理、签名解析、AST 导出 | value |
| `jsonata-format` | `$formatNumber`、`$formatInteger`、日期格式化与解析 | value |
| `jsonata` | 求值器、内建函数、公共 API | 以上全部 |
| `jsonata-cli` | 二进制 `jsonata`：`batch`、`ast`、`eval` | jsonata、parser、value（行协议也用自己的 JSON 编解码，不丢精度） |
| `jsonatad` | 二进制 `jsonatad`：HTTP 服务 | jsonata |

依赖方向只能自下而上。纯函数 crate（regex、ext）不知道 `Val` 的存在，只收发 `&str`/`&[u8]`/数字。

**第三方依赖白名单**：引擎各 crate 只用 std + `memchr` + `stacker` + `foldhash`（带随机种子的快速哈希）。服务端另有 `tokio`、`hyper`/`hyper-util`、`serde`/`serde_json`（只用于服务自己的信封和落盘文件，
用户数据一律走 `jsonata-value`）、`subtle`、`clap`。开发依赖 `proptest`，以及 `serde_json`（只给测试和对比驱动解析用例）。新增依赖要有充分的理由。
不用现成的 `regex`（没有反向引用、环视）、`chrono`、`serde_json` 来处理规则里的数据：它们的语义和 JS 不同，或者没有步数预算。

## 3. 值

`Val` 是 16 字节、`Copy` 的枚举，内容放在 `Store` 里用下标引用。求值器因此没有生命周期和所有权问题，也不需要 `Rc`。

```rust
#[derive(Clone, Copy)]
pub enum Val {
    Undef, Null, Bool(bool),
    Int(i64),        // 精确整数
    Num(f64),        // 其它数
    Big(Str),        // i64 / f64 都装不下的数字，保留原文
    Str(Str),        // Store 字节池里的一段，UTF-8；落单代理按 WTF-8 存，所以对外是 &[u8]，不是 &str
    Arr(ArrId), Obj(ObjId),
    Func(FuncId),    // 由求值器解释
}
pub struct Str { off: u32, len: u32 }     // ArrId / ObjId / FuncId 都是 u32 的 newtype
```

- `Store` = 字节池 + 值池 + 条目池 + 数组记录 + 对象记录，全是 `Vec`。`reset()` 只清长度、保留容量；`mark()`/`rollback()` 释放中间结果。
- 数组记录带标志位（Sequence、KeepSingleton、Cons、OuterWrapper、TupleStream）；建好后元素不改。
- 对象保持插入顺序，重复键后者胜、位置不变；≤16 键线性比，更多用开放寻址下标表。构造和查找都不能是平方级。
  键的哈希必须带进程级随机种子：固定种子的哈希可以被批量构造碰撞，5.6 MB 的请求就能占满一个核好几秒。
- 每个数组、对象记录深度，超过 1000 报 `U1003`，所以后面所有递归都有界。
- 字节上限（默认 1 GiB，最大 2 GiB − 1）超过报 `U1002`；所有增长都走一个记账函数。
- **只读底座**：`FrozenStore` 是建好后冻结的 `Store`，放在 `Arc` 里由所有线程共享，用来装启动时加载的全局查找表。`Store` 可以挂一个底座；
  `Str.off`、`ArrId`、`ObjId` 的最高位为 1 表示内容在底座里。求值时直接引用，不复制；`reset`、`rollback`、记账都不涉及底座。

## 4. 解析器与求值器

- `Program { nodes: Vec<Node>, .. }`，子节点是 `NodeId(u32)`；编译后不可变，`Send + Sync`，放在 `Arc` 里。名字去重成 `Symbol(u32)`。
- 错误位置是 UTF-16 码元下标（同参考实现）。
- `Interp<'p>` 持有一次求值的可变状态；节点按引用取，不克隆。环境帧是下标池，绑定是池里的链表；`Func(id)` 指向函数表（内建、lambda、偏函数、transform、正则、`next`、moment 对象）。
- 尾调用用跳板，不吃栈。递归上限报 `D1011`，时间上限报 `D1012`，正则步数用完报 `U1004`；在函数调用、循环和大块复制处检查。
- 栈：求值入口和深递归处用 `stacker::maybe_grow`，调用方在任何线程上求值都不会栈溢出。

## 5. 公共 API 与并发

```rust
let expr = jsonata::compile("a + 1")?;                    // Expr: Send + Sync，克隆只加引用计数
let mut session = jsonata::Session::new();                // 每个线程一个，反复使用
let out: Option<&[u8]> = expr.eval_json(&mut session, br#"{"a":1}"#, &opts)?;   // None = undefined；借用 session 的输出缓冲
```

- `Session` 拥有求值所需的全部可变内存（Store、环境、栈、正则草稿、输出缓冲），反复使用，稳态下不调用分配器。
- 共享数据（`Program`、全局查找表、内建函数表）求值期间只读：没有锁、没有引用计数变动。
- `Options`：深度、时间、内存上限、固定时钟 `now`、`Profile`（Standard/Decimal）、bindings、`Globals`。
- 错误是一个类型：`Error { code, position, token, value }`，实现 `std::error::Error`；`code` 是枚举，`as_str()` 给出 `"T2001"` 这样的字符串。

## 6. HTTP 服务

行为见 behavior.md 第 3 节。结构：

- tokio 只管网络；求值在固定数量的 OS 线程里做，各自拥有一个 `Session`，从有界队列取任务，结果经 oneshot 送回。编译规则也放在这些线程。
- 求值外面包 `catch_unwind`：panic 记日志、返回 500、丢弃该线程的 `Session` 换新的，服务不退出。所以发布配置保持 `panic = "unwind"`。
- 直接用 hyper，不要 Web 框架：接口少，而连接级的控制（先回 401 再收尾、断连即取消、接收限额）框架帮不上忙。
- 在途请求体的总字节数有上限（默认 1 GiB），超过返回 503。
- 令牌在读请求体之前检查；请求头和请求体都有接收超时；请求体边收边计数，超限立即 413。
- 每条规则只常驻最新版本的编译结果；旧版本只留文本，用到才编译，放进小缓存。
- 读规则表用 `ArcSwap` 式的整体替换（`RwLock<Arc<..>>` 即可），求值期间不持锁。

## 7. 对不可信输入的防护

规则和数据都可能是恶意的，下面几条是硬性要求，各有测试：

| 风险 | 要求 |
|---|---|
| 经 `$map` 等内建函数递归打垮进程 | 内建函数回调用户函数也计入深度 |
| `$eval` 递归、`$split(s,"")` 等绕过时间限制 | 所有循环都走同一个检查点 |
| 平方级的内建函数或解析 | 对输入长度至多 O(n log n)，有规模测试 |
| 中间结果到最后才释放 | 求值循环用 `mark`/`rollback` 及时释放 |
| 恶意正则指数爆炸 | 步数预算由一次求值内的所有匹配共享 |
| 哈希碰撞攻击 | 哈希带进程级随机种子 |
| 恶意表达式耗尽编译时的内存 | 编译的时间和内存对表达式长度线性，超过预算报 `U1003` |
| 处理过一次大输入后一直占着峰值内存 | `Session` 每次求值后按上限收缩缓冲区 |

## 8. 质量门槛

- 每个 crate `#![forbid(unsafe_code)]`。唯一的例外是只供测试的 `crates/alloc-probe`（计数分配器）。
- `cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test` 都过。
- 非测试代码不用 `unwrap`/`expect`/`panic!`/直接下标访问不可信的位置；确实不可能失败的，写明理由。
- 发布配置：`opt-level = 3`、`lto = "thin"`、`codegen-units = 1`、`overflow-checks = true`、`debug = "line-tables-only"`。
