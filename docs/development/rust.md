# Rust 代码风格

本项目手写 Rust 代码采用 [Google Rust Style Guide](https://google.github.io/styleguide/rustguide.html)，包括服务、测试、示例和构建脚本。遵循其中通用规则及其引用的 Rust 社区惯例。带 Chrome、Fuchsia 等环境标记的专用规则仅在对应环境适用。生成文件由生成器维护。

## 评审时优先检查

| 关注点 | 在本项目中的应用 |
| --- | --- |
| 文件和名字 | 非叶模块负责声明与必要的重导出，实现在叶模块。主类型 `SentenceBundle` 放在 `sentence_bundle.rs`。避免通配导入。类型直接用名，模块级函数调用保留模块名前缀。 |
| API | 用 `IntegrityMode::{Required, Auto}` 表达策略，结构体用具名字段区分范围和偏移。只在需要替换实现或表达共享行为时抽取 trait。 |
| 所有权 | 纯查询借用 `&SentenceBundle` 和切片。跨线程持有快照才共享 `Arc`，同一请求内向下传借用，避免复制整个索引。 |
| 错误 | 可预期失败返回 `Result`，正常无匹配用 `Option`。优先模式匹配，保留错误来源。对必然成立的内部不变量需要断言时，说明依据。外部输入、I/O 和配置失败不得靠 `unwrap()` 或 panic 处理。 |
| 文档 | 公开接口说明输入、单位、错误和边界条件。对 `pick` 写清闭区间、重复分类权重和无结果语义。对发布方法写明调用前置条件和取消边界。 |

## 项目补充约定

- 按锁定的解析器选择 Rust 2024 edition，最低工具链至少满足其 `rust-version = "1.100"`。最终最低版本由完整依赖图和 CI 验证。固定工具链与 `Cargo.lock`，使用稳定版 rustfmt。
- Tokio 处理异步 I/O。不要在 `.await` 期间持有同步锁、ArcSwap 临时 guard 或线程局部随机源。CPU 密集的排序和编码通过有并发上限的阻塞任务完成，只有同步协调者能提交结果。
- 统一使用模块级错误枚举，HTTP 层集中生成兼容响应。禁止在日志、错误链和遥测中泄露连接凭据。默认使用安全 Rust。
- 测试显式注入时间、随机源、临时目录和模拟上游。用同步点控制更新交错，断言新旧读者看见的版本。测试数据不得指向生产服务。

## Rust 工作区建立后的检查

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-features --locked
```

这些命令已接入 [Rust CI](../../.github/workflows/rust.yml)。修改可观察行为还需执行[对应阶段的黑盒与故障测试](../spec/2026-12-18-rust-rewrite/tasks.md)。架构与依赖方向见[项目架构](architecture.md)。
