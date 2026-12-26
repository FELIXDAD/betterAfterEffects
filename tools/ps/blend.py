"""Generate and read small untagged PSD and floating-point TIFF inputs for the blend experiment."""
import sys
from pathlib import Path

import numpy as np
import tifffile
from psd_tools.constants import ColorMode
from psd_tools.psd import PSD
from psd_tools.psd.header import FileHeader

from pixels import pixels, save

FORMATS = [("rgb",8), ("rgb",16), ("rgb",32), ("cmyk",8), ("lab",8)]
SAMPLES = 17


def ramps(mode, depth, top):
    y, x = np.indices((2*SAMPLES, 2*SAMPLES))
    step, band = (y, x) if top else (x, y)
    t = (step % SAMPLES) / (SAMPLES - 1)
    gray = band < SAMPLES
    z = np.zeros_like(t)
    if mode == "lab":
        a = (60 if top else -60) * (1 - 2*t)
        b = (-36 if top else 48) + z
        channels = [t, (128+np.where(gray, z, a))/255, (128+np.where(gray, z, b))/255]
    elif mode == "cmyk":
        # PSD stores inverted CMYK. t is brightness for the K-only ramp.
        colors = [1-t,t,.25+.5*t,.875+z] if top else [t,.75-.5*t,1-t,.75+z]
        channels = [np.where(gray, k, color) for k, color in zip([1+z,1+z,1+z,t],colors)]
    else:
        colors = [1-t,.25+.75*t,.75*t] if top else [t,.75-.5*t,1-t]
        channels = [np.where(gray, t, color) for color in colors]
    plane = np.array(channels)
    if depth == 32:
        return plane.astype(">f4")
    return np.rint(plane*((1<<depth)-1)).astype("u1" if depth == 8 else ">u2")


def generate(folder):
    for mode, depth in FORMATS:
        for top, layer in enumerate(["base","top"]):
            a = ramps(mode,depth,top)
            if depth == 32:
                tifffile.imwrite(folder / f"{mode}{depth}-{layer}.tif", a.transpose(1,2,0).astype("<f4"),
                                 photometric="rgb", resolution=(72,72), metadata=None)
                continue
            header = FileHeader(channels=len(a),height=a.shape[1],width=a.shape[2],
                                depth=depth,color_mode=ColorMode[mode.upper()])
            psd = PSD(header=header)
            psd.image_data.set_data([plane.tobytes() for plane in a], header)
            with (folder / f"{mode}{depth}-{layer}.psd").open("xb") as f:
                psd.write(f)


if __name__ == "__main__":
    generate(Path(sys.argv[1]))
