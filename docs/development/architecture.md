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

图中两条后台写入路径分别维护句库与请求统计，更新句库不会清空计数。一次 `/status` 的句库分类、总量、更新时间必须来自同一份快照，计数可以取上个采样周期的值。

例如 `GET /?c=a&c=b&c=a&c=c&min_length=35&max_length=40`。按固定样本，`a` 有一条长度 38 的句子，`b` 没有符合条件的句子，`c` 有一条长度 36 的句子。候选序列是 `[a, a, c]`，两个结果的概率为 2/3 和 1/3。此时即便新版本发布，已取到旧快照的请求仍从原来的窗口返回原来的内容。

## 代码放在哪里

仓库根已建立 Cargo workspace，初期只有 `crates/hitokoto-api` 一个包，产出 `hitokoto-api` 单文件程序。`main.rs` 负责退出码与启动，`lib.rs` 暴露组装和集成测试入口。M2 已实现 `bootstrap`、`config`、`http`、`sentence_bundle` 和本地 `snapshot`，临时状态页在 `http/status.rs`。下表为各阶段的目标分工。先用模块可见性限制依赖，有了独立消费者再提取 crate。

| 模块 | 职责与写权限 | v2.0.0 对照入口 |
| --- | --- | --- |
| `bootstrap`、`config` | 加载只读配置，创建运行时、网络客户端、监听器，监督任务与退出 | [core.ts](../../apps/api/core.ts)、[prestart.ts](../../apps/api/src/prestart.ts) |
| `http` | 路由、中间件、参数解析、响应与错误映射。只拿读句柄、计数入口和扩展服务 | [routes.ts](../../apps/api/adapter/routes.ts)、[plugins.ts](../../apps/api/adapter/plugins.ts) |
| `sentence_bundle` | 拥有 `SentenceBundle`、分类索引、长度窗口及两次抽样。输入是结构化记录与随机源 | [sentence-index.ts](../../packages/sentence-store/src/sentence-index.ts) |
| `snapshot` | 持有唯一发布端，负责恢复、源选择、版本比较、镜像、建索引、提交与回收 | [snapshot.ts](../../packages/sentence-store/src/snapshot.ts)、[store.ts](../../packages/sentence-store/src/store.ts) |
| `requests`、`status` | 汇总任务独占时间环，定义 `StatsStore` 检查点契约。状态处理器组合只读摘要与系统采样 | [counter.ts](../../apps/api/src/requests/counter.ts)、[状态输出](../../apps/api/src/controllers/status/entry.ts) |
| `storage` | 实现 `StatsStore`，独占统计文件，处理组提交、恢复与迁移 | [旧计数导入](../../apps/api/src/http/primary.ts) |
| `cache` | 实现 `CacheStore`，负责内存淘汰、可选 Redis 与故障切换 | [Redis 连接](../../apps/api/src/utils/cache.ts) |
| `netease` | 封装路由用例、上游协议与响应校验，定义并调用 `CacheStore` 的键、值与过期语义 | [扩展控制器](../../apps/api/src/controllers/netease)、[cache.ts](../../apps/api/src/cache.ts) |
| `observability` | 请求 ID、本地日志、按配置启用的错误与性能遥测 | [requestId.ts](../../apps/api/src/middlewares/requestId.ts)、[tracing.ts](../../apps/api/src/tracing.ts) |

`bootstrap` 负责装配。`http` 调用领域方法，`snapshot` 向 `sentence_bundle` 的构建器提供数据。`sentence_bundle` 不依赖 Axum、Tokio、文件、网络或 Redis。解析器类型在快照模块边界转换，HTTP 类型留在 HTTP 层。`AppState` 只携带可克隆的窄接口，禁止从处理器获取发布权限。旧 Redis 累计数只在升级时通过独立导入器读取。运行时统计不调用缓存接口。

## 生命周期

1. **启动**。先解析 `-c/--config_file`、`-D/--dev`、`-v/--version` 和帮助参数，确定 `HITOKOTO_DATA_DIR` 或可执行文件旁的 `data/`。保留 `config.yml`、首次生成示例、旧 `config.json` 迁移和嵌入式 favicon。按 [配置加载顺序](../../apps/api/src/prestart.ts) 核对点分环境变量、命令行、YAML、默认值的优先级和类型转换，显式配置文件路径贯穿所有任务。
2. **就绪**。先恢复句库与计数，初始化非空快照，再绑定 `server.hosts` 去重后的全部地址。空列表沿用全接口监听，默认端口 8000。任一地址绑定失败就关闭已绑定的监听器并以 1 退出。全部成功后才启动服务循环，黑盒以 `/` 返回 200 为准。
3. **运行**。每个监听器共享同一个路由状态。监督同步与汇总任务，预期的单次同步错误留在同步循环，异常退出向组装层报告。限制同步构建并发和扩展外呼并发，避免上游阻塞拖住取句。
4. **退出**。停止接收新连接和调度更新，等待已进入提交段的任务完成，限时排空 HTTP，再合并计数、完成最后一次保存并刷新日志。强制终止依靠下次磁盘恢复，不能假定一定执行了退出钩子。

## 请求与运行状态的边界

- **HTTP**。`/` 保留 `router.all` 行为，包括 POST、HEAD。`/ping` 保留 `status/message/data/ts`。保留开发模式的 `/test`、`/crash` 及生产模式的隔离。请求 ID 优先回显非空 `X-Request-Id`，否则生成 UUID v4。统一处理 CORS、预检、安全头、请求体限制、可选压缩和 404/5xx。确保错误响应也进入计数并带上相应头。
- **计数**。按总数和 `requests.hosts` 汇总，单写者拥有提交序号、累计值和秒桶。每秒发布只读摘要，以 90,120 槽环和前缀和计算滑动窗口，保留 `LIMITED_HOSTS`、24 个小时差值和 5 个分钟差值。历史不足时按 D5 返回已观测次数，无观测返回 0。
- **统计存储层（Storage Layer）**。`StatsStore` 按 D6 默认每 10 秒批量写入本地 redb，退出时补交。异常退出可能丢失上次成功提交后的计数。`requests.json` 只用于旧版导入和回退导出。
- **缓存层（Cache Layer，延后）**。v2 的 `extensions.netease` 默认打开，关闭时整组撤销。`CacheStore` 保留 TTL 与 `nocache` 语义。Redis 可用时共享，缺省或离线时使用本地有界 LRU。默认不落盘，缓存故障不影响统计和取句。详见[分层与恢复设计](../spec/2026-12-18-rust-rewrite/storage.md)。
- **可观测性**。记录请求 ID、路由模板、延迟、状态码，以及更新阶段、旧新版本、总量、耗时和稳定错误码。避免记录完整查询串、凭据与响应体。错误和性能遥测分别默认关闭，开发态不外发，`HITOKOTO_NO_UPDATE_CHECK` 独立控制程序版本检查。
