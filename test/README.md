# 测试

- 运行器：[vitest](https://vitest.dev)，`pnpm test`。
- `blackbox_http/`：黑盒测试。`support/global-setup.mjs` 先启动一个 core 进程（默认 `node core.js`；`HITOKOTO_TEST_RUNTIME=bun` 用 Bun；`HITOKOTO_TEST_BINARY=<path>` 用编译好的单文件程序），测试通过 HTTP 访问它。需要本地 Redis（127.0.0.1:6379）。
- `unit/`：单元测试，用 `createRequire` 加载 `src/` 中的 CommonJS 模块。
