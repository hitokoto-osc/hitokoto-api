# Rust 项目架构与状态归属

[开发指南](README.md) · [组件与快照设计](../spec/2026-12-18-rust-rewrite/design.md) · [实施与验收](../spec/2026-12-18-rust-rewrite/tasks.md)

目标架构采用 **一个 Tokio 进程、多个 HTTP 监听地址、一份可切换的句子索引**。取句查询只读内存。请求计数在内存累加，默认每 10 秒批量保存。同步失败时请求继续读取原版本。本期不提供网易云扩展，相关模块与缓存设计留作后续参考。

## 一次请求经过哪些组件

```text
HTTP → Tower → Axum
                ├─ /        → 解析参数 → 读快照 → pick → 编码
                ├─ /status  → 读快照 → 句库统计 + 计数摘要 + 系统采样
                ├─ /ping    → 固定结构 + 时间
                └─ /nm/*（延后）    → 网易云适配器 → 缓存 / 上游

定时器 → 单个同步任务 → 暂存、校验、构建 → 提交 current → 发布到 ArcSwap
生成响应 → 统计单写者 → 每 10 秒向 redb 提交一批（响应无需等待）
                     └→ 按秒生成内存摘要 → /status
网易云（延后） → CacheStore → 可选 Redis 或有界内存 LRU → 未命中时回源
```

句库同步和统计各有独立的后台写入路径，更新句库不会清空计数。一次 `/status` 的句库分类、总量、更新时间必须来自同一份快照，计数可以取上个采样周期的值。

例如 `GET /?c=a&c=b&c=a&c=c&min_length=35&max_length=40`。按固定样本，`a` 有一条长度 38 的句子，`b` 没有符合条件的句子，`c` 有一条长度 36 的句子。候选序列是 `[a, a, c]`，两个结果的概率为 2/3 和 1/3。此时即便新版本发布，已取到旧快照的请求仍从原来的窗口返回原来的内容。

## 代码放在哪里

仓库根已建立 Cargo workspace，初期只有 `crates/hitokoto-api` 一个包，产出 `hitokoto-api` 单文件程序。`main.rs` 负责退出码与启动，`lib.rs` 暴露组装和集成测试入口。M4 已实现 `bootstrap`、`config`、`logging`、`http`、`sentence_bundle`、`index`、`requests`、`storage` 和支持本地与 HTTP 的 `snapshot`，状态页在 `http/status.rs`。下表为各阶段的目标分工。先用模块可见性限制依赖，有了独立消费者再提取 crate。

| 模块 | 职责与写权限 | v2.0.0 对照入口 |
| --- | --- | --- |
| `bootstrap`、`config` | 加载只读配置，创建运行时、网络客户端、监听器，监督任务与退出 | [core.ts](../../apps/api/core.ts)、[prestart.ts](../../apps/api/src/prestart.ts) |
| `http` | 路由、中间件、参数解析、响应与错误映射。只拿读句柄、计数入口和扩展服务 | [routes.ts](../../apps/api/adapter/routes.ts)、[plugins.ts](../../apps/api/adapter/plugins.ts) |
| `sentence_bundle` | `SentenceBundle` 打开本地候选包，逐分类读到 EOF，核对摘要并转换记录 | [store.ts](../../packages/sentence-store/src/store.ts) |
| `index` | `IndexedSentences` 拥有不可变元数据、分类和长度窗口。两次抽样接收可注入随机源 | [sentence-index.ts](../../packages/sentence-store/src/sentence-index.ts) |
| `snapshot` | `SyncService` 持有数据目录写锁和发布权，负责恢复、版本比较、镜像、提交与回收 | [snapshot.ts](../../packages/sentence-store/src/snapshot.ts)、[store.ts](../../packages/sentence-store/src/store.ts) |
| `requests`、`status` | 汇总任务独占时间环，定义 `StatsStore` 检查点契约。状态处理器组合只读摘要与系统采样 | [counter.ts](../../apps/api/src/requests/counter.ts)、[状态输出](../../apps/api/src/controllers/status/entry.ts) |
| `storage` | 实现 `StatsStore`，独占统计文件，处理组提交、恢复与迁移 | [旧计数导入](../../apps/api/src/http/primary.ts) |
| `cache` | 实现 `CacheStore`，负责内存淘汰、可选 Redis 与故障切换 | [Redis 连接](../../apps/api/src/utils/cache.ts) |
| `netease` | 封装路由用例、上游协议与响应校验，定义并调用 `CacheStore` 的键、值与过期语义 | [扩展控制器](../../apps/api/src/controllers/netease)、[cache.ts](../../apps/api/src/cache.ts) |
| `logging` | 本地日志与写线程生命周期。后续另接可选遥测 | [requestId.ts](../../apps/api/src/middlewares/requestId.ts)、[tracing.ts](../../apps/api/src/tracing.ts) |

`bootstrap::App` 只装配、监督和退出。`snapshot` 使用 `SentenceBundle::into_index` 构建首代索引。`index` 不依赖解析器、Axum、Tokio 或文件。`Router<AppState>` 按取句、状态、探活拆分，合并后统一设置回退与状态。`FromRef` 向取句提供 `Reader`，向状态页提供只读快照、计数和系统采样，探活无状态。`FromRequestParts` 保留有序多值查询，处理器无法发布快照。旧 Redis 累计数只在升级时通过独立导入器读取。运行时统计不调用缓存接口。

## 生命周期

1. **启动**。先解析 `-c/--config_file`、`-D/--dev`、`-v/--version` 和帮助参数，确定 `HITOKOTO_DATA_DIR` 或可执行文件旁的 `data/`。按[配置加载与迁移规则](README.md)定位 YAML 和同目录 `.env`，进程环境和 `.env` 用 `config::Environment` 去掉 `HITOKOTO_` 前缀并按 `__` 分层。仅在目标字段转换布尔、整数和列表。按进程环境、显式 `-D`、`.env`、YAML、默认值从高到低覆盖。完成配置验证后安装日志。首次生成示例、嵌入式 favicon 留待后续。
2. **就绪**。先恢复句库并初始化非空快照，再绑定 `server.hosts` 去重后的全部地址。空列表沿用全接口监听，默认端口 8000。任一地址绑定失败就关闭已绑定的监听器并以 1 退出。全部绑定后恢复本地统计并完成首次系统采样，再进入服务循环，黑盒以 `/` 返回 200 为准。
3. **运行**。每个监听器共享同一个路由状态，分别运行 `axum::serve`。`JoinSet` 监督长驻任务，收到信号、任务意外返回或 panic 都汇入同一个退出流程。系统采样与同步共用后台任务组，统计汇总单独监督，提交期间不会被 HTTP 排空超时中止。预期的单次同步错误留在同步循环，异常退出向组装层报告。限制同步构建并发和扩展外呼并发，避免上游阻塞拖住取句。
4. **退出**。`CancellationToken` 通知各监听器的子令牌。先撤就绪、停接入和调度，保护已进入提交段的操作，HTTP 最多排空 10 秒。超时中止剩余监听任务。M4 在排空后再关闭计数入口、补交并回收写线程。最后释放日志守卫。保留首错，异常退出码为 1。强制终止依靠下次磁盘恢复，不能假定一定执行了退出钩子。

## HTTP 中间件与日志

启动信息在 `bootstrap` 的就绪事件后通过 `banner` 输出。先注册退出信号，再按 stderr 和环境门禁决定是否探测。Unix 使用同一前台终端的独立非阻塞描述符，保留信号处理，退出探测作用域时恢复原模式。用一次 `Reader::read` 获取该代句库元数据及可选短句，释放快照后一次写入。同步器在安装指针成功后、发布内存索引之前记录本机提交时间。磁盘格式不变。

图片来自仓库 [logo.png](../../img/logo.png)。更新徽标后运行 `cargo run --locked --manifest-path tools/banner-assets/Cargo.toml --target-dir target/banner-assets`，检查 16 × 16 的笔画校正以及 [资源哈希和协议往返测试](../../crates/hitokoto-api/src/banner/artwork_tests.rs)。生成器独立锁定图片依赖，服务直接嵌入共享 Base64、128 × 128 Sixel 和半块索引。Kitty 首块显式发送 `a=T`，后续按 4096 字节切分。Linux CI 追加 `-- --check` 比对生成结果，并通过[伪终端测试](../../tools/test-banner.py)验证回包、降级和终端恢复。伪终端只验证字节和模式，实际像素、字体与滚屏仍取决于终端实现。

- `ServiceBuilder` 最外层在响应生成后计数，包括错误和预检。请求进入时先移除空 ID，HEAD 移除压缩协商头。`SetRequestIdLayer` 与 `MakeRequestUuid` 补齐 ID，`TraceLayer` 记录处理结果，`PropagateRequestIdLayer` 回显 ID。
- `tower-helmet` 从 `blank()` 显式启用十项。另用 `SetResponseHeaderLayer`、`http::header` 常量和 `HeaderValue::from_static` 保留 CSP 指令顺序及 HSTS 的 `includeSubDomains` 大小写。关闭 COEP 和 Expect-CT。
- 在 CORS 前只对 POST、PUT、PATCH 的 JSON 和表单使用 `RequestBodyLimitLayer`，按声明长度和实际流量限制 10 MiB，超限统一返回 413。`CorsLayer` 适配预检 204、普通 OPTIONS 透传、Vary 和暴露头拼写。`CompressionLayer` 只压缩达到 2048 字节的 text/plain，支持配置关闭。
- `tracing` 的 registry 组合两个输出层。控制台按 `EnvFilter` 默认应用 info、开发 debug、依赖 warn，可用 `RUST_LOG` 覆盖，格式 compact 或 `json_logging`。启动致命错误同步写 stderr。文件只写 ERROR JSON，经 `tracing-appender` 的 4096 行非阻塞队列交给 `rolling-file`，当前文件固定名称，5 MiB 轮转并保留 9 份备份。队满允许丢弃，退出报告丢弃行数。具名 `WorkerGuard` 活到运行时结束。

## 请求与运行状态的边界

- **HTTP**。`/` 保留 `router.all` 行为，包括 POST、HEAD。`/ping` 保留 `status/message/data/ts`。仅开发模式注册 `/test` 和受控的 `/crash`。请求 ID 优先回显非空 `X-Request-Id`，否则生成 UUID v4。统一处理 CORS、预检、安全头、请求体限制、可选压缩和 404/5xx。确保错误响应也进入计数并带上相应头。
- **计数**。按总数和 `requests.hosts` 汇总，单写者拥有提交序号、累计值和秒桶。每秒发布只读摘要，以 90,120 槽环和前缀和计算滑动窗口，保留 `LIMITED_HOSTS`、24 个小时差值和 5 个分钟差值。历史不足时按 D5 返回已观测次数，无观测返回 0。覆盖信息只在 `coverage=1` 时返回。系统采样和计数分别通过 `watch` 发布，HTTP 不访问 redb 或调用系统采样。
- **统计存储层（Storage Layer）**。`StatsStore` 按 D6 默认每 10 秒批量写入本地 redb，退出时补交。缓存预算 4 MiB，恢复每个短读事务最多取 512 行。每批立即同步提交检查点、来源、变化的秒桶及淘汰操作。写入期间合并后续变化，结果不明时在独占锁内重开，核对实例、代次、序号及摘要再决定是否重试。异常退出可能丢失上次成功提交后的计数。`requests.json` 只用于旧版导入和回退导出。
- **缓存层（Cache Layer，延后）**。v2 的 `extensions.netease` 默认打开，关闭时整组撤销。`CacheStore` 保留 TTL 与 `nocache` 语义。Redis 可用时共享，缺省或离线时使用本地有界 LRU。默认不落盘，缓存故障不影响统计和取句。详见[分层与恢复设计](../spec/2026-12-18-rust-rewrite/storage.md)。
- **可观测性**。记录请求 ID、路由模板、延迟、状态码，以及更新阶段、旧新版本、总量、耗时和稳定错误码。避免记录完整查询串、凭据与响应体。错误和性能遥测分别默认关闭，当前没有外发传输或程序版本检查。`HITOKOTO_NO_UPDATE_CHECK` 不影响句库同步。
