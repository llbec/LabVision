"""Install local CPU inference assets from verified downloads into a runtime."""
import argparse
import hashlib
import io
from pathlib import Path
import shutil
import tarfile
import zipfile

MODEL = "7d8fd1717d9d5bbab6986cd134afb620649c7a394303d55b1e09fc00804cc5c1"
HANDS = "8a528567e5abfe3160de310746aef2183deda27e122beac33811c747ecb3e6f9"
POSE = "03d1f811198048b80f65b6ceeb6eb06f53fbcb818609c39539c9cae2f852966b"
RELEASES = {
    "windows": ("win-x64-1.22.0.zip", "174c616efc0271194488642a72f1a514e01487da4dfe84c49296d66e40ebe0da"),
    "linux": ("linux-x64-1.22.0.tgz", "8344d55f93d5bc5021ce342db50f62079daf39aaafb5d311a451846228be49b3"),
}


def verified(path, digest):
    data = path.read_bytes()
    if hashlib.sha256(data).hexdigest() != digest:
        raise ValueError(f"Invalid SHA-256 for {path}")
    return data


def install(platform, assets, runtime):
    name, digest = RELEASES[platform]
    data = verified(assets / ("onnxruntime-" + name), digest)
    weights = verified(assets / "yolo11n.onnx", MODEL)
    hands = verified(assets / "yoloe-hands-v1.onnx", HANDS)
    pose = verified(assets / "yolo11n-pose.onnx", POSE)
    dest = runtime / "ai"
    dest.mkdir(parents=True, exist_ok=True)
    (dest / "yoloe-hands-v1.onnx").write_bytes(hands)
    (dest / "yolo11n-pose.onnx").write_bytes(pose)
    (dest / "yolo11n.onnx").write_bytes(weights)
    shutil.copyfile(assets / "YOLO-LICENSE.txt", dest / "YOLO-LICENSE.txt")
    shutil.copyfile(Path(__file__).with_name("ASSETS.md"), dest / "ASSETS.md")
    files = {"LICENSE":"ORT-LICENSE.txt", "ThirdPartyNotices.txt":"ThirdPartyNotices.txt"}
    prefix = "onnxruntime-" + name[:-4] + "/"
    if platform == "windows":
        files.update({"lib/onnxruntime.dll":"onnxruntime.dll",
                      "lib/onnxruntime_providers_shared.dll":"onnxruntime_providers_shared.dll"})
        with zipfile.ZipFile(io.BytesIO(data)) as archive:
            for src, target in files.items():
                (dest / target).write_bytes(archive.read(prefix + src))
    else:
        files["lib/libonnxruntime.so.1.22.0"] = "libonnxruntime.so"
        with tarfile.open(fileobj=io.BytesIO(data)) as archive:
            for src, target in files.items():
                (dest / target).write_bytes(archive.extractfile(prefix + src).read())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("platform", choices=RELEASES)
    parser.add_argument("assets", type=Path)
    parser.add_argument("runtime", type=Path)
    args = parser.parse_args()
    install(args.platform, args.assets, args.runtime)
