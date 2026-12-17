# 本地人员检测依赖

- [YOLO11n ONNX](https://huggingface.co/webnn/yolo11n/blob/9c5acfdd74aaff2d0f47c51b878506361039a51f/onnx/yolo11n.onnx) 使用 webnn 提供的 Ultralytics COCO 权重导出文件。模型元数据标注 AGPL-3.0，随包提供 [YOLO-LICENSE.txt](https://github.com/ultralytics/ultralytics/blob/main/LICENSE)。对外分发或部署前请确认适用许可。
- [YOLO11n-Pose ONNX](https://huggingface.co/mobilint/YOLO11n-pose/blob/b7515e6c4ff0d30d5b3893dd668df2b2570fb581/yolo11n-pose.onnx) 使用 mobilint 提供的导出文件。姿态输出为 56 通道，包含 17 个人体关键点。
- [ONNX Runtime 1.22.0](https://github.com/microsoft/onnxruntime/releases/tag/v1.22.0) 使用 CPU 版，随包提供 ORT-LICENSE.txt 和 ThirdPartyNotices.txt。

构建时将 yolo11n.onnx、yolo11n-pose.onnx、YOLO-LICENSE.txt 及官方 onnxruntime-win-x64-1.22.0.zip 或 onnxruntime-linux-x64-1.22.0.tgz 放入下载目录。执行 `python3 ai/install.py windows 下载目录 运行包根目录`，Linux 将 windows 换为 linux。脚本校验权重和运行库压缩包 SHA-256。运行时无需 Python 或联网下载。
