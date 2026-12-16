# LabVision 0.2.1 · 单路摄像头预览

解压完整运行包并保留 device 子目录。Windows x64 运行 start.cmd，Linux x86_64 在解压目录执行 `sh start.sh`。Linux 使用 glibc、libstdc++ 和 zlib。无需数据库或大模型密钥。

1. 打开 [管理后台](http://127.0.0.1:8787/)，在「摄像头接入」填写设备 IPv4、厂商 SDK 端口（默认 3000）、通道（首通道填 1）及设备账号和密码。SDK 的账号、密码字段各允许最多 15 个 UTF-8 字节。
2. 点击「连接摄像头」。观察画面、帧编号和服务接收时间。预览使用主码流，每秒最多刷新 5 次，不录制视频。设备端需支持该厂商协议和 JPEG 抓图。
3. 认证失败时先核对账号再提交，避免锁定。网络中断或设备进程异常时自动重试，间隔从 2 秒增加至最多 30 秒。设备离线时不展示旧帧。若提示解码失败，检查配套库和设备码流。
4. 点击「断开连接」结束会话。关闭页面不会断开摄像头。连接参数仅由业务服务暂存于内存，退出后需重新填写。请在受信任的本机使用，同机其他用户也可能访问预览。
5. 「服务概览」每 5 秒检查一次 [业务服务](http://127.0.0.1:8787/api/health)。摄像头离线时业务服务仍可正常运行。

在终端按 Ctrl+C 停止服务。端口占用时，Linux 执行 `LAB_VISION_PORT=9090 sh start.sh`，Windows PowerShell 先执行 `$env:LAB_VISION_PORT=9090` 再执行 `.\start.cmd`。

## 连接异常诊断

先到「服务概览」确认版本为 0.2.1。主程序和 device 目录必须来自同一运行包。重试时可看预览下方的上次异常，以及终端中的 stage、code 和 reason。

| 提示 | 排查方向 |
| --- | --- |
| -304 | SDK 无法建立网络连接。核对运行主机访问的摄像头 IPv4 和 SDK 通信端口。 |
| -300 | SDK 登录等待应答超时。确认填写的是厂商 SDK 端口，排除误填网页或 RTSP 端口。 |
| 认证失败或锁定 | 暂停重试，核对设备端账号和登录权限。 |
| -307 / -308 | 已登录，检查通道编号、预览权限及主码流。 |
| 等待首帧或无法解码 | 已进入取流阶段，核对画面编码与运行库。 |

如需反馈，只需复制错误提示或终端中的 stage、code 和 reason，无需提供密码。

## 从源码构建

以下命令在项目根目录执行。使用 Node.js 22.12+、支持 2024 edition 的 Rust、CMake 3.20+ 和 C++17 工具链。将 SDK_ROOT 替换成对应系统的厂商包根目录，包含头文件、库文件和开发文档。

```sh
npm ci --prefix web
npm run build --prefix web
cargo test --locked
cargo build --release --locked
cmake -S device -B build/device -DSDK_ROOT="SDK_ROOT" -DCMAKE_BUILD_TYPE=Release
cmake --build build/device --config Release
cmake --install build/device --config Release --prefix target/release
```

运行 target/release 下的 lab-vision 或 lab-vision.exe。前端资源在编译时嵌入 Rust 程序。仅构建 Rust 时仍能打开页面，连接设备时会提示缺少设备程序。公开 CI 仅构建不含厂商文件的后台包。

## 联调与验证

Rust 启动 C++ 子进程，通过标准输入依次发送 IPv4、用户名、密码（各为一个长度字节及对应的 UTF-8 字节）、小端端口 u16 和从 0 起算的通道 u8。标准输出使用小端 i32 前缀，正数表示后续 JPEG 的字节数，负数表示连接阶段或错误。预览 API 为 GET /api/camera/frame，响应头 X-Frame-Id 和 X-Received-Ms 标识帧编号和接收时间，暂无画面返回 204。

在 web 目录执行 `npx playwright install chromium` 和 `npx playwright test`，默认使用 cargo build 生成的调试程序。完整模拟测试须使用隔离目录，禁止用测试库覆盖真实 SDK。以下为 macOS 本机测试命令，从项目根目录执行。

```sh
cargo build --locked
mkdir -p target/mock/device
cp target/debug/lab-vision target/mock/
clang++ -std=c++17 -I "$SDK_ROOT/头文件" device/main.cpp -o target/mock/device/lab-vision-device
clang++ -std=c++17 -I "$SDK_ROOT/头文件" -dynamiclib device/fake_sdk.cpp -o target/mock/device/libnvssdk.so
cd web
LAB_FAKE_DIR=../target/mock/device LAB_BINARY=../target/mock/lab-vision npx playwright test --workers=1
```

真机验收需分别在两个系统上核对错误凭据、实际画面变化、拔网线后旧画面清除、恢复网络后重新出图，以及设备进程退出后的恢复情况。模拟测试无法代替真机验收。
