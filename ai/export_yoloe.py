"""Export the LabVision two-text / two-visual YOLOE comparison graph. Build time only."""
import hashlib
from pathlib import Path

import numpy as np
import onnx
import onnxruntime as ort
import torch
from ultralytics import YOLOE

SIZE = 320
CLASSES = ["hand wearing a protective glove", "bare human hand"]
OUTPUT = Path("yoloe-hands-v1.onnx")


class Compare(torch.nn.Module):
    """Share the backbone between detection and encoding the central hand rectangle."""

    def __init__(self, model):
        super().__init__()
        self.net = model.model
        self.save = model.save
        self.register_buffer("text", model.get_text_pe(CLASSES).clone())
        head = self.net[-1]
        head.export, head.format = True, "onnx"
        # Rust expands each Pose crop by 50% on each side. Mask only the central crop.
        side = SIZE // 8
        mask = torch.zeros(1, 1, side, side)
        mask[:, :, side // 4:3 * side // 4, side // 4:3 * side // 4] = 1
        self.register_buffer("mask", mask)

    def forward(self, image, visual):
        x, saved = image, []
        for layer in self.net:
            if layer.f != -1:
                x = saved[layer.f] if isinstance(layer.f, int) else [
                    x if i == -1 else saved[i] for i in layer.f
                ]
            if layer is self.net[-1]:
                embedding = layer.get_vpe(x, self.mask)
                pred, _ = layer([*x, torch.cat((self.text, visual), dim=1)])
                return pred[:, :8], embedding
            x = layer(x)
            saved.append(x if layer.i in self.save else None)


def main():
    torch.manual_seed(42)
    torch.set_num_threads(3)
    model = YOLOE("yoloe-11s-seg.pt").model.float().eval()
    net = Compare(model).eval()
    image = torch.rand(1, 3, SIZE, SIZE)
    visual = torch.nn.functional.normalize(torch.rand(1, 2, 512), dim=2)
    with torch.no_grad():
        net(image, visual)
        torch.onnx.export(net, (image, visual), OUTPUT, opset_version=17,
                          input_names=["image", "visual"], output_names=["boxes", "embedding"],
                          dynamo=False)
        onnx.checker.check_model(str(OUTPUT))
        session = ort.InferenceSession(str(OUTPUT), providers=["CPUExecutionProvider"])
        for refs in (visual, torch.zeros_like(visual)):
            expected = net(image, refs)
            outputs = session.run(None, {"image": image.numpy(), "visual": refs.numpy()})
            for a, b in zip(outputs, expected):
                np.testing.assert_allclose(a, b.numpy(), rtol=1e-3, atol=0.001)
        print([o.shape for o in outputs], hashlib.sha256(OUTPUT.read_bytes()).hexdigest())


if __name__ == "__main__":
    main()
