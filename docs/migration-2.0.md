# 从 1.x 升级到 2.0

本文是升级步骤和配置对照。每项改动的原因和细节见 [2.0.0 发行说明](./release-notes-2.0.0.md)。

## 升级前先确认

1. **运行环境**：Node.js >= 24.12，或者 Bun，或者 Releases 中的单文件程序（不需要 Node.js）。
2. **句子包的协议版本**：2.0 默认只接受带摘要的句子包（协议 1.0.1，`sentences.integrity: required`）。
   - 官方句子包还没有切换到 1.0.1 之前，或者你用的是自建的 1.0.0 句子包，请在配置中写 `sentences.integrity: auto`。否则同步会被拒绝（错误码 `MissingIntegrity`），第一次启动会失败。
3. **Redis**：2.0 不再默认连接 `127.0.0.1:6379`。
   - 句子和请求计数都不再放在 Redis 里，大多数部署可以直接去掉 Redis。
   - 如果想继续用 Redis 作为网易云接口的共享缓存（多个 Worker、多个实例共用），必须显式配置 `redis.host`。
4. **数据目录要能持久保存**：句子快照（`sentences/`）和请求累计数（`requests.json`）都写在数据目录里。Docker 部署请挂载 `/usr/src/app/data`，否则每次重建容器都要重新下载句子，请求累计数也会清零。

## 按部署方式升级

### Docker / docker compose

- 镜像的数据目录仍是 `/usr/src/app/data`，原来的挂载不用改。
- 镜像改为运行构建产物（`node dist/entry.mjs`）。如果你覆盖过启动命令（例如 `node core.js`），请删掉覆盖，或者改成 `node dist/entry.mjs`。
- 不再发布 `alinode-*` 镜像，请改用 `hitokoto/api`。
- 新的 `docker-compose.yml` 默认不启动 Redis；需要时用 `docker compose --profile redis up -d`，并取消 `redis.host` 的注释。

### 单文件程序

替换可执行文件即可。数据目录（默认是程序所在目录下的 `data/`，或 `HITOKOTO_DATA_DIR`）和 `-c` 参数的用法不变。

### 从源码运行

仓库改成了 pnpm workspace，服务移到了 `apps/api`：

| 1.x | 2.0 |
|---|---|
| 数据目录 `./data`（配置文件 `./data/config.yml`） | `apps/api/data`（配置文件 `apps/api/data/config.yml`）。把原来的 `data/` 移过去，或者用 `HITOKOTO_DATA_DIR` 指向原来的目录 |
| `yarn install`（Yarn 4） | `pnpm install --prod --frozen-lockfile` |
| `node core`（`yarn start`） | `pnpm start`，或 `node apps/api/entry.ts`（Bun：`bun apps/api/entry.ts`） |
| pm2：`ecosystem.config.js`（`ecosystem.alinode.config.js`） | `apps/api/ecosystem.config.cjs`（不再有 alinode 版本） |
| `yarn dev`（nodemon） | `pnpm dev`（`node --watch`） |

## 配置对照

### 删除的配置

升级后这些键即使还留在配置文件里也不会生效。

| 配置 | 处理方式 |
|---|---|
| `remote_sentences_url` | 改用 `sentences.index_url`（句子包索引 `version.json` 的地址）和 `sentences.files_url`（文件地址，`{bundle_version}` 会替换为版本号，留空表示与索引同目录）。用官方句子包时两项都不用写 |
| `sentences_ab_switcher` | 删除即可。旧版本用的 Redis 1、2 号库不再使用；确认不再回滚到 1.x 之后，可以对它们执行 `FLUSHDB` |
| `server.host` | 删除即可。它在 1.x 中就没有生效过（服务总是监听所有网卡），2.0 中设置了会打一条警告。要只在指定地址上监听，用新的 `server.hosts` |
| `telemetry.usage` | 删除即可。它从来没有实现过 |

### 默认值改变的配置

| 配置 | 1.x | 2.0 |
|---|---|---|
| `redis.host` / `redis.port` | `127.0.0.1` / `6379` | 无默认值：不配置 `redis.host` 就不使用 Redis |
| `telemetry.error` | `true` | `false` |
| `telemetry.performance` | `true` | `false` |
| `sentences.integrity`（新配置） | — | `required`（见上文“句子包的协议版本”） |

关于遥测：1.x 只有 `telemetry.error` 和 `telemetry.performance` **都**为 `true` 时才会连接 Sentry。2.0 中两项各自生效。想保持 1.x 的默认行为（两项都开），需要显式写上：

```yaml
telemetry:
  error: true
  performance: true
```

### 新增的配置

都有默认值，不写也能运行。

| 配置 | 默认值 | 作用 |
|---|---|---|
| `server.hosts` | 不设置（所有网卡） | 只在给定的地址上监听，例如 `['127.0.0.1', '::1']`；环境变量写 `server.hosts='127.0.0.1,::1'` |
| `server.accept` | `primary` | Worker 接收连接的方式：`primary`、`shared` 或 `reuseport`（只支持 Linux 上的 Node） |
| `sentences.index_url` | `https://sentences-bundle.hitokoto.cn/version.json` | 句子包索引 |
| `sentences.files_url` | `https://cdn.jsdelivr.net/gh/hitokoto-osc/sentences-bundle@v{bundle_version}/` | 句子包文件 |
| `sentences.local_dir` | 空 | 从本地句子包目录导入，不访问网络（离线部署） |
| `sentences.integrity` | `required` | `required` 或 `auto` |
| `sentences.retain` | `2` | 本地保留的快照数 |
| `sentences.timeout_ms` | `30000` | 每个请求的超时 |
| `sentences.max_file_bytes` | `67108864` | 单个文件的大小上限 |
| `sentences.startup_retries` | `3` | 没有本地快照时，启动同步的尝试次数 |
| `sentences.reload_jitter_ms` | `1000` | 句子更新后，各 Worker 重新加载前随机等待的上限 |
| `sentences.sync_cron` | `1 */30 * * * *` | 检查句子包更新的时间 |
| `cache.memory_max_entries` | `1000` | 没有 Redis 时，每个 Worker 缓存的条数上限 |
| `cache.memory_max_bytes` | `33554432` | 没有 Redis 时，每个 Worker 缓存的大小上限 |
| `requests.save_interval_ms` | `10000` | 请求累计数写入 `requests.json` 的间隔 |

## 升级后检查

1. 启动日志中没有 `MissingIntegrity`，也没有 `server.host has no effect` 的警告（有的话按上文处理）。
2. 数据目录下出现了 `sentences/current` 和 `sentences/snapshots/`。
3. `GET /` 返回句子；`GET /status` 中 `server_status.hitokoto` 的 `total`（句子数）和 `last_updated`（句子包的更新时间）是预期的值。
4. 请求累计数：第一次启动时，如果配置了 Redis，会从旧的 Redis 键导入一次；没有 Redis 时从 0 开始。`/status` 中的 `past_minute`、`past_hour`、`past_day` 和统计图在对应时间过去之前为 `null`，这是正常的。
5. 多实例部署：`/status` 中的请求数是每个实例各自的数，不再是多实例共用一个 Redis 时的数（那时后写的会覆盖先写的，也不是合计）。

## 回滚

1.x 在 `v1.x` 分支上继续维护。回滚前请注意：

- 1.x 需要 Redis，句子保存在 Redis 的 1、2 号库中。在确认不再回滚之前，不要清空这两个库。
- 2.0 写入数据目录的 `sentences/` 和 `requests.json`，1.x 不会读取，可以留着。2.0 运行期间的请求数不会回到 1.x 的计数中。
- 配置文件中 2.0 新增的键，1.x 会忽略；被删除的键（`remote_sentences_url`、`sentences_ab_switcher` 等）需要按 1.x 的写法加回去。
