# Rust 重写实施与验收

2026-12-18 · 配套[组件设计](design.md)与[项目架构](../../development/architecture.md)。M1–M3 已在 Windows x64 验证，生产迁移、压测和发布尚未执行。

**先保留可运行的 v2.0.0 对照，再按功能切换。** M1 与 M2 共用一个 PR，评审后再进入 M3。每个 PR 记录所用提交、样本版本、命令、平台、通过范围、未覆盖项和差异归因。阶段内只宣称已通过的能力，正式替换前须覆盖全部契约。

```text
M1 固定对照 → M2 离线取句 → M3 同步与恢复 → M4 运行能力 → M5 验收与切换
```

本期不迁移网易云及其缓存（D3 延后）。需要 `/nm/*` 的部署保留旧服务分流，两实例分开保存数据和计数。不要把分流期间任一实例的 `/status` 当作合计值。

## M1 · 建立可复现对照

- [x] 从 `cf5f717` 固定 TypeScript 源码、锁文件、[测试包](../../../packages/test-fixtures/bundle)及响应快照。用 Node 跑源码对照，另保存 [Bun 编译的 v2 单文件](../../../.github/workflows/binary.yml)。Rust 与旧单文件分别用 `HITOKOTO_TEST_BINARY` 指定绝对路径，串行跑同一套用例，隔离端口、临时目录与环境。
- [x] 检查 [进程夹具](../../../apps/api/test/support/process.cjs) 的 `-c` 透传、点分环境变量、`/` 就绪轮询、提前退出、超时与进程回收。修正 [accept 测试](../../../apps/api/test/blackbox_http/accept.test.mjs) 将所有单文件视为 Bun 的假设。已验证 Windows 强杀。
- [x] 在 Linux CI 验证 Unix SIGTERM 退出。
- [x] 默认禁公网、更新检查和遥测，用 [本地源](../../../packages/test-fixtures/src/server.ts) 模拟成功与断连。默认不启用 Redis。**`HITOKOTO_TEST_REDIS=1` 会清空 127.0.0.1:6379 的 10 号库**，仅在隔离的临时实例上运行这一组。以进程夹具为准。
- [x] 验收旧版可重复启动、退出、离线复跑。测试报告区分动态字段与静态字节，不通过重录快照消除差异。

## M2 · 离线取句

- [x] 验证五层配置覆盖、同目录 dotenv、显式空数组、旧 JSON 保留与并存优先级、失败脱敏。验证日志轮转与致命错误退出刷盘。
- [x] 分离候选包和只读索引，覆盖 16、17、64 项，单字节与多字节键，空窗口、极端长度、重复权重和跨代读者。用监听任务异常、取消和超时验证监督退出。

- [x] 建立 Cargo workspace、工具链和[风格检查](../../development/rust.md)。先启用锁定解析器的 `fs`，从 `local_dir` 加载固定包。显式覆盖默认指向 HTTP 的测试配置。实现首份非空快照、基础监听、`/`、`/ping` 和必要中间件。
- [x] 用 [routes](../../../apps/api/test/blackbox_http/routes.test.mjs) 和 [snapshots](../../../apps/api/test/blackbox_http/snapshots.test.mjs) 逐项验证下表。动态值仅归一化已列明的时间、系统采样和自动生成的 ID，固定输入的请求 ID 必须原样返回。

| 测试输入 | 验收结果 |
| --- | --- |
| `?c=k`，分别指定 text、js、select、未知 encode、callback 和 GBK | 唯一句子 ID 4850，比较字节、JS 转义、JSONP 字符串、MIME 与字符集。另测 emoji、U+2028 和 GBK 替代字符。 |
| `?c=d&min_length=30&max_length=30`，最大值超过 1000，负数，重复长度 | 对齐回退与边界，按数据字段过滤。补畸形百分号编码、空值及重复分类。 |
| `?min_length=50&max_length=10`，`?c=zzz` | 两种 400 错误原文和结构分别一致。 |
| `a,b,a,c` 四项，长度 35 至 40 | 候选只有 `a,a,c`。注入固定随机源穷举分类和句子下标，另做固定种子抽样检验 2:1 权重。 |
| 各分类候选数不等、一个分类为空、所有分类均空 | 非空分类等权，同分类内句子等权。空分类跳过，全空包禁止发布。 |
| POST、HEAD、普通 OPTIONS、预检、404、无效请求体 | 比较状态、响应体、请求 ID、安全头与 CORS。空请求 ID 生成新值。检查表单分块传输恰好 10 MiB、超一字节和 JSON 声明超限。压缩按配置、内容类型与 2048 字节阈值测上下界。 |

### M1–M2 离线验收记录

在仓库根目录先执行 `pnpm install --frozen-lockfile`、[三项 Cargo 检查](../../development/rust.md) 和 `cargo build --locked`。以下为 Linux 的复现命令，Windows 下给可执行文件加 `.exe`，也可直接参考 [CI](../../../.github/workflows/rust.yml)。

```sh
export HITOKOTO_TEST_LOCAL=1 HITOKOTO_TEST_REDIS=0
offline() {
  pnpm -F @hitokoto/api test blackbox_http/routes.test blackbox_http/snapshots.test \
    blackbox_http/accept.test blackbox_http/offline.test --no-file-parallelism "$@"
}
unset HITOKOTO_TEST_BINARY HITOKOTO_TEST_RUNTIME HITOKOTO_TEST_ENTRY HITOKOTO_TEST_RUST
offline blackbox_http/netease.test
bun build --compile --minify --loader .yml:file --loader .ico:file \
  apps/api/entry.ts --outfile dist/hitokoto-v2
HITOKOTO_TEST_BINARY="$PWD/dist/hitokoto-v2" offline blackbox_http/netease.test
HITOKOTO_TEST_RUST=1 HITOKOTO_TEST_BINARY="$PWD/target/debug/hitokoto-api" offline
```

2026-12-18，Windows x64，基线 `cf5f717`，夹具基于 `35fe23d`，后将两项网易云路由测试移至独立的 `blackbox_http/netease.test.mjs`，避免跨平台命令行正则转义差异。三者均使用本地包 1.0.1400（46 条，`auto`），未改写快照或 v2 服务代码。两个压缩用例在临时副本中写入特定字节数的句子。外部 HTTP、遥测、版本检查和 Redis 均未启用。

| 对象 | 通过 | 未执行 |
| --- | ---: | --- |
| Node 26.12.1 源码 | 47 | Linux Node 的 `reuseport` 成功路径 |
| Bun 1.4.5 单文件 | 47 | 同上 |
| Rust 1.100.1 debug 单文件 | 45 | 同上，另排除 2 个网易云用例 |
| Rust 单元与启动集成测试 | 18 + 1 | 未测试生产包 |

- Rust 的 `primary` 和 `shared` 通过，拒绝 `reuseport`。另用 1.0.1401（43 条，`required`）验证双回环监听共享计数，第二地址被占用时退出码 1 且释放第一地址。进程夹具另验提前退出、就绪超时、可执行文件缺失。
- 取句快照比较固定字节，错误和 `/ping` 忽略时间值。`/status` 校验结构和句库字段，`accept` 校验累计数。内存用进程 RSS，时间字符串和版权文案有差异。历史窗口暂为 `null`，分主机统计为空，M4 再接入 D5、D6。
- 非对象或数组的 JSON 输入核对了完整 400 响应。畸形 JSON 的解析器提示取决于运行时，仅核对状态码。未测试远端同步、重启恢复或统计耐久性。

## M3 · 同步与恢复

- [x] 启用 `http` 和 reqwest，验证私有连接池复用、每文件 30 秒总超时和解压后 64 MiB 限额。按[提交顺序](design.md)打通本地及 HTTP 镜像、定时更新、保留与恢复。通过现有 `/status` 句库字段观测切换。
- [x] 跑 [startup](../../../apps/api/test/blackbox_http/startup.test.mjs) 和 [hot-update](../../../apps/api/test/blackbox_http/hot-update.test.mjs)。`auto` 下从 1.0.1400（46 条）更新到 1.0.1401（43 条），切换后 `?c=l` 返回 400。坏版本后继续推进到 1.0.1402。默认 `required` 拒绝无摘要的 1.0.1400。
- [x] 覆盖 [bad 样本](../../../packages/test-fixtures/bundle/bad) 六类错误，另测 404、500、超时、降版、同版修复、文件超限、磁盘满和 Windows 临时占用。每次失败断言旧指针、旧响应及后续有效更新。
- [x] 用同步屏障暂停持有 V1 的读者，发布 V2，再恢复旧读者。两代请求各自一致，持续取句无意外失败。验证并发触发只有一个构建者。分别在目录安装、指针替换、内存切换处中断进程并离线重启。
- [x] 验证损坏当前版回到上一有效版并修复指针，无本地副本且源不可达时退出码为 1。用 Rust 读取 v2 快照，再让 v2 离线读取 Rust 生成的快照。

### M3 同步与恢复验收记录

2026-12-18 在 Windows x64 使用 Rust 1.100.1 与锁定的解析器 `9f3ebc7`。先执行[格式、严格 Clippy 和单元测试](../../development/rust.md)及 `cargo build --locked`。离线套件按上节步骤运行。以下命令在仓库根目录运行，使用测试夹具的回环 HTTP 服务。Windows 请使用带 `.exe` 的绝对路径。

```sh
unset HITOKOTO_TEST_LOCAL HITOKOTO_TEST_RUNTIME HITOKOTO_TEST_ENTRY
export HITOKOTO_TEST_REDIS=0
export HITOKOTO_TEST_RUST=1 HITOKOTO_TEST_BINARY="$PWD/target/debug/hitokoto-api"
pnpm -F @hitokoto/api test blackbox_http/startup.test blackbox_http/hot-update.test --no-file-parallelism
```

| 检查 | Windows x64 结果 |
| --- | --- |
| Rust 检查 | fmt、严格 Clippy、构建通过。34 项单测和 1 项启动集成测试通过，含 Windows 专用的共享冲突测试。 |
| 本地包 | 45 项通过，跳过 Linux Node 专属的 reuseport 成功场景。原始响应快照未改。 |
| 回环 HTTP | 4 项启动、2 项热更新测试通过。v2 写入的指针可供 Rust 在断网时恢复或回退，Rust 写入的 1.0.1401 经 v2 的 `resolveStartup` 完整读取。另以 Node 源码复跑 4 项启动测试通过。 |
| 同步故障 | 六类坏包均未提交。另测 404、500、超时、gzip 解压后超限、版本比较、降版保护与同版修复。延迟一次检查跨过多个调度点，只允许一个请求在途，取消后保留原版。 |
| 提交与退出 | 子进程在目录安装后退出，断网恢复 46 条。替换指针后或内存发布后退出，均恢复 43 条。另测指针写到一半注入 `StorageFull`、替换失败后重试、写锁互斥、旧暂存清理和读者跨代屏障。 |

### M3 评审补测

- 启动使用 backon 1.7.1，按 1、3、9 次总尝试数分别验证无重试、等待 1 和 2 秒、指数退避至 32 秒封顶。同步与异步文件重试都使用精确的 20、40、80、160、320 毫秒序列。单测替换休眠器并核对通知，另在 Windows 实测句柄占用后释放。
- 新建数据目录时验证逐层同步到第一个已存在的父目录。暂存包中多个文件共用深层目录，测试验证子目录先于父目录、每个目录只同步一次，中间层失败会向上传递。Unix 执行目录同步，Windows 通过注入的回调验证顺序和故障处理。
- 设置 `retain=1`，替换指针并发布后注入根目录同步失败。确认磁盘指针指向 1.0.1401、内存提供 43 条记录，旧版和新版目录均保留。下一次检查同一版本时先同步根目录，再回收旧目录，指针内容不变。

以上故障测试使用临时目录、受控子进程和本地夹具。磁盘满通过注入 I/O 错误模拟，未执行真实断电、生产包压测或公网下载。Linux 和 Windows 的 [Rust CI](../../../.github/workflows/rust.yml) 分开运行本地与回环 HTTP 两组黑盒。

## M4 · 运行能力

- [x] 按[已定方案](design.md)执行 D1、D2、D4 至 D6。验证配置文件覆盖、环境解析、多地址绑定、非法配置、部分监听失败、容器信号、日志与遥测开关。确认默认不外发遥测。
- [x] 对本机 redb 运行 `StatsStore` 契约测试，覆盖重复批次、冲突序号、旧写者、提交结果未知和核实后重试。验证默认每 10 秒批量提交，响应不等提交。强杀后只恢复上次成功提交的统计，正常退出补交。
- [ ] 引入跨机共享后端时复用统计契约测试，额外验证多实例隔离、批次去重、备库失联、切主和旧主隔离。明确区分本机恢复和丢盘恢复。
- [x] 验证 `requests.json` 首次导入、旧 Redis 计数导入、启动去重、回退导出和再次升级。故障注入覆盖慢盘、磁盘满、进程强杀、事务中断、两进程抢锁、损坏检查点与退出保存。检查累计与时间桶同批恢复，临时存储错误不会导致统计归零。
- [x] 对照 [requests 黑盒](../../../apps/api/test/blackbox_http/requests.test.mjs) 和 [计数单测](../../../apps/api/test/unit/request-counter.test.mjs) 保留 `legacy` 断言。给 `observed` 增加可控时钟用例，覆盖首次 20 秒 7 次、59/60/61 秒、小时与日界、跨桶突发、主机迟到、无流量、时钟回拨、漏采和环覆盖。验证各图表长度、顺序、覆盖秒数以及完整窗口与 v2 一致。
- [x] 补充 `/status` 黑盒，分别验证冷启动、已提交后重启和异步模式的未提交尾段丢失。用过期检查点验证恢复后的状态摘要。检查 `observed` 中所有统计窗口与数组项均为整数，默认响应不增字段，显式覆盖请求能区分真实零值与未知区间。

### M4 实测记录

2026-12-18，Windows x64，从 `26c4066` 构建。Rust 使用锁定依赖，执行格式检查、严格 Clippy、全特性工作区测试和构建。黑盒通过 `HITOKOTO_TEST_BINARY` 指向调试版，`HITOKOTO_TEST_REDIS=0`，文件串行。独立运行 [Rust 运行测试](../../../apps/api/test/blackbox_http/runtime.test.mjs) 时另设 `HITOKOTO_TEST_RUST=1` 与 `HITOKOTO_TEST_LOCAL=1`。

| 范围 | 证据 |
| --- | --- |
| 运行与回归 | 47 项 Rust 单测与 1 项启动集成测试通过。本地离线黑盒 51 项通过，跳过 Linux Node 专属 reuseport 成功场景。另跑 11 项 v2 计数单测、4 项启动与 2 项热更新黑盒。覆盖 IPv4 与 IPv6 共用统计、部分绑定失败后地址可用、生产隔离、受控 500、404 和状态请求计数。 |
| 窗口 | [可控秒数对照](../../../crates/hitokoto-api/src/requests/window_tests.rs) 验证冷启动、跨边界突发、缺档、主机缺席与整环覆盖。真实 redb 恢复过期检查点后只显示累计值。正常采样的 0 与无观测的 0 有不同覆盖秒数。 |
| 持久化 | [存储契约](../../../crates/hitokoto-api/src/storage/db_tests.rs) 覆盖实例、代次、批次冲突、重开核实、事务中止、检查点损坏与 JSON 回退。进程间争用由服务运行时拒绝导出验证。强杀前已提交的主机累计和窗口均恢复，长周期下未提交的尾段丢失。Linux CI 在 600 秒保存周期内发送 SIGTERM，退出后导出检查总数。 |
| 慢盘与故障 | [写入器测试](../../../crates/hitokoto-api/src/requests/service_tests.rs) 用阻塞屏障暂停首批，确认期间仍发布摘要，释放后合并补交。注入 `StorageFull` 与确认丢失，分别验证核实后原批重试与已落盘免重试。未填满真实磁盘，也未模拟整机丢盘。 |
| 迁移 | 回环 RESP2 模拟服务只接受旧键的单次 MGET。断连期间仍可取句，重启后 85 次历史与本地 1 次合为 86 次，分钟窗口仍为 1 次。再启动不重复读取。未连接实际 Redis。 |

当前仅提供单机周期持久化。遥测默认关闭，未接入 Sentry 或远程程序版本检查。运行和回退命令见[开发指南](../../development/README.md)。

### Rust 配置入口变更

- [x] 移除点分 CLI 与手写键表。环境和同目录 `.env` 使用标准前缀和双下划线，按字段解释类型。覆盖优先级、数字样式的文本、主机名列表、专用进程变量、旧键隔离和无效输入见[配置测试](../../../crates/hitokoto-api/src/config/source_tests.rs)。
- [x] 更新 [Rust CI](../../../.github/workflows/rust.yml)、启动集成测试和[迁移说明](../../migration-rust.md)。使用 Rust 二进制运行任一黑盒时同时设置 `HITOKOTO_TEST_RUST=1`，共享夹具仅转换显式测试配置并排除继承的同前缀变量。Node 和 Bun 继续传入 v2 格式。

## 延后 · 网易云独立迁移（不阻塞 M5）

- [ ] 按[缓存与存储设计](storage.md)对 LRU 和隔离 Redis 运行 `CacheStore` 契约测试。验证 TTL、容量、`nocache`、禁用 Redis、断线回退、恢复后丢弃降级值。缓存清空与退出不改变统计，默认不产生本地缓存文件。

按 [路由清单](../../../apps/api/adapter/routes.ts) 对齐 **16 个控制器和 3 条内联路由**。每组先用固定上游响应运行旧版并保存契约，再替换实现。

| 分组 | `/nm` 下的路径 |
| --- | --- |
| 查找与资源（5） | `/search/:keyword`、`/playlist/:id`、`/picture/:id{/:height}`、`/artist/:id`、`/album/:id` |
| 歌曲（6） | `/lyric/:id`、`/url/:id`、`/detail/:id`、`/summary/:id`、`/redirect/music/:id`、`/comment/music/:id` |
| 视频与电台（5） | `/mv/:mvid`、`/mv/url/:mvid`、`/dj/:rid`、`/dj/program/detail/:id`、`/dj/detail/:rid` |
| 内联（3） | `/url/mv/:mvid` 返回 301 到 `/nm/mv/:mvid`，`/record/:uid` 和 `/user/dj/:uid` 固定 503 |

- [ ] 覆盖成功、参数错误及详情、重定向、超时、上游异常、缓存命中与失效、关闭扩展。公网[冒烟测试](../../../apps/api/test/upstream/netease.test.mjs) 独立运行并记录地域差异，不能代替固定响应测试。
- [ ] Rust 单文件移到没有源码、Node、Bun、node_modules 的目录运行，独立通过全部路径和资源检查后撤销旧版分流。

## M5 · 性能、预览发布与回退

- [ ] **存储验收**。五平台用同一锁文件和 release 参数记录完整程序体积、数据库与日志逻辑长度、实际分配空间、进程私有内存与 RSS、系统文件缓存与脏页、每分钟写入字节、重启耗时。对比正常、统计写入故障、恢复和批量提交期间的取句延迟，核查 Windows 文件占用重试与退出关闭。对 D6 分别测各组提交大小和等待上限下的排队时间、提交 P99 与 HTTP P99，覆盖环写满后多轮覆盖、长读与维护整理。
- [ ] **同条件压测**。固定机器、CPU 和内存限额、句子包版本、并发、连接复用、请求比例、预热时长与采样时长。分别记录 Node 进程树、v2 单文件进程树和 Rust 的吞吐、错误率、P95/P99、稳态内存、热更新峰值与冷启动至首个成功请求的耗时。内存使用同一 OS 采样工具和统计口径，避免用 `/status` 自报值跨版本比较。区分本地恢复和首次拉取。
- [ ] **验收建议**。相同目标请求率下重复测量，记录每轮与中位数。以部署中的 v2 形态为主基线，P99、稳态内存和更新峰值均不劣于基线，接口无未解释差异，故障演练可回退。先确认主基线与允许的测量波动再签收，未达标保留对照并定位瓶颈。
- [ ] **预览**。沿用 Linux x64/arm64、macOS x64/arm64、Windows x64 五平台单文件矩阵，每个平台运行黑盒。Docker 验证数据卷、只读资源、端口与优雅退出。先用独立预览标签，保留 v2.0.0 构件、镜像和配置备份。
- [ ] **切换与撤回**。小流量验证后再扩大比例。发现契约回归、不可恢复同步错误或指标越界时停止扩大，撤回流量，停止 Rust 写入，保留现场副本。用已验证的最新兼容数据副本或切换前备份启动 v2，检查 `/`、`/ping`、`/status`和计数后恢复流量。记录回退期间的计数差额，禁止两个版本并写同一目录。
