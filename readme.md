<h1 align="center">Hitokoto API</h1>

<div align="center">
  <img src="https://raw.githubusercontent.com/hitokoto-osc/hitokoto-api/refs/heads/master/img/logo.png" alt="Banner"/>
</div>

<p align="center">
  <strong>用代码表达言语的魅力，用代码书写山河的壮丽。</strong>
</p>

![alt](./img/screenshot.png)
  
![Node.js CI](https://github.com/hitokoto-osc/hitokoto-api/workflows/Node.js%20CI/badge.svg?branch=master) [![DeepScan grade](https://deepscan.io/api/teams/9730/projects/12316/branches/188710/badge/grade.svg)](https://deepscan.io/dashboard#view=project&tid=9730&pid=12316&bid=188710) [![Code Climate](https://codeclimate.com/github/hitokoto-osc/hitokoto-api/badges/gpa.svg)](https://codeclimate.com/github/hitokoto-osc/hitokoto-api)  

本项目是基于 Teng-koa 实现的一言接口程序。相较于单纯的一言程序，此框架提供了扩展性。
  
以下是相对于 v0 （PHP 版本）新加入的功能：
  
* 请求统计
* 支持返回 JS 回调函数
* 支持 length 区间返回
* 返回 JS 的支持
* 支持 GBK 编码
* 开源数据集
* 可选的遥测（Sentry 错误报告与性能监控，默认关闭）
* 支持多进程运行
* A/B 无感知更新数据
* 官方扩展
  * 网易云音乐
  
我们一直致力于框架的可维护性与可扩展性，这也是为什么我们选择下一版本（v2）将使用 Go 编写。  
由于历史问题，此框架存在着很多不足（需要重构）的地方，我们将分 2 个大版本完全重构掉这些问题（基于 Alinode, DeepScan, CodeClimate 分析结果)
  
> **关于贡献**  
> 您可以关注我们的开发者文档，我们在其中简单介绍了本框架的基本运作机理，这将会使你为此框架开发扩展异常容易（比如：加一个 QQ 音乐接口）
  
## 外部依赖

* 无。Redis 是可选的：配置 `redis.host` 后，网易云接口的缓存放在 Redis 中，由多个 Worker、多个实例共享；不配置时缓存在每个 Worker 的内存中。
  
## 日记

* 调试日记，警告信息都会打印在 `Console`
* 日记文件只保存 `error`，保存在数据目录的 `logs/hitokoto_error.log`
* 请求计数由主进程汇总，定期保存到数据目录的 `requests.json`，重启后恢复（按秒的历史不保存，重启后 `/status` 中的 `past_*` 和统计图需要一段时间才会有值）

## 句子数据

* 句子保存在数据目录的 `sentences/` 下（数据目录默认是 `apps/api/data`，可用 `HITOKOTO_DATA_DIR` 指定），每个版本一个快照目录，`current` 文件指向正在使用的版本。各 Worker 把句子读进内存，Redis 不再保存句子。
* 启动时如果已有快照，直接用它启动，随后在后台同步；只有第一次启动（没有任何快照）时才会先下载，失败则退出。
* 默认每 30 分钟检查一次更新（`sentences.sync_cron`）。新版本先完整下载并校验，通过后才切换；失败时继续使用当前版本。
* 离线部署：把 [sentences-bundle](https://github.com/hitokoto-osc/sentences-bundle) 检出到本地，配置 `sentences.local_dir` 指向它，句子同步就只读取本地文件。另设环境变量 `HITOKOTO_NO_UPDATE_CHECK=1` 关闭 GitHub 版本检查，并关闭遥测和网易云等联网功能。
* Docker 部署时请把数据目录挂载出来（见下文），否则重建容器后需要重新下载句子。

## 开始使用

### 常规使用

首先配置好 Node.js 环境（>=24.12，推荐当前 LTS），以及 [pnpm](https://pnpm.io/installation)（例如 `npm i -g pnpm`；pnpm 会自动切换到 `package.json` 中 `packageManager` 指定的版本）。也可以用 [Bun](https://bun.sh) 运行：`bun apps/api/entry.ts`。  
**请注意：本项目使用 pnpm 管理依赖（锁文件为 `pnpm-lock.yaml`），不支持使用 npm、Yarn 安装依赖。**  

1. 克隆仓库 `git clone https://github.com/hitokoto-osc/hitokoto-api.git your_workdir`
2. 进入仓库 `cd your_workdir`
3. 安装依赖 `pnpm install --prod --frozen-lockfile`
4. 复制配置 `cp apps/api/config.example.yml apps/api/data/config.yml`，根据需要对其进行配置。
5. 启动程序 `pnpm start`（或 `node apps/api/entry.ts`）

仓库是 pnpm workspace：服务本体在 `apps/api`（包名 `@hitokoto/api`），根目录的 `pnpm test`、`pnpm start` 等脚本会转给它。

### 单文件可执行程序

[Releases](https://github.com/hitokoto-osc/hitokoto-api/releases) 提供由 `bun build --compile` 打包的单文件程序（Linux / macOS / Windows），无需安装 Node.js、依赖或 Redis：

```shell
./hitokoto-linux-x64            # 首次启动会在程序所在目录生成 data/config.yml
./hitokoto-linux-x64 -c /etc/hitokoto/config.yml
HITOKOTO_DATA_DIR=/var/lib/hitokoto ./hitokoto-linux-x64   # 指定数据目录
```

自行构建：`pnpm build:bin`（需要 Bun），产物在 `dist/`。新增或删除 `src/controllers`、`src/crons` 下的文件后，请运行 `pnpm build:manifest` 更新静态清单（CI 会检查）。

### 容器使用

* 常规使用（不需要 Redis），由于使用共享网络，请留意 8000 端口是否被占用。

```shell
docker run \
-v /path/to/your/data/dir:/usr/src/app/data \
--network host \
hitokoto/api
```

其他高深玩法（比如说不共享网络），还请自己摸索。

* 我们提供 docker-compose 配置，有需要的可以自行下载使用。需要 Redis 时用 `docker compose --profile redis up -d` 启动，并在 `docker-compose.yml` 中取消 `redis.host` 的注释。

### 监听地址（`server.hosts`）

默认监听所有网卡。只想在本机或指定网卡上提供服务时，配置 `server.hosts`，例如 `['127.0.0.1', '::1']`（环境变量写 `server.hosts='127.0.0.1,::1'`）。

### 从 1.x 升级

见 [从 1.x 升级到 2.0](docs/migration-2.0.md)。

### 连接接收方式（`server.accept`）

默认 `primary`，即 Node 的默认调度。Linux 上短连接为主、主进程 accept 成为瓶颈时，可以改为 `shared`（各 Worker 直接接收）或 `reuseport`（各 Worker 用 `SO_REUSEPORT` 各自绑定，只支持 Linux 上的 Node）。keep-alive 连接下三者没有差别；Bun 和单文件程序下此项无效。

## Benchmark

以下数据仅供参考。测试环境为 Windows 10 20H2 x64, WSL 1. 实例启用了 8 个 Workers。由于是单机测试（而且不是 Ubuntu 真机），所以数据是娱乐数据。

```shell
$ node -v
v16.1.0
$ wrk -t8 -c1000 -d10s --latency http://127.0.0.1:8000
Running 10s test @ http://127.0.0.1:8000
  8 threads and 1000 connections
  Thread Stats   Avg      Stdev     Max   +/- Stdev
    Latency    85.06ms   18.51ms 180.85ms   74.85%
    Req/Sec     1.47k   222.90     2.30k    82.00%
  Latency Distribution
     50%   87.66ms
     75%   95.61ms
     90%  104.91ms
     99%  124.37ms
  117210 requests in 10.06s, 125.89MB read
Requests/sec:  11650.18
Transfer/sec:     12.51MB
$ screenfetch
                          ./+o+-       root@DESKTOP-89TMCM6
                  yyyyy- -yyyyyy+      OS: Ubuntu 20.04 focal(on the Windows Subsystem for Linux)
               ://+//////-yyyyyyo      Kernel: x86_64 Linux 4.4.0-19041-Microsoft
           .++ .:/++++++/-.+sss/`      Uptime: 2d 22h 26m
         .:++o:  /++++++++/:--:/-      Packages: 712
        o:+o+:++.`..```.-/oo+++++/     Shell: fish 3.2.2
       .:+o:+o/.          `+sssoo+/    Disk: 540G / 625G (87%)
  .++/+:+oo+o:`             /sssooo.   CPU: Intel Core i7-10875H @ 16x 2.304GHz
 /+++//+:`oo+o               /::--:.   RAM: 11965MiB / 16288MiB
 \+/+o+++`o++o               ++////.
  .++.o+++oo+:`             /dddhhh.
       .+.o+oo:.          `oddhhhh+
        \+.++o+o``-````.:ohdhhhhh+
         `:o+++ `ohhhhhhhhyo++os:
           .o:`.syhhhhhhh/.oo++o`
               /osyyyyyyo++ooo+++/
                   ````` +oo+++o\:
                          `oo++.
```
## Star History

<a href="https://www.star-history.com/?repos=hitokoto-osc%2Fhitokoto-api&type=date&legend=top-left">
 <picture>
   <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/chart?repos=hitokoto-osc/hitokoto-api&type=date&theme=dark&legend=top-left" />
   <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/chart?repos=hitokoto-osc/hitokoto-api&type=date&legend=top-left" />
   <img alt="Star History Chart" src="https://api.star-history.com/chart?repos=hitokoto-osc/hitokoto-api&type=date&legend=top-left" />
 </picture>
</a>

## About
This project is miantained by WANG SONE HE.
