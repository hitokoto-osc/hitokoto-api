# hitokoto-api 开发指南

Rust 版的目标是用一个可独立运行的程序替换 v2.0.0。单进程内的 HTTP 线程共享同一份只读句子索引，每个请求只取一次快照。同步任务在后台构建候选版本，验证并提交成功后才发布。请求统计由独立存储层负责，默认每 10 秒批量提交到 redb。网易云扩展与缓存延后。

**文档状态**为本期实施方案，基线是 `rewrite/rust` 分支起点 `cf5f71708622a12281c2e0178867dc654aee1b33`。Rust 服务位于 [crates/hitokoto-api](../../crates/hitokoto-api)，v2 对照仍在 `apps/api` 和 `packages/sentence-store`。部署旧版请看 [2.0 迁移说明](../migration-2.0.md) 和 [发布说明](../release-notes-2.0.0.md)。

| 想了解什么 | 从这里开始 |
| --- | --- |
| 模块如何分层，谁能写状态，请求如何取句 | [项目架构与状态归属](architecture.md) |
| 编写和评审手写 Rust | [Google Rust 代码风格与项目约定](rust.md) |
| 为什么选 ArcSwap，如何接入上游解析器，更新中断如何恢复 | [组件选型与快照设计](../spec/2026-12-18-rust-rewrite/design.md) |
| 缓存可否丢弃，统计如何保证持久，文件压缩与页缓存有何区别 | [存储与统计调研](../spec/2026-12-18-rust-rewrite/storage.md) |
| 如何拆 PR，怎样证明兼容，什么时候切换或回退 | [实施与验收](../spec/2026-12-18-rust-rewrite/tasks.md) |

长期约定维护在 `docs/development/`。设计取舍、待定事项与实施记录按主题归入 `docs/spec/YYYY-MM-DD-主题/`，同目录的 `design.md` 和 `tasks.md` 配套阅读。实现合入时同步更新架构指南中的实际边界，在任务页记录验收证据。

## 从本地包启动 Rust 服务

在仓库根目录执行以下命令。样本 v1.0.1 包含摘要与字节数，满足默认的 `required` 策略。

```sh
cargo build --locked
env 'HITOKOTO_SENTENCES__LOCAL_DIR=packages/test-fixtures/bundle/v1.0.1' \
    'HITOKOTO_SERVER__HOSTS=127.0.0.1' ./target/debug/hitokoto-api
```

也可以把下面的 YAML 保存到本地文件，再运行 `cargo run --locked -- -c <文件路径>`。默认配置位于 `HITOKOTO_DATA_DIR/config.yml`，未设置数据目录时使用可执行文件旁的 `data/`。`-c/--config_file` 先确定目标文件，程序只读取该文件同目录的可选 `.env`。从高到低依次为进程环境变量、显式 `-D`、`.env`、YAML 和内置默认值。进程环境与 `.env` 的配置项统一使用 `HITOKOTO_` 前缀，层级使用双下划线，例如 `HITOKOTO_SERVER__PORT=8010`。不再支持点分命令行选项或无前缀覆盖。升级前请核对[破坏性变更及迁移示例](../migration-rust.md)，尤其是监听范围与本地句库目录。

数据目录中若有旧 `config.json` 且目标 YAML 缺失，程序在目标同目录写临时文件，同步并重读验证后以不覆盖方式安装。原 JSON 保留。两者并存时告警并使用 YAML。默认错误日志为数据目录下的 `logs/hitokoto_error.log`，可通过 `log_path` 修改。

```yaml
server:
  hosts: ['127.0.0.1']
  port: 8000
sentences:
  local_dir: packages/test-fixtures/bundle/v1.0.1
```

访问 `http://127.0.0.1:8000/ping` 和 `http://127.0.0.1:8000/?c=k`。使用独立的 `HITOKOTO_DATA_DIR` 测试不同来源。启动优先恢复数据目录下 `sentences/current` 指向的快照，其次扫描 `snapshots/`，本地无有效副本时才同步。单个数据目录仅供一个写入实例使用。

## 启动欢迎信息

监听器和后台任务启动后，交互式终端会在 `HTTP ready` 之后收到一张启动信息卡。只写 stderr 一次。非终端、JSON 日志、CI、就绪 INFO 被过滤、终端尺寸未知或不足 24 列 × 4 行时不输出。原有日志和 stdout 保持不变。

| 进程环境变量 `HITOKOTO_BANNER` | 行为 |
| --- | --- |
| `auto`（默认） | 优先识别本地终端，在可靠支持的情况下选择 Kitty、iTerm2 Inline 或 Sixel。证据不足时退到半块或纯文本。 |
| `halfblock` | 不查询终端，使用单紫色半块，按本地色深降级。 |
| `plain` | 仅输出文字，非法选项也采用此模式。 |
| `off` | 关闭欢迎信息，保留就绪日志。 |

非空 `NO_COLOR`、`TERM=dumb` 禁用图片和颜色。低于 80 列 × 14 行时改为单列文本，保留所有运行字段。宽屏且可显示 Unicode 时，从当前索引尝试抽取至多三条短句，连同出处和分类一起检查控制字符和显示宽度。放不下时退回经典句或省略底栏。此操作不发 HTTP 请求，不计入请求量。

`Ready` 从进入服务启动流程计至监听器与后台任务启动，不含探测。监听地址使用实际端口，通配地址的探活 URL 指向同一网络空间内的回环地址。`Updated` 是发布方时间，`Last sync` 是本机提交该代快照的时间，重启恢复后显示 `unknown (recovered)`。`Next sync` 与调度器共享首次计划时间。时间按上海时区显示。

只有本地 Unix 前台、stdin 和 stderr 连接同一终端且无待处理输入时，自动模式才可能主动查询。查询共用 30 毫秒和 4 KiB 回包预算。短超时仍可能遇到用户同时按键或终端迟回，需完全避免查询时选 `halfblock`、`plain` 或 `off`。Windows 仅使用被动证据，SSH 和终端复用器不发送图片或查询。

## 配置文件的 JSON Schema

将 [Rust 配置示例](../../crates/hitokoto-api/config.example.yml) 与 [config.schema.json](../../crates/hitokoto-api/config.schema.json) 放在同一目录，编辑器即可通过文件首行关联 Schema。已有配置见[关联方法](../migration-rust.md#为-configyml-启用补全和校验)。

修改配置字段、默认值或约束后，从仓库根目录运行以下命令，并提交生成的 JSON。生成器仅在测试中依赖 `schemars`。常规 Rust 测试会检查提交的文件是否最新，Ajv 测试会校验示例和错误输入。

```sh
cargo test --locked --lib write_config_schema -- --ignored
cargo test --locked --lib config::
pnpm -F @hitokoto/api test unit/rust-config-schema.test
```

## 同步与回退

- 设置 `sentences.local_dir` 后所有镜像读取都走本地目录。留空时走 HTTP，`index_url` 指向清单，`files_url` 支持 `{bundle_version}`，留空沿用清单同目录。默认地址见 [v2 配置样例](../../apps/api/config.example.yml)。
- 默认每半小时按上海时间检查一次，六段 `sync_cron` 为 `1 */30 * * * *`。`timeout_ms` 默认 30000，单个记录文件解压后上限 `max_file_bytes` 默认 67108864。`integrity: required` 要求全部记录声明 SHA-256 与大小，兼容无摘要旧包才使用 `auto`。
- 首次同步默认共尝试 3 次。后台更新失败继续服务当前版本。`retain` 默认保留 2 份快照，含当前版本。可通过 `/status` 的 `server_status.hitokoto.last_updated` 观察切换。

## 统计、状态与旧版迁移

`/status` 组合当前句库和两份后台摘要。系统内存以 MiB 为单位，`server_status.memory.usage` 改报本进程 RSS，升级后需重设告警基线。每秒更新请求摘要，当前状态请求计入下一次采样。所有请求均入总数，只有与 `requests.hosts` 完全匹配的 Host（含端口）单独计数。公开列表还需符合 `LIMITED_HOSTS` 且累计非零。

最近 60、3600、86400 秒与两组图表使用已观测次数，缺档不外推。小时图 24 项，分钟图仅全局 5 项，均最新在前。访问 `/status?coverage=1` 可在 `requests.coverage` 看到对应的观测秒数。次数为 0 时，覆盖 0 秒表示未知，覆盖 60 秒才代表完整一分钟内没有访问。停机时间、未提交的尾段和新增主机启用前的时间均不补齐。

1. 停止旧服务，保留数据目录。第一次创建 `requests.redb` 时，优先导入同目录的 `requests.json`。历史累计不进入窗口。文件无效时先修复，程序不会忽略损坏文件另起空库。
2. 没有 JSON 且显式设置了 `redis.host` 时，后台只读旧版两个键。支持 `redis.port`、`redis.database`、`redis.username` 与 `redis.password`，密码请通过受保护的配置或环境提供，命令行不接受密码。Redis 不可达时仍可取句，`/status` 返回 `X-Hitokoto-History: pending`，此时展示本地已知累计。修复连接后重启，程序将历史基数与本地新增合并，同一事务标记完成。导入未完成时拒绝回退导出。
3. `requests.save_interval_ms` 默认 10000。正常退出排空 HTTP 后补交，强杀只能恢复最近一次成功提交，慢盘或故障可丢失超过一个周期。每个实例独占本地卷。库损坏、版本不兼容或锁冲突时拒绝启动，应保留原件并检查占用或恢复备份。
4. 回退前停止 Rust 服务，在同一数据目录执行 `hitokoto-api --export-requests`，确认成功再启动 v2。再次升级时先停止 v2，使用最新的 `requests.json` 执行 `hitokoto-api --import-requests`，再启动 Rust。显式导入按绝对值更新，拒绝累计回退。两个命令均不启动监听或同步。

开发态 `-D` 开放 `/test` 与受控的 `/crash`（500）。诊断仅返回允许的请求头和简化 CPU 信息。生产默认关闭。此阶段未接入遥测传输或程序版本检查，启用遥测选项只会告警。`HITOKOTO_NO_UPDATE_CHECK=1` 保持禁用程序检查，句库同步独立运行。离线部署另设 `sentences.local_dir`。详见[验收记录](../spec/2026-12-18-rust-rewrite/tasks.md)。
