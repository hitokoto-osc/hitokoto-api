<p align="center">
  <img src="./img/logo.png" width="160" alt="Hitokoto" />
</p>

<h1 align="center">Hitokoto API v3 (Rust)</h1>

<p align="center">
  从你自己的收藏中提供随机语录，支持在线或离线运行。
</p>

<p align="center">
  <a href="#快速开始">快速开始</a> ·
  <a href="#docker-镜像标签">Docker 镜像标签</a> ·
  <a href="https://developer.hitokoto.cn/">API 参考</a> ·
  <a href="docs/migration-rust.md">从 v2 升级</a> ·
  <a href="https://github.com/hitokoto-osc/hitokoto-api/issues/new">报告问题</a>
</p>

<p align="center">
  <a href="https://github.com/hitokoto-osc/hitokoto-api/actions/workflows/rust.yml"><img alt="Rust CI" src="https://github.com/hitokoto-osc/hitokoto-api/actions/workflows/rust.yml/badge.svg?branch=main" /></a>
  <a href="https://github.com/hitokoto-osc/hitokoto-api/actions/workflows/deploy_to_dockerhub_latest.yml"><img alt="Docker alpha" src="https://github.com/hitokoto-osc/hitokoto-api/actions/workflows/deploy_to_dockerhub_latest.yml/badge.svg?branch=main" /></a>
  <a href="https://github.com/hitokoto-osc/hitokoto-api/actions/workflows/rust-preview.yml"><img alt="Release packaging" src="https://github.com/hitokoto-osc/hitokoto-api/actions/workflows/rust-preview.yml/badge.svg?branch=main" /></a>
</p>

<p><a href="README.md">English</a> &middot; <strong>简体中文</strong></p>

> [!NOTE]
> **从 v2 升级？** 在复用任何数据之前，请先阅读[迁移指南](docs/migration-rust.md)。
> 关于 **v2（Node.js）**（包括网易云音乐路由），请参见
> [hitokoto-api-node](https://github.com/hitokoto-osc/hitokoto-api-node)。

## 功能特性

- **按分类和长度筛选语录。** 支持返回 JSON、纯文本、JavaScript 或 JSONP，编码支持 UTF-8 或 GBK。
- **更新期间持续提供服务。** 单个 Rust 进程在多个监听器之间共享内存索引。新数据包只有在验证通过后才会替换当前活跃的数据包。
- **离线重启**：可从保存的快照重启，或将服务指向本地数据包。
- **在 `/status` 上查看流量。** 请求总数和近期历史记录保存在本地，无需 Redis 服务器。

## 快速开始

**从 v3.1.0 起，官方下载包和镜像默认向一言的 Sentry 项目上报错误。** 如需关闭，请在启动前设置进程环境变量 `HITOKOTO_SENTRY__ENABLED=false`。使用 Docker 时，在镜像名前添加 `-e HITOKOTO_SENTRY__ENABLED=false`。

### Docker

**使用 `hitokoto/api:latest` 启动**，这是推荐的稳定镜像，基于 Debian slim。首次运行会下载句子数据包。后续启动请保留命名卷。

```sh
docker run --rm --name hitokoto \
  -p 127.0.0.1:8000:8000 \
  -v hitokoto-data:/data \
  hitokoto/api:latest
```

容器以 UID/GID 10001 身份写入 `/data`。每个运行实例应使用独立的卷。切换变体前请先执行 `docker stop hitokoto` 停止容器。

#### Docker 镜像标签

[Docker Hub](https://hub.docker.com/r/hitokoto/api/tags) 上的所有 v3 镜像均支持 Linux amd64 和 arm64。

| 镜像 | 使用场景 |
| --- | --- |
| `hitokoto/api:latest` | **推荐用于生产环境。** 跟踪 Debian slim 上的最新稳定版本。 |
| `hitokoto/api:latest-alpine` | 在基于 musl 的轻量级 Alpine Linux 上使用最新稳定版本。 |
| `hitokoto/api:release` | Debian 上 `latest` 的兼容别名。 |
| `hitokoto/api:<version>` | 固定在 Debian 上的某个特定稳定版本。 |
| `hitokoto/api:<version>-alpine` | 固定在 Alpine 上的某个特定稳定版本。 |
| `hitokoto/api:alpha` | 在发布前测试 Debian 上来自 `main` 的变更。 |
| `hitokoto/api:alpha-alpine` | 在发布前测试 Alpine 上来自 `main` 的变更。 |

`<version>` 请使用不带前导 `v` 的版本号。为实现可重复部署，请固定镜像摘要（digest）。

标准镜像（如 `hitokoto/api:3.2.0`）不含 OTLP。需要追踪时，在版本号、`latest` 或 `alpha` 标签末尾加上 `-telemetry`。Alpine 的后缀放在它前面，例如 `hitokoto/api:3.2.0-telemetry` 和 `hitokoto/api:3.2.0-alpine-telemetry`。

每次推送到 `main` 都会触发四个 `alpha` 镜像的构建。这些预览版本可能在发布之间发生变化。生产环境请使用稳定标签。

### 独立二进制文件

下载适用于 Linux 或 macOS（x64 或 arm64）或 Windows（x64）的[最新稳定可执行文件](https://github.com/hitokoto-osc/hitokoto-api/releases/latest)。对照 `SHA256SUMS` 校验其 SHA-256。在 Unix 上，启动前请对文件执行 `chmod +x`。macOS 用户请查看发布说明中的 Developer ID 签名和公证状态。未经公证的下载可能被 Gatekeeper 阻止。

### 从源码构建

安装 [rustup](https://rustup.rs/) 后，在仓库根目录运行以下命令。构建使用固定的工具链和锁定文件。

```sh
cargo build --release --locked --features sentry
HITOKOTO_SERVER__HOSTS=127.0.0.1 ./target/release/hitokoto-api
```

在 Windows 上，构建后使用 PowerShell。

```powershell
$env:HITOKOTO_SERVER__HOSTS = '127.0.0.1'
.\target\release\hitokoto-api.exe
```

如需离线试用，可改为运行 `cargo run --release --locked -- -c crates/hitokoto-api/config.example.yml`。该示例使用本仓库中的小型[测试数据包](tests/fixtures/bundle)。更换数据源时请使用单独的数据目录。

### 试用 API

服务报告 `HTTP ready` 后，打开第二个终端。

```sh
curl -fsS 'http://127.0.0.1:8000/ping'
curl -fsS 'http://127.0.0.1:8000/?c=k&encode=text'
curl -fsS 'http://127.0.0.1:8000/?c=a&c=b&min_length=10&max_length=30'
curl -fsS 'http://127.0.0.1:8000/status?coverage=1'
```

两个版本均可设置 `HITOKOTO_MANAGEMENT__ENABLED=true` 开启本地指标。从 v3.2.0 起，两个版本都可以[向 Moe 推送快照](docs/observability.md#push-snapshots-to-moe)，无需开放管理端口。

需要追踪时，请选择文件名含 `-telemetry-` 的下载包或标签以 `-telemetry` 结尾的镜像，并设置 `HITOKOTO_TELEMETRY__EXPORTER=otlp`。指标和追踪均默认关闭。Sentry 上报内容、采样率与容器配置见[节点可观测性](docs/observability.md)。

## 配置

设置 `HITOKOTO_DATA_DIR` 以指定配置、快照、日志和请求历史的存放位置。二进制文件默认使用可执行文件旁边的 `data/` 目录。除非通过 `-c <path>` 指定路径，否则它会读取该目录下的 `config.yml`。主机列表为空时监听所有接口。

请将 [YAML 示例](crates/hitokoto-api/config.example.yml) 和 [JSON Schema](crates/hitokoto-api/config.schema.json) 放在一起以获得编辑器补全。将示例中的 `sentences.local_dir` 替换为你自己的数据包目录，或省略该字段以从远程镜像同步。

```yaml
# yaml-language-server: $schema=./config.schema.json
server:
  hosts: ["127.0.0.1"]
  port: 8000
sentences:
  integrity: required
```

此回环配置适用于独立进程。在 Docker 中，请使用容器默认监听配置，并如上方所示限制主机端口。环境变量会覆盖 YAML 配置。例如，`HITOKOTO_SERVER__PORT=8010` 会设置 `server.port`。只会读取所选 YAML 文件旁边的 `.env` 文件。

## 文档

| 指南 | 内容 |
| --- | --- |
| [从 v2 迁移](docs/migration-rust.md) | 环境变量、卷布局、请求历史和回滚 |
| [开发](docs/development/README.md) | 本地设置、测试、配置和故障排查 |
| [架构](docs/development/architecture.md) | 请求处理、索引更新和存储归属 |
| [Rust 约定](docs/development/rust.md) | 代码审查、错误处理和工作区检查 |
| [发布构建](docs/spec/2026-12-18-rust-rewrite/tasks.md#release-builds) | 原生目标、校验和与签名 |
| [容器构建](docs/spec/2026-12-18-rust-rewrite/tasks.md#container-builds) | GNU 和 musl 二进制文件、镜像测试和标签 |

[许可证](LICENSE)
