"""Install verified MediaMTX release assets next to the packaged service."""
from hashlib import sha256
from pathlib import Path
import argparse
import io
import shutil
import tarfile
import zipfile

VERSION = "v1.22.1"
DIGESTS = {
    "windows": "6e089bab90e6bc95ac1493665935c27c6f0c317df085785f14ed704c366b80a2",
    "linux": "654fefeaefacec7af6b439ab918cddef24189111a50a6df23ee29aa0c0c31d13",
}


def install(platform, archives, runtime):
    windows = platform == "windows"
    extension = "zip" if windows else "tar.gz"
    filename = f"mediamtx_{VERSION}_{platform}_amd64.{extension}"
    data = (archives / filename).read_bytes()
    if sha256(data).hexdigest() != DIGESTS[platform]:
        raise ValueError(f"Invalid SHA-256 for {filename}")
    folder = runtime / "media"
    folder.mkdir(parents=True, exist_ok=True)
    binary = "mediamtx.exe" if windows else "mediamtx"
    for name in (binary, "LICENSE"):
        if windows:
            with zipfile.ZipFile(io.BytesIO(data)) as archive:
                content = archive.read(name)
        else:
            with tarfile.open(fileobj=io.BytesIO(data)) as archive:
                content = archive.extractfile(name).read()
        (folder / name).write_bytes(content)
    (folder / binary).chmod(0o755)
    shutil.copyfile(Path(__file__).with_name("lab.yml"), folder / "lab.yml")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("platform", choices=DIGESTS)
    parser.add_argument("archives", type=Path, help=f"MediaMTX {VERSION} release directory")
    parser.add_argument("runtime", type=Path, help="LabVision runtime directory")
    args = parser.parse_args()
    install(args.platform, args.archives, args.runtime)
