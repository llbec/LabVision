# LabVision 0.1.0 启动说明

本轮提供本机管理后台和业务服务健康检查。启动无需数据库、摄像头、模型密钥或开发工具。

1. 解压与操作系统匹配的运行包。
2. Windows x64 双击 start.cmd，Linux x86_64 在解压目录执行 `sh start.sh`。
3. 打开 [服务概览](http://127.0.0.1:8787/)。页面每 5 秒请求一次 [健康检查](http://127.0.0.1:8787/api/health)，单次超时 3 秒。最近 40 条记录只保留在当前页面。
4. 在终端按 Ctrl+C 停止服务。保留页面可观察断连提示，重新启动后应自动恢复。

默认仅监听本机。端口占用时，Linux 执行 `LAB_VISION_PORT=9090 sh start.sh`，Windows PowerShell 先执行 `$env:LAB_VISION_PORT=9090` 再执行 `.\start.cmd`。浏览器同步改用该端口。

## 从源码构建

使用 Node.js 22.12+ 和支持 2024 edition 的稳定版 Rust，在项目根目录依次执行。先构建网页，Rust 编译时会将页面嵌入程序。

```sh
npm ci --prefix web
npm run build --prefix web
cargo build --locked
cargo run --locked
```

前端开发可同时运行 `npm run dev --prefix web`，开发代理指向默认后端端口。修改网页后需重新构建前后端才能更新嵌入版本。

在 web 目录执行 `npx playwright install chromium` 和 `npx playwright test`。测试自动启动独立服务，使用本机 18787 端口。
