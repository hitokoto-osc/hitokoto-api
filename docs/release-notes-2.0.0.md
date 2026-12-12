# hitokoto-api 2.0.0 发行说明（草稿）

> 草稿，随 stacked PR 逐步补充；发布前整理。

升级步骤和配置对照见 [从 1.x 升级到 2.0](./migration-2.0.md)。

## 运行环境

- Node.js 要求 **>= 24.12**（`engines`）。也可以用 Bun，或者 Releases 中的单文件程序。
- 包管理器换成 pnpm（`packageManager` 指定版本），依赖从 npm 官方源安装。
- 源码改为 TypeScript（ES 模块），Node 直接运行，不需要编译。服务位于仓库的 `apps/api`；从源码启动用 `pnpm start` 或 `node apps/api/entry.ts`（以前是 `node core.js`）。pm2 配置改名为 `apps/api/ecosystem.config.cjs`，入口为 `entry.ts`。开发模式 `pnpm dev` 改用 `node --watch`，不再依赖 nodemon。
- Docker 镜像基于 `node:26-alpine`，运行 tsdown 构建产物：工作目录 `/usr/src/app`，启动命令 `node dist/entry.mjs`，镜像中没有 TypeScript 源码和开发依赖；数据目录仍是 `/usr/src/app/data`（`HITOKOTO_DATA_DIR`），挂载方式不变。不再发布 `alinode-*` 镜像。

## 句子数据（破坏性变更）

- **升级前提**：2.0 默认 `sentences.integrity: required`，只接受每个文件都带 sha256 和大小的句子包（协议 1.0.1，由 sentence-generator 2.1.0 生成）。官方句子包切换到 1.0.1 之前，或者自建句子包仍是 1.0.0 时，同步会被拒绝（错误码 `MissingIntegrity`），第一次启动会因此失败；这时可以把 `sentences.integrity` 设为 `auto`（有摘要就校验，没有只校验结构）。

- 句子不再保存在 Redis 中，而是以快照形式保存在数据目录的 `sentences/` 下，由各 Worker 读入内存。
  - 升级后第一次启动没有快照，会先下载一次句子包；之后启动直接使用本地快照。
  - 旧版本使用的 Redis 1、2 号库（`sentences_ab_switcher`）不再使用，可以 `FLUSHDB` 清空。
  - Docker / compose 部署请挂载数据目录（`/usr/src/app/data`），否则每次重建容器都要重新下载。
- 同步改为事务式：先完整下载到暂存目录并用 `@hitokoto/bundle-parser` 校验，成功后才切换；失败时继续使用当前版本，不再因为同步失败而退出（#628）。
- 遇到不支持的句子包协议（例如 1.1.x）时只记录错误并保留当前句子，提示升级程序。
- 远端版本低于本地版本时不会回滚。

### 配置变更

| 旧配置 | 新配置 |
|---|---|
| `remote_sentences_url`（已删除） | `sentences.index_url`（索引，默认 `https://sentences-bundle.hitokoto.cn/version.json`）和 `sentences.files_url`（文件，默认按版本固定的 jsDelivr 地址 `…/sentences-bundle@v{bundle_version}/`）。自建句子包：把两者指向自己的地址；`files_url` 留空表示与索引同目录 |
| `sentences_ab_switcher`（已删除） | 无 |
| — | `sentences.local_dir`：从本地句子包目录导入。离线部署另设 `HITOKOTO_NO_UPDATE_CHECK=1` 关闭 GitHub 版本检查，并关闭遥测和网易云等联网功能 |
| — | `sentences.integrity`：`required`（默认，文件必须带 sha256/size）或 `auto`（带了就校验） |
| — | `sentences.retain`、`timeout_ms`、`max_file_bytes`、`startup_retries`、`reload_jitter_ms`、`sync_cron` |

## Redis 改为可选（破坏性变更）

- 只有配置了 `redis.host` 才会使用 Redis，而且只用作网易云接口的共享缓存。不配置时，缓存在每个 Worker 的内存中（`cache.memory_max_entries`、`cache.memory_max_bytes`）。
- **不再有默认的 `127.0.0.1:6379`**：以前依赖默认值连接本机 Redis 的部署，如果还想用 Redis，需要显式配置 `redis.host`。
- Redis 配置了但连不上时，仍然会在多次失败后退出；没配置时不会尝试连接。
- 请求计数改由主进程汇总，每 `requests.save_interval_ms`（默认 10 秒）保存到数据目录的 `requests.json`；升级后第一次启动会从旧的 Redis 键导入一次累计值（仅在配置了 Redis 时）。
  - 计数是**每个实例各自统计**。以前多个实例共用一个 Redis 时，实际上是后写的覆盖先写的，并不是合计。
  - 按秒的历史不再保存，重启后 `/status` 的 `past_minute`、`past_hour`、`past_day` 在历史不足时为 `null`。统计图返回数组，缺少历史的点为 `null`，但 `requests.hosts[主机名].day_map` 的首点在缺少历史时为 `0`。
  - 不再每秒向 Redis 写两个键（稳态约 18 万个 `cache:requests:count:*` 键），旧键会按 TTL 自行过期。
- `docker-compose.yml` 中的 `redis` 服务放进了 `redis` profile，默认不启动。

## 接口行为

- `GET /` 不再出现“伪 400”：以前按分类抽取时，可能抽到一个长度范围有重叠、但区间内实际没有句子的分类，返回 400；现在只在区间内确实有句子的分类中抽取。抽取分布（先在分类间均匀，再在分类内均匀）不变。
- `GET /?encode=js` 输出的 `querySelector` 参数改用 JSON 双引号字符串，选择器中的引号、反斜杠和换行会转义。按文本匹配旧单引号格式的客户端需同步调整。
- 网易云接口修复：
  - 请求参数使用校验转换后的值。数字和布尔值按类型传递，例如 `nocache=false` 可读取缓存，`quick=false` 不启用快速查询。搜索类型统一转为大写，省略参数时采用各接口的默认值。
  - 歌词和评论使用独立缓存。评论按 `limit`、`offset`、`before` 区分页，歌单按 `s` 区分。曾混用的旧缓存键不再读取，无需清空 Redis。
  - `/nm/album/:id` 以前返回的是歌手信息（调用错了上游接口），现在返回专辑信息（`album`、`songs`）。
  - `/nm/mv/:mvid` 在缓存未命中时会一直调用自己，请求得不到响应；现在正常返回。
  - `/nm/url/mv/:mvid` 以前跳转到错误的地址（`Location: 301`），现在以 301 跳转到 `/nm/mv/:mvid`。
  - `/nm/summary` 在歌曲没有封面 ID 时，会按专辑重新查找封面（以前这一步没有等待查询结果，总是用默认封面并标记 `status: 500`）。
- 其余路由的响应与 1.8.0 相同（由响应快照测试保证）。
- 框架升级到 Koa 3。查询参数改用 `URLSearchParams` 解析，解码结果与以前相同（重复参数、`+`、非法的百分号编码都一样）；唯一的区别是以前只解析前 1000 个参数，现在全部解析。
- 路由库从 `koa-router` 换成 `@koa/router` 15。每条路由的匹配结果不变（末尾斜杠、大小写、编码和非法编码的参数、`/nm/picture/:id` 可选的高度、405 和 `Allow` 头都由路由表测试固定）。开启 Sentry 性能追踪时，图片接口的事务名变为 `GET /nm/picture/:id{/:height}`。
- 安全响应头由 helmet 8 生成（koa-helmet 9）：`Strict-Transport-Security` 的 `max-age` 从 180 天（15552000）变为 365 天（31536000），其余响应头与以前相同。

## 遥测默认关闭（破坏性变更）

- `telemetry.error` 和 `telemetry.performance` 默认改为 `false`，Sentry 默认不发送任何数据。需要时显式设为 `true`（数据发送到一言项目的 Sentry）。
- 两项各自生效：以前只有两项**都**开启时才会连接 Sentry，现在只开 `telemetry.error` 也会报告错误，只开 `telemetry.performance` 也会采样性能。
- 删除了 `telemetry.usage`：它从来没有实现，设置与否都没有作用（#313 实现时再以明确同意的方式加入）。
- 5xx 错误现在一定写入错误日志（以前由于一个判断错误，请求中的 5xx 错误既不写日志也不上报）。开启 `telemetry.error` 且不是开发模式时上报 Sentry；网易云上游无法恢复的错误只写日志，不上报。
- 请求日志按状态码类别着色（2xx 绿、3xx 青、4xx 黄、5xx 红）；以前所有状态码都是黄色。

## 新增配置

- `server.hosts`：只在给定的地址上监听，例如 `['127.0.0.1', '::1']`（环境变量可写 `server.hosts='127.0.0.1,::1'`）。不设置时与以前一样监听所有网卡。旧的 `server.host` 从来没有生效过，已从默认配置中删除；配置文件里还有它时启动会打一条警告。
- `server.accept`：Worker 接收连接的方式，`primary`（默认，与以前相同）、`shared`（`SCHED_NONE`）或 `reuseport`（`SO_REUSEPORT`，只支持 Linux 上的 Node，其他环境启动时报配置错误）。Linux 上短连接为主时，`shared` / `reuseport` 的吞吐明显更高；keep-alive 下没有差别。Bun 和单文件程序下此项无效。

## 其他

- 测试框架换成 vitest；ESLint 换成 flat config。
