"""Writes backdrop.txt: what Google's own runtime makes of the picture in the test of src/call/backdrop.rs.
Needs `pip install ai-edge-litert numpy`. Usage: backdrop.py <selfie_segmenter.tflite> > backdrop.txt"""
import sys
import numpy as np
from ai_edge_litert.interpreter import Interpreter

y, x = np.meshgrid(np.arange(256), np.arange(256), indexing="ij")
picture = np.stack([0.3 + y / 1024, 0.4 + x / 1024, 0.5 + y / 2048], axis=-1)
# A head with hair, eyes and a mouth on top of a body: enough for the model to see someone.
for (cx, cy, rx, ry), colour in [((128, 240, 88, 86), (0.2, 0.25, 0.5)), ((128, 150, 16, 26), (0.8, 0.6, 0.5)), ((128, 88, 40, 48), (0.25, 0.15, 0.1)), ((128, 100, 34, 42), (0.88, 0.68, 0.56)), ((115, 94, 4, 3), (0.1, 0.1, 0.1)), ((141, 94, 4, 3), (0.1, 0.1, 0.1)), ((128, 122, 11, 3), (0.7, 0.3, 0.3))]:
    picture[((x - cx) / rx) ** 2 + ((y - cy) / ry) ** 2 < 1] = colour
model = Interpreter(sys.argv[1], num_threads=1)
model.allocate_tensors()
model.set_tensor(model.get_input_details()[0]["index"], picture[None].astype(np.float32))
model.invoke()
mask = model.get_tensor(model.get_output_details()[0]["index"])[0, :, :, 0]
for row in mask[8::16]:
    print(" ".join(f"{v:.4f}" for v in row[8::16]))
