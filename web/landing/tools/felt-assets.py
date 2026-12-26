# Regenerates src/assets/v3 from the felt delivery set (.local/mascot/felt, not in the repo):
#   python3 web/landing/tools/felt-assets.py /path/to/felt
# Cleans the cut-out edges first: the generator left a faint haze and specks of low alpha around every plush, which show
# as grey dots on a light page. Alpha below 28 is dropped, small islands are removed with a morphological opening,
# the rim is eased in, and color under fully clear pixels is zeroed so WebP cannot bleed it back.
import sys
from pathlib import Path
import numpy as np
from PIL import Image, ImageFilter

SRC = Path(sys.argv[1])
OUT = Path(__file__).resolve().parent.parent / 'src' / 'assets' / 'v3'


def clean(im):
    im = im.convert('RGBA')
    a = np.asarray(im.getchannel('A')).astype(np.float32)
    solid = Image.fromarray(((a > 28) * 255).astype(np.uint8))
    opened = solid.filter(ImageFilter.MinFilter(5)).filter(ImageFilter.MaxFilter(7))
    keep = np.asarray(opened).astype(np.float32) / 255
    alpha = np.clip((a - 28) / (110 - 28), 0, 1) * 255
    alpha = np.where(a >= 110, a, alpha) * keep
    px = np.asarray(im).copy()
    px[..., 3] = alpha.astype(np.uint8)
    px[alpha == 0] = 0
    out = Image.fromarray(px, 'RGBA')
    return out.crop(out.getchannel('A').getbbox())


def save(im, name, w, q=80):
    h = round(im.height * w / im.width)
    im.resize((w, h), Image.LANCZOS).save(OUT / f'{name}.webp', 'WEBP', quality=q, method=6, exact=False)


for p in ['idle', 'wave', 'celebrate', 'sleeping', 'thinking', 'working-laptop', 'coffee']:
    save(clean(Image.open(SRC / f'hero-plush-{p}.png')), f'hero-{p}', 360)
for c in ['blue', 'green', 'purple', 'teal', 'yellow']:
    save(clean(Image.open(SRC / f'crew-plush-{c}.png')), f'crew-{c}', 240)
    # Extra poses for the desktop floor only (shown at about 72 CSS px), so they stay small.
    for p in ['wave', 'sleep']:
        save(clean(Image.open(SRC / f'crew-plush-{c}-{p}.png')), f'crew-{c}-{p}', 180, 76)
for f in ['browser-automation', 'open-source-self-host', 'parallel-agents', 'phone-approvals', 'worktree-sandbox']:
    save(clean(Image.open(SRC / f'feature-{f}.png')), f'feat-{f}', 720, 78)
for f in ['browser', 'phone', 'changelog', 'docs', 'download', 'projects', 'sessions', 'terminal', 'trash']:
    clean(Image.open(SRC / f'icon-{f}.png')).resize((128, 128), Image.LANCZOS).save(OUT / f'icon-{f}.webp', 'WEBP', quality=82, method=6)
print('ok')
