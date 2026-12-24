"""设置面板 + 点外部关闭 验证（修正按钮坐标 x=377）。"""
import ctypes, subprocess, time
from ctypes import wintypes

OUT = r"C:\Users\sky\WorkBuddy\2026-11-20-21-01-02"
EXE = r"B:\Documents\deepseek-harness\default-workspace\kontakt8-hang\tools\serum_org_rs\target\x86_64-pc-windows-gnu\release\serum-org-gui-gpui.exe"
user32 = ctypes.WinDLL("user32", use_last_error=True)
WNDENUMPROC = ctypes.WINFUNCTYPE(ctypes.c_bool, wintypes.HWND, wintypes.LPARAM)

def find(title="Serum 音色整理"):
    res = []
    def cb(hwnd, _):
        if user32.IsWindowVisible(hwnd):
            n = ctypes.create_unicode_buffer(256)
            user32.GetWindowTextW(hwnd, n, 256)
            if n.value == title:
                res.append(hwnd)
        return True
    user32.EnumWindows(WNDENUMPROC(cb), 0)
    return res[0] if res else None

def rect_of(hwnd):
    r = wintypes.RECT()
    user32.GetWindowRect(hwnd, ctypes.byref(r))
    return (r.left, r.top, r.right, r.bottom)

def shot(name, rect):
    from PIL import ImageGrab
    ImageGrab.grab().crop(rect).save(OUT + "\\" + name)
    print("saved", name)

def click(rect, x, y):
    user32.SetCursorPos(x + rect[0], y + rect[1])
    time.sleep(0.15)
    user32.mouse_event(0x0002, 0, 0, 0, 0)
    time.sleep(0.05)
    user32.mouse_event(0x0004, 0, 0, 0, 0)
    time.sleep(0.3)

p = subprocess.Popen([EXE], creationflags=0x08 | 0x200)
time.sleep(3)
hwnd = find()
rect = rect_of(hwnd)
user32.SetForegroundWindow(hwnd)
time.sleep(0.3)
click(rect, 545, 47)          # ⚙ 目录设置
time.sleep(0.6)
rect = rect_of(find())
shot("gpui3-settings.png", rect)
click(rect, 140, 400)         # 点面板外（左栏空白）
time.sleep(0.5)
rect = rect_of(find())
shot("gpui3-afterclose.png", rect)
subprocess.run(["taskkill", "/PID", str(p.pid), "/F"], capture_output=True)
print("DONE")
