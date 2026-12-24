"""从截图精确测量工具栏按钮位置：找白色扫描药丸的 bbox，推算其他按钮。"""
from PIL import Image

img = Image.open(r"C:\Users\sky\WorkBuddy\2026-11-20-21-01-02\gpui2-main.png")
w, h = img.size
print("img", w, h)

# 扫描按钮 = 深色主题下近白药丸（l>0.9），在工具栏带 y=30..65 内
y0, y1 = 30, 66
cols = []
for x in range(0, 700):
    hit = 0
    for y in range(y0, y1):
        r, g, b = img.getpixel((x, y))[:3]
        if r > 225 and g > 225 and b > 225:
            hit += 1
    if hit > 12:
        cols.append(x)

# 白色列区间
if cols:
    runs = []
    s = cols[0]
    prev = cols[0]
    for c in cols[1:]:
        if c > prev + 3:
            runs.append((s, prev))
            s = c
        prev = c
    runs.append((s, prev))
    print("white pill x-runs:", runs)

# 也输出整行平均亮度，找按钮边缘（背景 0.039 vs 按钮底 0.149 的差异微小，改找文本块）
# 直接输出几个候选 x 中心的像素，供人工核对
for x in [160, 205, 250, 300, 377, 410, 445, 472]:
    px = img.getpixel((x, 47))[:3]
    print("x=%d y=47 rgb=%s" % (x, px))
