# 从 v2 迁移到 Rust 版的配置变更

**破坏性变更**。进程环境与配置文件旁的 `.env` 统一使用 `HITOKOTO_` 前缀，层级用双下划线 `__` 分隔，字段名中的单下划线保持不变。Rust 版忽略无前缀的旧键，不自动迁移环境变量。原有 YAML 的层级和字段名保持不变。

升级前先核对服务管理器、Compose、容器环境和 `.env`。**旧的 `server.hosts` 失效后，缺省会监听所有网卡。** 旧的 `sentences.local_dir` 失效也可能使离线部署改用远程句库。应先改名再启动，并检查实际监听地址、端口及句库来源。

| v2 环境变量 | Rust 版环境变量 | 示例值 |
| --- | --- | --- |
| `server.hosts` | `HITOKOTO_SERVER__HOSTS` | `127.0.0.1,::1` |
| `server.port` | `HITOKOTO_SERVER__PORT` | `8000` |
| `server.compress_body` | `HITOKOTO_SERVER__COMPRESS_BODY` | `true` |
| `workers` | `HITOKOTO_WORKERS` | `2` |
| `api_name` | `HITOKOTO_API_NAME` | `sh-01` |
| `dev` 或 `DEV` | `HITOKOTO_DEV` | `false` |
| `json_logging` | `HITOKOTO_JSON_LOGGING` | `true` |
| `sentences.local_dir` | `HITOKOTO_SENTENCES__LOCAL_DIR` | `/srv/sentences` |
| `sentences.sync_cron` | `HITOKOTO_SENTENCES__SYNC_CRON` | `1 */30 * * * *` |
| `requests.hosts` | `HITOKOTO_REQUESTS__HOSTS` | `["v1.hitokoto.cn","api.hitokoto.cn"]` |
| `requests.save_interval_ms` | `HITOKOTO_REQUESTS__SAVE_INTERVAL_MS` | `10000` |
| `redis.host` | `HITOKOTO_REDIS__HOST` | `redis` |
| `redis.port` | `HITOKOTO_REDIS__PORT` | `6379` |

例如，从仓库根目录用本地句库启动时，下面这些设置可以写到 `config.yml` 同目录下的 `.env`。

```dotenv
HITOKOTO_SERVER__HOSTS=127.0.0.1
HITOKOTO_SERVER__PORT=8010
HITOKOTO_SENTENCES__LOCAL_DIR=packages/test-fixtures/bundle/v1.0.1
HITOKOTO_REQUESTS__HOSTS='["v1.hitokoto.cn","api.hitokoto.cn"]'
HITOKOTO_DEV=false
```

- 主机列表支持逗号分隔或 JSON 字符串数组。JSON 元素要用双引号。数组整体替换，`[]` 清空已有列表。空监听列表表示所有网卡，空统计列表仍会统计全局请求量。
- 布尔字段接受 `true`、`false`、`1`、`0`。整数字段按各自类型校验范围。文本字段保留原文，包括前导零。取消覆盖请删除环境变量，字符串 `undefined` 不再充当删除标记。Redis 凭据只通过受保护的配置或环境提供。
- CLI 保留 `-c/--config_file`、`-D/--dev`、`-v/--version`、`-h/--help` 和停服操作 `--export-requests`、`--import-requests`。旧 Rust 开发版的 `--server.port 8010` 等任意配置项参数会报错退出。请改用 YAML 或 `HITOKOTO_SERVER__PORT=8010`。关闭开发模式使用 `HITOKOTO_DEV=false`。
- 从高到低依次采用进程环境、显式 `-D`、同目录 `.env`、YAML、内置默认值。`HITOKOTO_DATA_DIR`、`HITOKOTO_NO_UPDATE_CHECK`、`HITOKOTO_BANNER` 和 `HITOKOTO_TEST_*` 独立于这套覆盖规则，只在相应进程环境中生效。
- [v2 部署页](https://developer.hitokoto.cn/sentence/deploy.html) 的 Compose 示例仍使用旧键。回退到 v2 时恢复对应版本的环境变量。统计历史的迁移和回退另见[开发指南](development/README.md)。

## 为 config.yml 启用补全和校验

把 [config.schema.json](../crates/hitokoto-api/config.schema.json) 放在 `config.yml` 旁边。使用支持 [YAML Language Server](https://github.com/redhat-developer/yaml-language-server#using-a-modeline) 的编辑器时，将下面的注释放在文件首行。也可以直接复制 [Rust 配置示例](../crates/hitokoto-api/config.example.yml)，示例中的本地句库路径以仓库根目录为工作目录。

```yaml
# yaml-language-server: $schema=./config.schema.json
server:
  hosts: ['127.0.0.1']
  port: 8000
```

路径相对于 YAML 文件。支持内联关联的编辑器也可使用顶层字段 `$schema: ./config.schema.json`。服务启动时无需读取 Schema。

Schema 面向 Rust 版 YAML，建议使用原生整数、布尔值和数组。需要保留前导零的文本请加引号，例如 `api_name: '00123'`。编辑器会标出拼错的键以及仅供 v2 使用的字段。为兼容旧文件，程序仍忽略未知字段。环境变量和 `.env` 继续按上文的文本规则解析。
