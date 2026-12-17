# Regenerates the pixel sprites of the zptah OS landing (src/assets/os/*.png) at 1x from the mascot generator
# (.local/mascot/pixels.py, git-ignored art source). The browser scales them up with nearest-neighbor.
#   python3 web/landing/tools/sprites.py /path/to/.local/mascot/pixels.py
# The sleeping pose of the source has no satchel; here it keeps its strap, tools and bag like every other pose.
import sys, os
src = open(sys.argv[1]).read()
src = src.replace("\n im.convert('RGB').resize((im.width*k,im.height*k),Image.Resampling.NEAREST).save('pixel/'+name+'.png')", "\n pass")
assert "save('pixel/" not in src
src = src.replace("for i in range(0 if sleep else 13):", "for i in range(13):")
src = src.replace(" if not sleep:part(tools);part(bag)", " part(tools);part(bag)")
g = {}
exec(src, g)
out = os.path.join(os.path.dirname(__file__), "..", "src", "assets", "os")
Image = g["Image"]
poses = ("idle", "wave", "step", "stride", "work", "sleep", "yay")
sheet = Image.new("RGBA", (64 * len(poses), 64), (0, 0, 0, 0))
for i, p in enumerate(poses):
    sheet.alpha_composite(g["hero"](p), (64 * i, 0))
sheet.save(os.path.join(out, "mono.png"), optimize=True)
crew = Image.new("RGBA", (32 * 5, 28), (0, 0, 0, 0))
for i in range(5):
    crew.alpha_composite(g["helper"](i), (32 * i, 0))
crew.save(os.path.join(out, "crew.png"), optimize=True)

# Desktop icons, 24x24 each, drawn with the same palette and outline.
K, C, S, D, P, R, H, W, B, N, L, T, U, Y, O, G, A = (g[k] for k in "K C S D P R H W B N L T U Y O G A".split())
box, part, stroke, shape = g["box"], g["part"], g["stroke"], g["shape"]
def icon(draw):
    g["im"] = Image.new("RGBA", (24, 24), (0, 0, 0, 0))
    part(draw)
    return g["im"]
def folder():
    box(2, 5, 10, 8, O); box(2, 7, 21, 19, Y); box(3, 8, 20, 8, W); box(2, 17, 21, 19, O)
def terminal():
    box(1, 4, 22, 19, K); box(1, 4, 22, 6, A); box(2, 7, 21, 18, K)
    stroke([(4, 10), (7, 12), (4, 14)], G, 1); box(9, 15, 14, 15, W)
def docs():
    box(5, 2, 18, 21, W); box(14, 2, 18, 6, A); box(7, 8, 16, 8, B); box(7, 11, 16, 11, B); box(7, 14, 16, 14, B); box(7, 17, 13, 17, B)
def trash():
    box(5, 6, 18, 21, L); box(3, 4, 20, 6, B); box(9, 2, 14, 4, B)
    for x in (8, 11, 14): box(x, 9, x + 1, 18, B)
def download():
    box(3, 15, 20, 20, B); box(4, 16, 19, 16, L); box(10, 2, 13, 11, Y); shape([(6, 10), (17, 10), (11, 15)], Y)
def changelog():
    box(4, 3, 19, 20, C); box(4, 3, 19, 5, O); box(6, 8, 7, 9, G); box(9, 8, 17, 8, D); box(6, 12, 7, 13, P); box(9, 12, 17, 12, D); box(6, 16, 7, 17, A); box(9, 16, 15, 16, D)
def product():
    box(3, 8, 20, 20, P); box(3, 8, 20, 10, H); box(10, 3, 13, 20, Y); box(5, 4, 9, 7, Y); box(14, 4, 18, 7, Y)
def chat():
    box(2, 3, 21, 16, W); shape([(6, 16), (11, 16), (6, 20)], W); box(6, 8, 8, 10, P); box(11, 8, 13, 10, T); box(16, 8, 18, 10, A)
def about():
    box(3, 3, 20, 20, T); box(10, 6, 13, 8, W); box(10, 10, 13, 17, W)
icons = [folder, terminal, docs, trash, download, changelog, product, chat, about]
strip = Image.new("RGBA", (24 * len(icons), 24), (0, 0, 0, 0))
for i, f in enumerate(icons):
    strip.alpha_composite(icon(f), (24 * i, 0))
strip.save(os.path.join(out, "icons.png"), optimize=True)
print("wrote", out)

# The desktop's dot grid (one dot per 10x10 tile) and the floor strip (dunes, ground line, road dashes), tileable in x.
dots = Image.new("RGBA", (10, 10), (0, 0, 0, 0))
dots.putpixel((5, 5), Image.new("RGBA", (1, 1), S).getpixel((0, 0)))
dots.save(os.path.join(out, "dots.png"), optimize=True)
g["im"] = Image.new("RGBA", (160, 44), (0, 0, 0, 0))
for x in range(0, 160, 4):
    y = 6 + min(10, abs(x - 40) // 4, abs(x - 128) // 3)
    box(x, y, x + 3, 43, S)
box(0, 30, 159, 31, D); box(0, 32, 159, 33, W)
for x in range(0, 160, 16): box(x, 38, x + 5, 38, D)
g["im"].save(os.path.join(out, "floor.png"), optimize=True)
