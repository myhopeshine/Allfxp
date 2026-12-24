import ctypes, subprocess, sys, os

def direct():
    shell32 = ctypes.WinDLL("shell32", use_last_error=True)
    SEW = shell32.ShellExecuteW
    SEW.restype = ctypes.c_void_p
    h = SEW(None, "open", "E:\\Sample Pack", None, None, 1)
    print("direct:", h, "err", ctypes.get_last_error())

def child(flags, tag):
    code = (
        "import ctypes,sys;"
        "s=ctypes.WinDLL('shell32',use_last_error=True);"
        "f=s.ShellExecuteW; f.restype=ctypes.c_void_p;"
        "h=f(None,'open','E:\\\\Sample Pack',None,None,1);"
        "sys.stdout.write('%s'%h)"
    )
    p = subprocess.run([sys.executable, "-c", code], creationflags=flags, capture_output=True, text=True)
    print(tag, "stdout=", p.stdout, "err=", p.returncode)

direct()
child(0x08000000, "CREATE_NO_WINDOW")
child(0x00000008, "DETACHED_PROCESS")

# 也测 explorer 中转和默认动词
shell32 = ctypes.WinDLL("shell32", use_last_error=True)
SEW = shell32.ShellExecuteW
SEW.restype = ctypes.c_void_p
print("verb=None ->", SEW(None, None, "E:\\Sample Pack", None, None, 1))
print("verb=explore ->", SEW(None, "explore", "E:\\Sample Pack", None, None, 1))
print("explorer ->", SEW(None, None, "C:\\Windows\\explorer.exe", "E:\\Sample Pack", None, 1))
