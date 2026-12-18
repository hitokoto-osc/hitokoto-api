# Rust 代码风格

本项目手写 Rust 代码采用 [Google Rust Style Guide](https://google.github.io/styleguide/rustguide.html)，包括服务、测试、示例和构建脚本。遵循其中通用规则及其引用的 Rust 社区惯例。带 Chrome、Fuchsia 等环境标记的专用规则仅在对应环境适用。生成文件由生成器维护。

## 评审时优先检查

| 关注点 | 在本项目中的应用 |
| --- | --- |
| 文件和名字 | 非叶模块负责声明与必要的重导出，实现在叶模块。主类型 `SentenceBundle` 放在 `sentence_bundle.rs`。避免通配导入。类型直接用名，模块级函数调用保留模块名前缀。 |
| API | 用 `IntegrityMode::{Required, Auto}` 表达策略，结构体用具名字段区分范围和偏移。只在需要替换实现或表达共享行为时抽取 trait。 |
| 所有权 | 纯查询借用 `&IndexedSentences` 和切片。跨线程持有快照才共享 `Arc`，同一请求内向下传借用，避免复制整个索引。 |
| 错误 | 可预期失败返回 `Result`，正常无匹配用 `Option`。优先模式匹配，保留错误来源。对必然成立的内部不变量需要断言时，说明依据。外部输入、I/O 和配置失败不得靠 `unwrap()` 或 panic 处理。 |
| 文档 | 公开接口说明输入、单位、错误和边界条件。对 `pick` 写清闭区间、重复分类权重和无结果语义。对发布方法写明调用前置条件和取消边界。 |

## 项目补充约定

- 按锁定的解析器选择 Rust 2024 edition，最低工具链至少满足其 `rust-version = "1.100"`。最终最低版本由完整依赖图和 CI 验证。固定工具链与 `Cargo.lock`，使用稳定版 rustfmt。
- Tokio 处理异步 I/O。不要在 `.await` 期间持有同步锁、ArcSwap 临时 guard 或线程局部随机源。CPU 密集的排序和编码通过有并发上限的阻塞任务完成，只有同步协调者能提交结果。
- 统一使用模块级错误枚举，HTTP 层集中生成兼容响应。禁止在日志、错误链和遥测中泄露连接凭据。默认使用安全 Rust。
- 测试显式注入时间、随机源、临时目录和模拟上游。用同步点控制更新交错，断言新旧读者看见的版本。测试数据不得指向生产服务。

## 用 snafu 设计领域错误

每个模块定义自己的错误枚举，派生 `Debug, Snafu`。调用者根据变体决定动作。错误的 `Display` 只写可对外记录的操作名与安全上下文。保留源错误便于诊断，默认不输出整条错误链。

| 边界 | 错误与处置 |
| --- | --- |
| `config`、`logging` | `ConfigError`、`LogError` 区分文件、格式、校验和初始化失败。启动时不盲目重试。无法安装日志前向 stderr 报告一次。 |
| `index`、`sentence_bundle` | `IndexError` 表达容量、重复键和空包。`LoadError` 补充解析、完整性和构建阶段。查询无匹配用 `None`，由 HTTP 决定响应。 |
| `bootstrap` | `Error` 保存首个致命错误，监督者统一排空后返回。日志使用 `code()` 的稳定值，如 `bundle`、`listener_task` 和 `drain_timeout`。不要解析错误文案决定重试。 |
| `http` | `HttpError::into_response` 统一生成原协议的 400、404、405、413 和脱敏 5xx。保留两种长度错误的原文及 JSONP 行为。兼容响应回显的非法 JSON 也不能写入日志。 |
| 后续同步 | 协调者决定重试策略。临时网络失败可退避重试，校验失败丢弃候选并保留旧版。健康同版跳过用 `Ok(None)`。 |

在产生错误的操作处用 `ResultExt::context` 标识阶段。只在失败时需要构造的上下文用 `with_context`。前置条件用 `ensure!`。例如在句库适配器中可以这样保留具体的解析错误。

```rust
use snafu::{ResultExt as _, ensure};

let source = Bundle::open(FsSource::new(root), OpenOptions::default())
    .await
    .context(ParseSnafu { stage: "manifest" })?;
// 消费完分类流后再检查汇总。
ensure!(stream.summary().is_some(), IncompleteSnafu);
```

不要在每个 `map_err` 中记录再向上返回，也不要用 `format!("{error:?}")` 构造响应。只在负责最终处置的边界记录一次。请求只记录 ID、方法、路由模板、状态和耗时。配置原文、环境值、完整 URI、请求体和凭据不能进入日志。测试同时断言领域变体、对外状态与字节，以及带标记的输入未出现在日志和错误文案中。检查退出前的日志是否已写入文件。

## 工作区检查

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-features --locked
```

这些命令已接入 [Rust CI](../../.github/workflows/rust.yml)。修改可观察行为还需执行[对应阶段的黑盒与故障测试](../spec/2026-12-18-rust-rewrite/tasks.md)。架构与依赖方向见[项目架构](architecture.md)。
