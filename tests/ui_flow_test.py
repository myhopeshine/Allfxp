"""GPUI 交互验证 v2：每步重新定位窗口，防移动错位。单次调用完成。"""
import ctypes, subprocess, time
from ctypes import wintypes

EXE = r"B:\Documents\deepseek-harness\default-workspace\kontakt8-hang\tools\serum_org_rs\target\x86_64-pc-windows-gnu\release\serum-org-gui-gpui.exe"
OUT = r"C:\Users\sky\WorkBuddy\2026-11-20-21-01-02"

user32 = ctypes.WinDLL("user32", use_last_error=True)
WNDENUMPROC = ctypes.WINFUNCTYPE(ctypes.c_bool, wintypes.HWND, wintypes.LPARAM)

def enum_titles():
    out = []
    def cb(hwnd, _):
        if user32.IsWindowVisible(hwnd):
            n = ctypes.create_unicode_buffer(256)
            user32.GetWindowTextW(hwnd, n, 256)
            if n.value:
                out.append((hwnd, n.value))
        return True
    user32.EnumWindows(WNDENUMPROC(cb), 0)
    return out

def close_err_dialogs():
    for hwnd, title in enum_titles():
        if "Application Error" in title or "应用程序错误" in title:
            user32.PostMessageW(hwnd, 0x0010, 0, 0)

def find_window(title):
    for hwnd, t in enum_titles():
        if t == title:
            return hwnd
    return None

def get_rect(hwnd):
    r = wintypes.RECT()
    user32.GetWindowRect(hwnd, ctypes.byref(r))
    return (r.left, r.top, r.right, r.bottom)

def fresh():
    """每步重新测量窗口，防止窗口被挪动后点击错位"""
    close_err_dialogs()
    hwnd = find_window("Serum 音色整理")
    assert hwnd, "window lost!"
    rect = get_rect(hwnd)
    user32.SetForegroundWindow(hwnd)
    time.sleep(0.25)
    return hwnd, rect

def shot(name, rect):
    from PIL import ImageGrab
    img = ImageGrab.grab().crop(rect)
    img.save(OUT + "\\" + name)
    print("saved", name, "win rect", rect)

def click(rect, x, y, right=False):
    user32.SetCursorPos(int(x + rect[0]), int(y + rect[1]))
    time.sleep(0.18)
    down, up = (0x0008, 0x0010) if right else (0x0002, 0x0004)
    user32.mouse_event(down, 0, 0, 0, 0)
    time.sleep(0.06)
    user32.mouse_event(up, 0, 0, 0, 0)
    time.sleep(0.3)

close_err_dialogs()
p = subprocess.Popen([EXE], creationflags=0x00000008 | 0x00000200)
print("pid", p.pid)
time.sleep(3.0)

# ---- 1) 点 ⚙目录设置 → 截图面板
hwnd, rect = fresh()
shot("gpui2-main.png", rect)
click(rect, 445, 47)
time.sleep(0.6)
hwnd, rect = fresh()
shot("gpui2-settings.png", rect)

# ---- 2) 点面板外（左栏空白）→ 应自动关闭
click(rect, 140, 400)
time.sleep(0.5)
hwnd, rect = fresh()
shot("gpui2-closed.png", rect)

# ---- 3) 点 ▶扫描，等待完成（状态栏变绿「扫描完成」）
click(rect, 205, 47)
print("scanning ...")
for i in range(40):
    time.sleep(5)
    hwnd, rect = fresh()
    # 检查状态栏区域（y≈815-825）粗判完成
    from PIL import ImageGrab
    bar = ImageGrab.grab().crop((rect[0] + 5, rect[3] - 22, rect[0] + 500, rect[3] - 6))
    green = 0
    for px in bar.getdata():
        r, g, b = px[0], px[1], px[2]
        if g > r + 30 and g > 80:
            green += 1
    if i % 4 == 0:
        print("  t=%ds green_px=%d" % ((i + 1) * 5, green))
    if green > 400:
        print("scan finished at t=%ds" % ((i + 1) * 5))
        break
hwnd, rect = fresh()
shot("gpui2-scanned.png", rect)

# ---- 4) 右键表格第一行 → 右键菜单（回归 char boundary 闪退）
click(rect, 700, 205, right=True)
time.sleep(0.5)
hwnd, rect = fresh()
shot("gpui2-ctxmenu.png", rect)

# ---- 5) 点菜单外关闭菜单，双击行 → 打开包位置
click(rect, 900, 500)
time.sleep(0.3)
hwnd, rect = fresh()
click(rect, 700, 205)
time.sleep(0.25)
click(rect, 700, 205)
time.sleep(1.2)
hwnd, rect = fresh()
shot("gpui2-afterdbl.png", rect)

time.sleep(0.4)
subprocess.run(["taskkill", "/PID", str(p.pid), "/F"], capture_output=True)
close_err_dialogs()
print("DONE")
