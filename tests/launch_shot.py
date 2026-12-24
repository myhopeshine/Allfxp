"""GPUI 界面实测：启动 / 定位窗口 / 截图 / 合成点击。phase 参数分步执行。"""
import ctypes, subprocess, sys, time
from ctypes import wintypes

EXE = r"B:\Documents\deepseek-harness\default-workspace\kontakt8-hang\tools\serum_org_rs\target\x86_64-pc-windows-gnu\release\serum-org-gui-gpui.exe"
OUT = r"C:\Users\sky\WorkBuddy\2026-11-20-21-01-02"

user32 = ctypes.WinDLL("user32", use_last_error=True)

def find_window(title):
    result = []
    WNDENUMPROC = ctypes.WINFUNCTYPE(ctypes.c_bool, wintypes.HWND, wintypes.LPARAM)
    def cb(hwnd, _):
        n = ctypes.create_unicode_buffer(256)
        user32.GetWindowTextW(hwnd, n, 256)
        if n.value == title and user32.IsWindowVisible(hwnd):
            result.append(hwnd)
        return True
    user32.EnumWindows(WNDENUMPROC(cb), 0)
    return result[0] if result else None

def get_rect(hwnd):
    r = wintypes.RECT()
    user32.GetWindowRect(hwnd, ctypes.byref(r))
    return r.left, r.top, r.right, r.bottom

def count_console_windows():
    """统计可见的控制台窗口（黑框检测）"""
    n = [0]
    WNDENUMPROC = ctypes.WINFUNCTYPE(ctypes.c_bool, wintypes.HWND, wintypes.LPARAM)
    cls = ctypes.create_unicode_buffer(256)
    def cb(hwnd, _):
        if user32.IsWindowVisible(hwnd):
            user32.GetClassNameW(hwnd, cls, 256)
            if cls.value in ("ConsoleWindowClass", "CASCADIA_HOSTING_WINDOW_CLASS"):
                n[0] += 1
        return True
    user32.EnumWindows(WNDENUMPROC(cb), 0)
    return n[0]

def shot(name, rect=None):
    from PIL import ImageGrab
    img = ImageGrab.grab()
    if rect:
        img = img.crop(rect)
    p = OUT + "\\" + name
    img.save(p)
    print("saved", p, img.size)

def click(x, y, right=False):
    user32.SetCursorPos(int(x), int(y))
    time.sleep(0.15)
    down, up = (0x0008, 0x0010) if right else (0x0002, 0x0004)
    user32.mouse_event(down, 0, 0, 0, 0)
    time.sleep(0.06)
    user32.mouse_event(up, 0, 0, 0, 0)
    time.sleep(0.25)

def bring_front(hwnd):
    user32.SetForegroundWindow(hwnd)
    time.sleep(0.3)

phase = sys.argv[1] if len(sys.argv) > 1 else "launch"

if phase == "launch":
    n0 = count_console_windows()
    p = subprocess.Popen([EXE], creationflags=0x00000008 | 0x00000200)
    print("pid", p.pid)
    time.sleep(3.5)
    hwnd = find_window("Serum 音色整理")
    if not hwnd:
        print("WINDOW NOT FOUND")
        sys.exit(1)
    rect = get_rect(hwnd)
    print("rect", rect)
    n1 = count_console_windows()
    print("console windows before=%d after=%d" % (n0, n1))
    bring_front(hwnd)
    time.sleep(0.4)
    shot("gpui-fix-main.png", rect)
    with open(OUT + "\\gpui-fix-rect.txt", "w") as f:
        f.write("%d %d %d %d %d" % (p.pid, *rect))

elif phase in ("click", "rclick", "shot", "shotname"):
    with open(OUT + "\\gpui-fix-rect.txt") as f:
        pid, l, t, r, b = map(int, f.read().split())
    rect = (l, t, r, b)
    hwnd = find_window("Serum 音色整理")
    if not hwnd:
        print("WINDOW NOT FOUND")
        sys.exit(1)
    bring_front(hwnd)
    x, y = float(sys.argv[2]) + l, float(sys.argv[3]) + t
    if phase == "click":
        click(x, y)
    elif phase == "rclick":
        click(x, y, right=True)
    name = sys.argv[4] if len(sys.argv) > 4 else "gpui-fix-step.png"
    time.sleep(0.5)
    shot(name, rect)

elif phase == "kill":
    with open(OUT + "\\gpui-fix-rect.txt") as f:
        pid = int(f.read().split()[0])
    subprocess.run(["taskkill", "/PID", str(pid), "/F"], capture_output=True)
    print("killed", pid)
