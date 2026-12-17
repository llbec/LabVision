# LabVision 0.4.2 · 本地人员检测、摄像头预览与现场语音试播

解压完整运行包并保留 device、media 和 ai 子目录。Windows x64 运行 start.cmd，Linux x86_64 在解压目录执行 `sh start.sh`。Linux 使用 glibc、libstdc++ 和 zlib。无需数据库或大模型密钥。

1. 打开 [管理后台](http://127.0.0.1:8787/)，在「摄像头接入」填写设备 IPv4、厂商 SDK 端口（默认 3000）、通道（首通道填 1）及设备账号和密码。SDK 的账号、密码字段各允许最多 15 个 UTF-8 字节。
2. 点击「连接摄像头」。默认先显示 JPEG，再切换到 WebRTC 连续画面，画面下方显示实际协商的编码、分辨率和解码帧率。预览不录制视频。设备端需支持该厂商协议和 JPEG 抓图。
3. 认证失败时先核对账号再提交，避免锁定。网络中断或设备进程异常时自动重试，间隔从 2 秒增加至最多 30 秒。设备离线时不展示旧帧。若提示解码失败，检查配套库和设备码流。
4. 点击「断开连接」结束会话。关闭页面不会断开摄像头。业务服务通过子进程环境变量传递 RTSP 凭据，连接参数不写入配置和日志，退出后需重新填写。请在受信任的本机使用，同机其他用户也可能访问预览。
5. 「服务概览」每 5 秒检查一次 [业务服务](http://127.0.0.1:8787/api/health)。摄像头离线时业务服务仍可正常运行。

### 推理自检

Windows 双击根目录的 `check-ai.cmd`，Linux 在解压目录运行 `./lab-vision --check-ai`。自检只在本机用空白输入执行一次推理，无需连接摄像头。正常应显示 `OK: ONNX Runtime CPU + YOLO11n inference`。本版原始权重大小为 10720228 字节。

- `vc_runtime` 表示指定的 Visual C++ DLL 无法加载，请安装或修复[微软 x64 运行库](https://aka.ms/vc14/vc_redist.x64.exe)并重启程序。
- `runtime_load`、`runtime_init` 或 `session_init` 表示运行库或会话初始化失败。保留具体错误码，检查是否完整解压、文件是否被拦截。
- `model_read` 或 `model_load` 表示权重无法读取或解析。检查文件权限，并与运行包内的原始权重核对。
- 若进程直接退出，请记录退出码。后台日志中 `detector startup failed` 包含子进程退出码和错误摘要。

### 本地人员检测

1. 设备在线后，在预览下方点击「开启检测」。后台从 SDK 取得最新 JPEG，每秒最多分析两张。YOLO11n 在 CPU 上检查全画面或选定区域，输入为 640×640，人员分数阈值 0.40，重复框抑制 IoU 阈值 0.45。无需 Python 或独立显卡，图像不发送到云端。
2. 查看人数、模型推理耗时、单次处理总耗时和帧编号。总耗时包括进程通信、图像解码、缩放、推理与后处理，不含采样等待与浏览器刷新。计数表示该帧检测到的人数，本版本仅检测人员，不判断手套佩戴。
3. 关闭页面后检测继续。设备断流时暂停，超过 3 秒的结果不再显示。自动重连后分析新帧。点击「停止检测」或主动断开连接会结束检测，重新连接后需手动开启。
4. 模型缺失时检查 ai/yolo11n.onnx。加载失败时检查 ai 目录中的运行库及系统依赖。Windows 需要 Microsoft Visual C++ v14 x64 运行库，可使用[微软官方安装包](https://aka.ms/vc14/vc_redist.x64.exe)。Linux 运行包在 Debian 12 x86_64 容器验证。加载异常每 10 秒重试，推理异常 3 秒后重启检测进程。
5. 实机验证时先仅预览，再开启检测，各运行 1 分钟。记录任务管理器中两个 lab-vision 进程合计 CPU 和内存、浏览器预览帧率、检测耗时。依次演示无人、一人、多人、遮挡、离开及断线恢复。日志中 person detection 的 count 为人数，inference_ms 和 total_ms 分别为推理及处理耗时。

### 检测区域与标注

1. 连接摄像头后点击「设置检测区域」，在有效画面中按住鼠标拖动或用手指框选，点击「确认区域」。宽和高至少各占原画面 2%。拖动时可反向框选，黑边不计入坐标。点击「取消」保留原设置。
2. 黄色虚线标识当前区域。修改后自动应用于下一次采样，不需要重连或重载模型。点击「恢复全画面」清除限制。区域在同一设备会话内保留，停止检测、刷新页面和自动重连不会清除，手动断开、更换设备或重启服务后重置。
3. 开启检测后勾选「显示人员框」。绿色框标签中的百分比是人员检测分数，编号仅在当前帧内有效。模型直接分析裁剪后的图像，跨边界人员只按区域内可见部分判断，过窄的区域可能导致漏检。建议保留上半身和操作台，现场验证遮挡和跨边界情况。
4. 「实时预览」保留连续视频并叠加最近的框，移动时可能有延迟。「检测画面」使用推理时同一帧的完整 JPEG 展示标注，适合核对位置。仅在内存中缓存最新检测结果，停止检测或断流后不再显示旧框。隐藏人员框不会停止检测。

### 连续预览

仅适用于本机浏览器、直连设备通道 1 和默认地址 `rtsp://设备IP:554`。MediaMTX 1.22.1 复用设备账号，按需通过 TCP 拉取视频，使用本机动态 TCP 和 UDP 端口提供 WebRTC。视频不转码，不播放摄像头音频。SDK 仍负责抓图和对讲，连续播放会额外占用一路取流。其他通道使用 JPEG，以免展示错误通道。

- 推荐在已支持 H.265 接收的 Chrome 上验证。若显示 WHEP 错误或首帧超时，检查 RTSP 端口、账号、设备并发连接数、浏览器解码能力和码流是否含 B 帧。可在 Chrome 的 `chrome://webrtc-internals` 查看实际接收与解码统计。
- 协商失败或视频停滞时恢复 JPEG（最多约 5 帧/秒），自动重试间隔从 2 秒增加至 30 秒。选择「JPEG 兼容模式」可停止 WebRTC 重试。若仅显示连续预览不可用，核对通道及 media 目录完整性。
- 延迟测试可让摄像头拍摄毫秒计时器，用另一台设备同时拍下计时器和预览画面，比较读数。连续观察 30 分钟，记录多次延迟、帧率、灰屏与冻结情况。画面下方的 fps 无法直接反映延迟。

在终端按 Ctrl+C 停止服务。端口占用时，Linux 执行 `LAB_VISION_PORT=9090 sh start.sh`，Windows PowerShell 先执行 `$env:LAB_VISION_PORT=9090` 再执行 `.\start.cmd`。

## 现场语音试播

1. 连接摄像头，确认预览在线，提前告知现场人员。试播会使用现场设备的对讲扬声器。请勿在他人使用对讲时试播。
2. 预览下方选择「设备对讲」或「当前视频通道」。直连摄像头默认选设备对讲。经录像机接入时先确认通道号和扬声器所在位置，再选择当前视频通道。
3. 点击「向现场试播」。提示语为“请注意，请佩戴好手套后再进行实验操作。”仅手动触发，发送期间禁止重复提交。关闭页面不等于停止发送，断开设备可中止试播。
4. 现场确认首尾完整、音调正常、声音清晰且仅播放一次。后台的“语音已发送”仅说明 SDK 接收数据并成功结束对讲。再次试播，确认通道可以复用，预览持续更新。
5. 联调时记录设备型号、系统、对讲目标、听感和日志中的返回值。设备对讲失败时不会自动切换到其他扬声器或重放。

| 异常 | 对应日志与处理 |
| --- | --- |
| 打开对讲失败 | 查 SycVoiceTalkStart，核对对讲权限、通道号、设备支持情况和是否已被占用。 |
| 发送失败 | 查 SycVoiceTalkInputData，核对 PCM 参数。失败后仍会调用 SycVoiceTalkStop。 |
| 释放失败 | 查 SycVoiceTalkStop，断开后重连，确认原通道已释放。 |
| 已发送但现场无声 | 核对目标、扬声器接线和音量。若使用 Linux，另查 libQAudioSDK.so 提示。当前厂商 Linux 包未包含该库，需实测是否影响应用直接输入。 |
| 设备程序不支持试播 | 请完整解压 0.4.2 包，勿混用旧版设备进程或音频文件。 |

随包提示音为本地合成的中文 WAV。使用 FFmpeg 预转换为 8 kHz、16 位小端、单声道 PCM，运行时跳过 WAV 头，每 40 ms 发送 640 字节，最后一帧补静音。该参数参考厂商 Windows 示例，设备兼容性以实际播放为准。使用应用输入模式，不采集主机麦克风。

如需重新生成同一提示音的 WAV，在项目根目录执行以下命令，源文件时长须不超过 15 秒。更新后将文件复制到运行包的 device 目录。界面提示文字固定，修改文案需同步更新页面。

```sh
ffmpeg -i input.wav -ac 1 -ar 8000 -bitexact -c:a pcm_s16le device/gloves.wav
```

## 运行日志

默认同时输出到启动终端和主程序所在目录下的 `logs/lab-vision.log`。时间戳以 UTC 表示（末尾为 Z），北京时间加 8 小时。重启后追加写入。当前文件达到 10 MiB 时轮转，最多保留 5 个归档，`lab-vision.1.log` 最新。无法写入文件时终端会提示原因，服务继续运行。

| 环境变量 | 默认值 | 用法 |
| --- | --- | --- |
| LAB_VISION_LOG_LEVEL | info | error、warn、info、debug 或 off。临时排障使用 debug，修改后重启生效。 |
| LAB_VISION_LOG_DIR | 程序目录下的 logs | 可指定其他可写目录。多实例分别使用不同的目录。 |

在 Windows PowerShell 中进入解压目录，启用详细日志并启动服务。

```powershell
$env:LAB_VISION_LOG_LEVEL = "debug"
.\start.cmd
```

另开 PowerShell 窗口，在同一目录执行 `Get-Content .\logs\lab-vision.log -Tail 80 -Wait` 可查看最新日志。Linux 使用 `LAB_VISION_LOG_LEVEL=debug sh start.sh` 启动，另开终端执行 `tail -f logs/lab-vision.log`。

每次尝试连接都会生成一个 attempt 编号，重启后重新计数。先查找出错时间附近的 camera connection ended，再按同一编号回看设备进程启动、SDK 初始化、登录、取流、首帧及退出记录。elapsed_ms 为本次尝试累计毫秒数，delay_s 为重连等待秒数。debug 额外记录设备进程号、JPEG 大小和约每 30 秒一次的预览统计。

应用日志只收集允许的操作名称、诊断分类和数值，不转存厂商原始文本，不记录用户名、密码、完整 IP 或画面。厂商自行生成的日志由 SDK 单独管理，不受上述轮转设置控制。向他人提供日志前请检查本机目录名等信息。

## 连接异常诊断

先到「服务概览」确认版本为 0.4.2。主程序和 device 目录必须来自同一运行包。重试时可看预览下方的上次异常，以及终端中的 stage、code 和 reason。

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

Rust 启动 C++ 子进程，通过标准输入依次发送 IPv4、用户名、密码（各为一个长度字节及对应的 UTF-8 字节）、小端端口 u16 和从 0 起算的通道 u8。登录后，单字节 D 或 C 分别请求设备或通道对讲。标准输出使用小端 i32 前缀，正数表示后续 JPEG 的字节数，负数表示连接阶段、试播状态或错误。手动试播使用 POST /api/camera/talk，要求 X-Lab-Vision 请求头为 camera，JSON 请求体为字符串 "device" 或 "channel"。返回 202 表示已受理，409 表示离线或忙。GET /api/camera 的 talk 字段提供本次连接下的试播状态。预览 API 为 GET /api/camera/frame，响应头 X-Frame-Id 和 X-Received-Ms 标识帧编号和接收时间，暂无画面返回 204。

在 web 目录执行 `npx playwright install chromium` 和 `npx playwright test`，默认使用 cargo build 生成的调试程序。完整模拟测试须使用隔离目录，禁止用测试库覆盖真实 SDK。以下为 macOS 本机测试命令，从项目根目录执行。

```sh
cargo build --locked
mkdir -p target/mock/device
cp device/gloves.wav target/mock/device/
cp target/debug/lab-vision target/mock/
clang++ -std=c++17 -I "$SDK_ROOT/头文件" device/main.cpp -o target/mock/device/lab-vision-device
clang++ -std=c++17 -I "$SDK_ROOT/头文件" -dynamiclib device/fake_sdk.cpp -o target/mock/device/libnvssdk.so
cd web
LAB_FAKE_DIR=../target/mock/device LAB_BINARY=../target/mock/lab-vision npx playwright test --workers=1
```

真机验收需分别在两个系统上核对错误凭据、实际画面变化、拔网线后旧画面清除、恢复网络后重新出图，以及设备进程退出后的恢复情况。模拟测试无法代替真机验收。
