# 本地推理依赖

- [YOLO11n ONNX](https://huggingface.co/webnn/yolo11n/blob/9c5acfdd74aaff2d0f47c51b878506361039a51f/onnx/yolo11n.onnx) 使用 webnn 提供的 Ultralytics COCO 权重导出文件。模型元数据标注 AGPL-3.0，随包提供 [YOLO-LICENSE.txt](https://github.com/ultralytics/ultralytics/blob/main/LICENSE)。对外分发或部署前请确认适用许可。
- [YOLO11n-Pose ONNX](https://huggingface.co/mobilint/YOLO11n-pose/blob/b7515e6c4ff0d30d5b3893dd668df2b2570fb581/yolo11n-pose.onnx) 使用 mobilint 提供的导出文件。姿态输出为 56 通道，包含 17 个人体关键点。
- [ONNX Runtime 1.22.0](https://github.com/microsoft/onnxruntime/releases/tag/v1.22.0) 使用 CPU 版，随包提供 ORT-LICENSE.txt 和 ThirdPartyNotices.txt。

构建时将 yolo11n.onnx、yolo11n-pose.onnx、yoloe-hands-v1.onnx、YOLO-LICENSE.txt 及官方 onnxruntime-win-x64-1.22.0.zip 或 onnxruntime-linux-x64-1.22.0.tgz 放入下载目录。执行 `python3 ai/install.py windows 下载目录 运行包根目录`，Linux 将 windows 换为 linux。脚本校验权重和运行库压缩包 SHA-256。运行时无需 Python 或联网下载。

## YOLOE 手套对比模型

将 [YOLOE-11S](https://github.com/ultralytics/assets/releases/download/v8.3.0/yoloe-11s-seg.pt) 和 [MobileCLIP](https://github.com/ultralytics/assets/releases/download/v8.3.0/mobileclip_blt.ts) 放在导出工作目录。在 Python 3.11 环境安装 ultralytics 8.4.244、torch 2.7.1、torchvision 0.22.1、numpy 1.26.4、opencv-python 4.11.0.86、onnx 1.17.0、onnxruntime 1.22.0 和 [Ultralytics CLIP](https://github.com/ultralytics/CLIP)。在该目录运行 `python /项目路径/ai/export_yoloe.py`。脚本对照 PyTorch 和 ONNX Runtime 的输出。生成的专用图同时支持固定文本、两个运行时视觉特征和中心手部区域编码。普通分割模型导出文件不能直接替换。

本次构建的 SHA-256 如下。重新导出后需核验差异，再更新安装脚本的摘要。

- yoloe-11s-seg.pt  `8e439445c87338b79d9ce21dec109f4621e26df67e94d26ea1a98c1e64dce3e3`
- mobileclip_blt.ts  `a67804d1b0f07b8b9a20c1761ec0847f34660f5fa338ec70e8f3fce68ed95e54`
- yoloe-hands-v1.onnx  `8a528567e5abfe3160de310746aef2183deda27e122beac33811c747ecb3e6f9`
