# Rust 重写设计 · 关键组件与句库快照

2026-12-18 定稿 · v2.0.0 `cf5f717` → `rewrite/rust` · [项目架构](../../development/architecture.md) · [任务与验收](tasks.md)

**把 `index::IndexedSentences` 作为唯一发布单位。** 所有请求共享一份当前快照，后台只有一个写入者。先验证落盘内容并建好新索引，再提交磁盘指针，最后切换内存。代价是更新期间新旧索引同时占用内存，需要把峰值和慢请求纳入验收。

## 1. 关键组件选型

| 职责 | 组件选择 | 理由与约束 |
| --- | --- | --- |
| HTTP 与并发 | Tokio 多线程、tokio-util、Axum、Tower、tower-http、tower-helmet 0.3.0 | 共享监听状态，分层处理请求 ID、CORS、错误和压缩。对照 Koa 明确设置头和默认行为，避免框架自动返回不同的 404、405 或参数错误。 |
| 取句 | `Box<[Payload]>`、裁剪偏移表、smallvec 1.16.6、`rand` | 连续存储适合窗口查找。按清单顺序枚举全分类，保留查询重复项。随机源可注入，使用均匀整数区间。 |
| 快照 | `arc-swap` 的 `ArcSwap<IndexedSentences>` | 高频读取，低频整包替换。一次读取即可固定索引与元数据。磁盘事务和更新顺序仍由同步任务负责。 |
| 包与版本 | `hitokoto-bundle-parser`、同提交的 `hitokoto-bundle-schema`、`semver` | 复用既有协议、字段和流校验。API 单独负责完整性策略、降版保护和镜像。 |
| 序列化与编码 | Serde、serde_json、`bytes::Bytes`、encoding_rs | 预先生成字段顺序确定的紧凑 JSON 与原文。以单行独立缓冲区供响应共享，避免慢连接钉住整包。GBK 不可表示字符的替换规则用基线固定。 |
| 配置与调度 | clap、Serde、yaml_serde 0.10.7、config 0.15.27、dotenvy 0.15.7 | 关闭 config 默认特性。用 croner、chrono-tz 验证六段 cron、时区、错误输入和下次触发时刻，调度只发送同步信号。 |
| 统计存储层 | `StatsStore`、redb、定长环、`tokio::sync::watch`、sysinfo | 单写者合批持久化，单独按秒发布摘要。默认每 10 秒批量提交，响应无需等待。 |
| 扩展缓存层 | `CacheStore`、lru、可选 redis-rs | Redis 健康时共享，未配置或故障时用有界内存 LRU，首版不写本地缓存文件。 |
| 扩展与诊断 | snafu 0.9.2、tracing、tracing-subscriber、tracing-appender、rolling-file 0.2.0，reqwest + rustls，后续可选 Sentry | 网易云使用独立连接池和超时。结构化错误保留根因，在出口映射为稳定状态码与日志字段。 |

M3 的实际依赖以 [Cargo.lock](../../../Cargo.lock) 为准。统计持久化留待 M4。[装配与中间件](../../development/architecture.md)约定了任务监督、退出顺序和日志生命周期。

配置先定位 `-c` 目标或默认 `data/config.yml`。`yaml_serde` 解码 YAML，`dotenvy::from_path_iter` 仅读同目录可选 `.env`，不向上查找或改写进程环境。自定义 `Source` 直接生成 `Map<String, config::Value>`，保留显式空数组。按默认值、YAML、`.env`、显式 `-D`、进程环境逐级覆盖。两种环境来源均使用 `config::Environment`，前缀 `HITOKOTO_`，层级分隔 `__`。按字段校验整数、布尔和主机列表，字符串保留原文。旧无前缀变量与点分 CLI 的迁移见[配置变更](../../migration-rust.md)。仅目标 YAML 缺失时迁移 `data/config.json`，在目标同目录写临时文件、同步、重读比对、无覆盖安装，保留原件。两者并存时告警并选 YAML。

优先检查最低 Rust 版本、五平台构建、TLS 根证书、功能开关与二进制体积。代码评审遵循 [Google Rust 风格与项目约定](../../development/rust.md)。

### 为什么选择 ArcSwap

| 方案 | 请求如何读取 | 更新的影响 |
| --- | --- | --- |
| **ArcSwap** | 一次 `load()` 借用同一个快照 | 单次发布，旧读者可继续用旧数据。增加一个依赖，最后一次释放可能产生析构延迟。 |
| `RwLock<Arc<IndexedSentences>>` | 在读锁下克隆 `Arc` 后立即释放锁 | 实现直接，可作压测对照。并发读写要协调锁和引用计数。 |
| 每个工作进程独建索引 | 本进程读自己的副本 | 保留进程隔离，但重复建索引、占用多份内存，更新可见时间也不同。 |

选择依据是读多写少、整包替换和单进程共享。对照压测应同时记录切换时的尾延迟和回收开销，不预设性能结果。

## 2. 读路径与兼容性

```text
请求 A   load V1 ──► 选择 V1 的分类窗口 ─────────────► 返回 V1 的句子
写入者              验证 V2 ──► current=V2 ──► store(V2)
请求 B                                            load V2 ──► 返回 V2
```

两个请求允许使用不同版本，同一个请求的窗口、句子和元数据始终来自同一版。

- `SentenceBundle` 只持有候选清单、本地源和元数据。每类读到 EOF 且 `summary()` 有效后，由一个受限的阻塞任务编码和排序，再打开下一类。全包非空才初始化 `Arc<ArcSwap<IndexedSentences>>`。槽的 `store` 参数为 `Arc<IndexedSentences>`。
- `IndexedSentences` 持有 `bundle_version/protocol_version/updated_at/integrity`、状态页分类顺序、总数、可查询键及其分类索引。构建完成后只读。用首个有效值初始化容器，处理器只能持有只读句柄。
- 依据 [ArcSwap 读取语义](https://docs.rs/arc-swap/latest/arc_swap/struct.ArcSwapAny.html#method.load)，同步段只调用一次 `load()`，取出需要的独立响应字节或小型状态副本后释放 guard。只有确需跨异步边界保留整份快照时才使用 `load_full()`。最后一个读者释放后旧数据才可回收。监测存活代数与析构耗时。
- 按 [v2 索引](../../../packages/sentence-store/src/sentence-index.ts) 逐分类按 `(length, id)` 稳定排序，使用包内 `length`。`offsets[L]` 是首个长度至少为 L 的位置，闭区间对应 `[offsets[min], offsets[max+1])`。先校验区间和上限 1000。每类行数检查可表示为 `u32`，空类无偏移表。其他类的 `Box<[u32]>` 只存下标 0 到 `min(最大长度, 1000) + 1`，合法下标越过表尾取行数。超长行仍计入总数。
- 构建后丢弃排序字段，保留 `Box<[Category]>` 和每类 `Box<[Payload]>`。每行两份独立 `Bytes`，JSON 先经 `into_boxed_slice` 收紧容量。单字节分类用 `[Option<NonZeroU32>; 256]` 保存下标加一，多字节用 `HashMap`。
- 无 `c` 且闭区间为 0 至 30 时使用预存的非空分类下标与窗口终点。单键直接查找。其余按输入项数（无 `c` 时按清单分类数）选择策略。至多 16 项用 `SmallVec` 内联存放窗口切片，超过 16 项在同一快照内先 `count` 再 `nth`。仅候选列表避免堆分配，查询解析和响应仍可能分配。
- 跳过未知分类和空窗口。没有指定分类时遍历全部，指定多次的分类按次数参与。先在有效分类项间等概率抽取，再在该窗口内等概率抽取。禁止先合并所有句子抽样。
- [参数处理](../../../apps/api/src/controllers/hitokoto/entry.ts) 保留原始有序多值查询。按 JS 的 `parseInt(String(value))` 处理长度，负数或无效最小值归零。最大值必须大于最小值且不超过 1000，否则回到 30。**回退后**才判断是否小于最小值。因此 `min=30,max=30` 能命中长度 30，`min=50,max=10` 返回 400。区间无效和无候选使用两条不同的原文错误，保留 `status/message/data:[]/ts`。
- 按 [响应生成](../../../apps/api/src/controllers/hitokoto/_utils.ts) 兼容 JSON、text、JS，未知或重复 `encode` 回到 JSON。JS 的句子与 `select` 分别按 JSON 字符串转义。`callback=cb` 包装已经序列化的字符串，保留首尾分号。用 [原始响应快照](../../../apps/api/test/blackbox_http/__snapshots__/snapshots.test.mjs.snap) 锁定键序、转义、MIME、charset 和空白。

## 3. 解析器与镜像边界

上游 [sentence-generator v2.2.0 的解析器](https://github.com/hitokoto-osc/sentence-generator/tree/9f3ebc7f39eec9439daf030764a1b74cb10288f3/crates/bundle-parser) 声明 `publish = false`。M2 仅启用 `fs`。以下为 M3 的依赖片段，直接依赖 schema 用于构造 `RecordPath`，避免引入生成器和数据库。

```toml
[dependencies]
hitokoto-bundle-parser = { git = "https://github.com/hitokoto-osc/sentence-generator.git", rev = "9f3ebc7f39eec9439daf030764a1b74cb10288f3", default-features = false, features = ["fs", "http"] }
hitokoto-bundle-schema = { git = "https://github.com/hitokoto-osc/sentence-generator.git", rev = "9f3ebc7f39eec9439daf030764a1b74cb10288f3", default-features = false }
```

M3 由 `SyncService::update_if_changed` 返回 `Result<Option<StagedBundle>, SyncError>`。`None` 表示跳过，`Some` 持有候选包和暂存目录清理权，错误独立返回。版本判断和调度归同步器，解析器只读包并校验。合并并发触发，失败继续服务旧版。

出站使用 reqwest 0.13.5，关闭默认特性，启用 `rustls`、`gzip`、`stream`。解析器的 `HttpSource::try_new` 内建私有客户端，同一来源复用源的克隆。其他上游各自复用客户端。总超时从打开文件到读完最后一块，限额按解压后字节计。

1. **发现**。`sentences.local_dir` 非空就用 `FsSource`，不访问远端句子源。否则用 `HttpSource::try_new`，`index_url` 指向清单，`files_url` 可含 `{bundle_version}`，空值转换为 `None`。通过 [Bundle::open](https://github.com/hitokoto-osc/sentence-generator/blob/9f3ebc7f39eec9439daf030764a1b74cb10288f3/crates/bundle-parser/src/bundle.rs) 读取一次清单，检查稳定版 1.0.x 协议、包版本、记录路径及重复分类键。保留源的克隆用于镜像。
2. **比较**。按 [Version::cmp_precedence](https://docs.rs/semver/latest/semver/struct.Version.html#method.cmp_precedence) 比较包版本，忽略构建元数据，同优先级再比较 `updated_at` 毫秒值。当前可用时相等即跳过，较旧只告警。启动无可用副本但仍有合法指针时保留其版本下限，拒绝更旧源，允许同版修复。
3. **策略**。默认 `integrity=required`，分类文件和每个句子文件都必须同时声明 SHA-256 与 size。`auto` 允许缺失，仍校验已有字段，部分覆盖要告警。检查范围不含清单自身。摘要只能证明文件与清单一致。
4. **镜像**。在数据根同一文件系统创建私有 `.staging-*`。把已打开的 `version()` 序列化为 `version.json`，逐项调用 [Source::open](https://github.com/hitokoto-osc/sentence-generator/blob/9f3ebc7f39eec9439daf030764a1b74cb10288f3/crates/bundle-parser/src/source/mod.rs) 的 `Location::Record`，始终传入同一包版本。每个文件按解压后的原始字节写一次，禁止重新序列化记录文件。拒绝越界、链接逃逸、目标重名及覆盖清单的路径。
5. **限额**。按 [v2 默认值](../../../packages/sentence-store/src/config.ts) 限制每个镜像文件 64 MiB、HTTP 每次请求总时间 30 秒，流式累计并在超限时中止。上游 `HttpOptions` 的连接与读取超时不能替代总时限。解析器默认块 16 KiB、单元素 64 KiB、索引 1 MiB，单独验证这些限制与生产包相容。
6. **复读与构建**。对暂存目录重新 `Bundle::open(FsSource, …)`，调用 `categories()`，按 `version.sentences` 顺序逐个消费 `sentences(key)`。任何 `Err` 立即失败，全流到 EOF 且 `summary()` 存在才算该分类通过。首条可解析记录仍可能在末尾校验失败。单分类可空，全包为零拒绝。两个清单的分类键集合不同则告警，查询按版本清单，`/status` 展示 `categories.json` 的键序。启动、回退、更新共用这一套校验与构建逻辑。

`Source` 使用静态分派，trait 没有对任意实现承诺 `Send` future。优先用具体源分别进入泛型流程，在实际 Tokio 任务边界检查 `Send`。排序和预编码移交受限的 `spawn_blocking`，按分类释放中间结构。阻塞任务只返回候选数据，过期或取消的结果无权写指针。

## 4. 提交、崩溃与恢复

沿用 [磁盘格式](../../../packages/sentence-store/src/snapshot.ts)。`DATA_DIR/sentences/current` 是 JSON，`dir` 形如 `snapshots/1.0.1401-<updated_at>`，还带 `bundle_version`、`updated_at`、`protocol_version`、`integrity` 和 `committed_at`。Rust 实例通过 `sentences/.writer.lock` 文件的操作系统独占锁限制并发写入。文件在退出后可保留，锁随文件句柄释放。一个数据目录只允许一个写入实例，迁移期间两版使用独立数据目录。

```text
发现新版本 → 镜像到 .staging-* → 完整校验 → 构建不可变候选
                                              ↓
清理旧目录 ← ArcSwap.store ← 替换 current ← 安装到 snapshots/
```

`current` 是重启恢复的提交点，`store` 是本进程请求可见的切换点。两者之间的进程中断由重启恢复处理。

- **串行调度**。按 `Asia/Shanghai` 和 `sentences.sync_cron` 调度，默认 `1 */30 * * * *`。一个任务独占更新权，重叠触发合并，下一轮重新读取源。一个更新只构建一份候选，避免 worker 各自重建。若只支持本进程写入，可移除 IPC、轮询与随机错峰。
- **提交段**。预先构造好 `Arc<IndexedSentences>` 与指针内容。关闭并同步暂存文件，同卷重命名为快照目录。遇到同版本残留先验证，合法且内容一致时复用，损坏目录先隔离，禁止删除正在服务的有效目录。写入并同步与 `current` 同目录的唯一临时文件，关闭后原子替换 `current`，随即 `store`。提交段不接受普通取消。替换后的根目录同步异常要报警并保持内存跟随已替换的指针。
- **Unix 目录同步**。首次创建数据目录时，从新目录的直接父目录逐层同步到第一个已存在的父目录。暂存记录文件的所有祖先目录在暂存根内去重，从深到浅同步到暂存根。同卷改名后先同步 `snapshots/`，再替换指针。发布后同步数据根，成功后才能回收旧版。Windows 保留文件级 `sync_all` 和同卷改名，目录同步为空操作。真实断电耐久性另做平台验证。
- **启动**。验证 `current` 的路径、版本与实际包内容，失败则按版本从新到旧尝试其他快照，首个有效版本回写指针。全部失败才从源同步，`startup_retries` 默认共 3 次，退避 1、2 秒，耗尽以 1 退出。backon 以总尝试数减一作为额外重试次数，延迟从 1 秒起逐次翻倍，上限 32 秒，无抖动。可用的本地旧版允许离线恢复，远端降版保护与本地回退分开测试。
- **回收**。发布后按 `retain` 保留快照，默认 2 份，始终保护当前目录。只清理过期且不活跃的暂存目录，沿用一小时阈值。Windows 仅对系统错误 5、32、33、145 启用 backon 的文件重试，目录安装、指针替换、快照复读和旧目录删除按 20、40、80、160、320 毫秒退避重试。旧请求只持有内存，无需重新打开旧文件。

| 故障注入点 | 当下处理 | 下次启动或更新 |
| --- | --- | --- |
| 断连、超时、超限、协议不支持、摘要错误、空包、构建失败 | 丢弃候选，旧指针与内存不变 | 记录阶段和错误码，下轮继续 |
| 磁盘满，安装目录或替换指针失败 | 不发布，不截断旧指针 | 原指针优先，验证同名残留后再试 |
| 已安装目录但尚未替换指针时被终止 | 旧指针仍有效 | 先恢复旧版，无有效指针时才扫描完整目录 |
| 替换指针后、发布前被终止 | 已提交的目录完整 | 依据新指针重新校验并加载 |
| 指针替换后根目录同步失败 | 继续服务新版，跳过本轮全部回收，即使 `retain=1` 也保留旧版 | 后续成功检查或重启恢复时先重试根目录同步，成功后再清理 |
| 回收失败 | 新版继续服务，只告警 | 下轮重试，监控磁盘空间 |

### 缓存、统计和句库各自恢复

句库继续使用目录快照。网易云缓存可由上游重新获取。统计按实例保留总数、秒桶与观测范围，直接写入专用存储。fjall 的 LZ4 能减少部分磁盘数据，仍会用系统文件缓存。详见[文件空间实测、存储选型与请求窗口调研](storage.md)。

## 5. 本期兼容决策

| 决策 | 本期方案 | 影响与替代方案 |
| --- | --- | --- |
| D1 进程与监听 | `workers=0` 自动选线程数，正数映射 Tokio 工作线程。`primary/shared` 都接受并共用单进程监听，`reuseport` 先按现有单文件版拒绝。`reload_jitter_ms` 校验后提示不生效。 | 保留配置入口，失去 Node 进程级调度与隔离。若要求 Linux Node 的 `reuseport`，需补按平台建套接字及验收。 |
| D2 共享磁盘 | 一个实例独占一个数据目录，更新只来自进程内同步器。 | 若部署依赖外部替换 `current`，须保留指针轮询并另定跨进程写锁与回收协调。 |
| D3 网易云与缓存（延后） | 本期不实现 `/nm/*` 和扩展缓存。后续候选方案为有界内存 LRU，可选共享 Redis。Redis 故障时转内存，恢复后丢弃降级缓存，首版不做本地磁盘缓存。 | 改变 [v2 连续错误退出策略](../../../apps/api/src/utils/cache.ts)。需接受重启冷缓存、离线期间各实例结果短暂不同和回源增加。若实测回源压力超预算，再考虑定期压缩快照。 |
| D4 状态页内存 | `server_status.memory.usage` 改报进程 RSS，维持 MiB 和数字类型。 | v2 累加 Node 内存字段，无法同口径复现。需注明监控断点并调整告警基线。 |
| D5 历史不足时的统计口径 | 使用 `observed`，所有窗口与图表返回已观测次数，无观测的桶返回 0，可选返回覆盖信息。 | 这会改变冷启动、缺档及新主机的 `null` 语义。保留 v2 的 `legacy` 测试作为对照。两种模式的差异与测试见[窗口调研](storage.md)。 |
| D6 统计耐久性 | 统计独立于缓存。内存累加即可响应，默认每 10 秒批量提交到本地 redb，正常退出时补交。 | 异常退出可能丢失上次成功提交后的计数，慢盘或写入失败时可能超过 10 秒。若还要求单机丢盘不丢，需采用同步复制的共享存储。 |
