//! Windows 平台动作：打开目录 / 定位文件 / 剪贴板。
//!
//! 根治 0xC0000142 弹窗与 ShellExecute ACCESS_DENIED 的四级可靠链路：
//!  1) 独立 STA 线程调用 `SHParseDisplayName` + `SHOpenFolderAndSelectItems`（零子进程，支持文件高亮选中）；
//!  2) 独立 STA 线程调用 `IShellDispatch::Open`（CLSID_Shell COM 自动化，零子进程）；
//!  3) `ShellExecuteW`（先 NULL 默认 verb，再 "open"）；
//!  4) `CreateProcessW(explorer.exe)` 最终兜底：干净精简环境块（避免 >32KB 限制）、去掉误用的
//!     `CREATE_NO_WINDOW`、通过 `CREATE_SUSPENDED` + JobObject(`DIE_ON_UNHANDLED_EXCEPTION`) 从内核阻断硬错误弹窗。

use gpui_kit::{App, ClipboardItem};

static OPEN_LOG: std::sync::OnceLock<std::sync::Mutex<Vec<String>>> = std::sync::OnceLock::new();

fn openlog(s: &str) {
    let m = OPEN_LOG.get_or_init(|| std::sync::Mutex::new(Vec::new()));
    if let Ok(mut v) = m.lock() {
        v.push(format!("{}\n", s));
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                let p = dir.join("打开目录日志.txt");
                if let Ok(mut f) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(p)
                {
                    use std::io::Write;
                    let _ = f.write_all(s.as_bytes());
                    let _ = f.write_all(b"\r\n");
                }
            }
        }
    }
}

/// 进程级错误模式抑制（不在主线程抢先 CoInitializeEx，以免与 GPUI 的 OleInitialize 冲突）
pub fn init_win32() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        #[cfg(windows)]
        unsafe {
            // SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX | SEM_NOOPENFILEERRORBOX
            let _ = SetErrorMode(0x0001 | 0x0002 | 0x8000);
        }
    });
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn SetErrorMode(mode: u32) -> u32;
}

/// 规范化 Windows 路径（/ → \，去掉非超长路径的 \\?\ 前缀，清理多余末尾 \）
pub fn normalize_win_path(raw: &str) -> String {
    let mut s = raw.trim().replace('/', "\\");
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        s = format!(r"\\{}", rest);
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        if rest.len() < 248 {
            s = rest.to_string();
        }
    }
    while s.len() > 3 && s.ends_with('\\') {
        s.pop();
    }
    s
}

/// 复制文本到剪贴板
pub fn copy_text(cx: &mut App, text: &str) {
    cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
}

/// 打开一个文件夹（异步安全调用，内部在独立 STA 线程执行 Shell COM）
pub fn open_folder(dir: &str) -> Result<String, String> {
    init_win32();
    let target = normalize_win_path(dir);
    openlog(&format!("[open_folder] 目标 = {:?}", target));
    if target.is_empty() {
        openlog("  拒绝：路径为空");
        return Err("路径为空".to_string());
    }
    let p = std::path::Path::new(&target);
    if !p.exists() {
        openlog("  拒绝：路径不存在");
        return Err(format!("路径不存在：{}", target));
    }

    run_on_sta(move || open_target_chain(&target, false))
}

/// 打开文件所在文件夹并高亮选中该文件
pub fn open_containing(file: &str) -> Result<String, String> {
    init_win32();
    let target = normalize_win_path(file);
    openlog(&format!("[open_containing] 文件 = {:?}", target));
    if target.is_empty() {
        return Err("没有可定位的文件".to_string());
    }
    let p = std::path::Path::new(&target);
    if !p.exists() {
        // 如果文件不在，退回打开父目录
        if let Some(parent) = p.parent() {
            if parent.exists() {
                let dir = parent.to_string_lossy().to_string();
                return run_on_sta(move || open_target_chain(&dir, false));
            }
        }
        return Err(format!("路径不存在：{}", target));
    }

    run_on_sta(move || open_target_chain(&target, true))
}

#[cfg(windows)]
fn run_on_sta<F>(f: F) -> Result<String, String>
where
    F: FnOnce() -> Result<String, String> + Send + 'static,
{
    let handle = std::thread::Builder::new()
        .name("win-shell-open".into())
        .spawn(move || unsafe {
            #[link(name = "ole32")]
            extern "system" {
                fn CoInitializeEx(pv: *mut core::ffi::c_void, dw_co_init: u32) -> i32;
                fn CoUninitialize();
            }
            // COINIT_APARTMENTTHREADED (0x2)
            let hr = CoInitializeEx(core::ptr::null_mut(), 0x2);
            let res = f();
            if hr >= 0 {
                CoUninitialize();
            }
            res
        })
        .map_err(|e| format!("线程创建失败: {}", e))?;
    handle.join().unwrap_or_else(|_| Err("Shell 线程异常退出".into()))
}

#[cfg(not(windows))]
fn run_on_sta<F>(f: F) -> Result<String, String>
where
    F: FnOnce() -> Result<String, String>,
{
    f()
}

#[cfg(windows)]
fn open_target_chain(target: &str, select_file: bool) -> Result<String, String> {
    // 方式 1：SHParseDisplayName + SHOpenFolderAndSelectItems（零子进程，支持精确选中文件）
    match sh_open_no_spawn(target, select_file) {
        Ok(how) => {
            openlog(&format!("  方式1 SHOpenFolderAndSelectItems → 成功（{}）", how));
            return Ok(how);
        }
        Err(e) => openlog(&format!("  方式1 SHOpenFolderAndSelectItems → 失败 {}", e)),
    }

    // 如果是定位文件但方式 1 失败，后续方式均针对其所在文件夹打开
    let folder = if select_file {
        std::path::Path::new(target)
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|| target.to_string())
    } else {
        target.to_string()
    };

    // 方式 2：IShellDispatch::Open（CLSID_Shell COM，零子进程）
    match com_shell_dispatch_open(&folder) {
        Ok(how) => {
            openlog(&format!("  方式2 IShellDispatch::Open → 成功（{}）", how));
            return Ok(how);
        }
        Err(e) => openlog(&format!("  方式2 IShellDispatch::Open → 失败 {}", e)),
    }

    // 方式 3：ShellExecuteW（先 NULL 默认 verb，再 "open"）
    for verb in [None, Some("open")] {
        match shell_execute_w(&folder, verb) {
            Ok(how) => {
                openlog(&format!("  方式3 ShellExecuteW({:?}) → 成功（{}）", verb, how));
                return Ok("ShellExecuteW".to_string());
            }
            Err(e) => openlog(&format!("  方式3 ShellExecuteW({:?}) → 失败 {}", verb, e)),
        }
    }

    // 方式 4：CreateProcessW(explorer.exe) + JobObject + 精简环境块（彻底抑制 0xC0000142 硬弹窗）
    match spawn_explorer_guarded(target, select_file) {
        Ok(how) => {
            openlog(&format!("  方式4 CreateProcess(JobGuarded) → 成功（{}）", how));
            return Ok(how);
        }
        Err(e) => openlog(&format!("  方式4 CreateProcess(JobGuarded) → 失败 {}", e)),
    }

    Err(format!(
        "所有方式均未能打开：{}（详见 exe 同目录「打开目录日志.txt」）",
        target
    ))
}

#[cfg(not(windows))]
fn open_target_chain(_target: &str, _select_file: bool) -> Result<String, String> {
    Err("仅支持 Windows".to_string())
}

#[cfg(windows)]
fn wide(s: &str) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    std::ffi::OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// 方式 1：SHParseDisplayName + SHOpenFolderAndSelectItems（完全不 spawn explorer 子进程）
#[cfg(windows)]
fn sh_open_no_spawn(target: &str, select_file: bool) -> Result<String, String> {
    #[link(name = "shell32")]
    extern "system" {
        fn SHParseDisplayName(
            psz_name: *const u16,
            pbc: *mut core::ffi::c_void,
            ppidl: *mut *mut core::ffi::c_void,
            sfgao_in: u32,
            psfgao_out: *mut u32,
        ) -> i32;
        fn SHOpenFolderAndSelectItems(
            pidl_folder: *const core::ffi::c_void,
            cidl: u32,
            apidl: *const *const core::ffi::c_void,
            flags: u32,
        ) -> i32;
        fn ILFree(pidl: *mut core::ffi::c_void);
    }

    if select_file {
        let p = std::path::Path::new(target);
        let dir = p
            .parent()
            .ok_or_else(|| "无父目录".to_string())?
            .to_string_lossy()
            .to_string();
        let w_dir = wide(&dir);
        let w_file = wide(target);
        let mut dir_pidl: *mut core::ffi::c_void = core::ptr::null_mut();
        let mut file_pidl: *mut core::ffi::c_void = core::ptr::null_mut();
        let hr1 = unsafe {
            SHParseDisplayName(
                w_dir.as_ptr(),
                core::ptr::null_mut(),
                &mut dir_pidl,
                0,
                core::ptr::null_mut(),
            )
        };
        if hr1 < 0 || dir_pidl.is_null() {
            return Err(format!("SHParseDisplayName(dir) hr=0x{:08X}", hr1 as u32));
        }
        let hr2 = unsafe {
            SHParseDisplayName(
                w_file.as_ptr(),
                core::ptr::null_mut(),
                &mut file_pidl,
                0,
                core::ptr::null_mut(),
            )
        };
        if hr2 < 0 || file_pidl.is_null() {
            unsafe { ILFree(dir_pidl) };
            return Err(format!("SHParseDisplayName(file) hr=0x{:08X}", hr2 as u32));
        }
        let items = [file_pidl as *const core::ffi::c_void];
        let hr = unsafe { SHOpenFolderAndSelectItems(dir_pidl, 1, items.as_ptr(), 0) };
        unsafe {
            ILFree(file_pidl);
            ILFree(dir_pidl);
        }
        if hr >= 0 {
            Ok("SHOpenFolder+Select".to_string())
        } else {
            Err(format!("HRESULT=0x{:08X}", hr as u32))
        }
    } else {
        let w_dir = wide(target);
        let mut dir_pidl: *mut core::ffi::c_void = core::ptr::null_mut();
        let hr1 = unsafe {
            SHParseDisplayName(
                w_dir.as_ptr(),
                core::ptr::null_mut(),
                &mut dir_pidl,
                0,
                core::ptr::null_mut(),
            )
        };
        if hr1 < 0 || dir_pidl.is_null() {
            return Err(format!("SHParseDisplayName(dir) hr=0x{:08X}", hr1 as u32));
        }
        let hr = unsafe { SHOpenFolderAndSelectItems(dir_pidl, 0, core::ptr::null(), 0) };
        unsafe { ILFree(dir_pidl) };
        if hr >= 0 {
            Ok("SHOpenFolder".to_string())
        } else {
            Err(format!("HRESULT=0x{:08X}", hr as u32))
        }
    }
}

/// 方式 2：CLSID_Shell (13709620-C279-11CE-A49E-444553540000) -> IDispatch::Invoke("Open", dir)
#[cfg(windows)]
fn com_shell_dispatch_open(dir: &str) -> Result<String, String> {
    #[repr(C)]
    struct GUID {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    #[repr(C)]
    struct VARIANT {
        vt: u16,
        r1: u16,
        r2: u16,
        r3: u16,
        val: usize,
        pad: usize,
    }

    #[repr(C)]
    struct DISPPARAMS {
        rgvarg: *mut VARIANT,
        rgdispid_named_args: *mut i32,
        c_args: u32,
        c_named_args: u32,
    }

    #[repr(C)]
    struct IDispatchVtbl {
        query_interface: unsafe extern "system" fn(
            *mut core::ffi::c_void,
            *const GUID,
            *mut *mut core::ffi::c_void,
        ) -> i32,
        add_ref: unsafe extern "system" fn(*mut core::ffi::c_void) -> u32,
        release: unsafe extern "system" fn(*mut core::ffi::c_void) -> u32,
        get_type_info_count:
            unsafe extern "system" fn(*mut core::ffi::c_void, *mut u32) -> i32,
        get_type_info: unsafe extern "system" fn(
            *mut core::ffi::c_void,
            u32,
            u32,
            *mut *mut core::ffi::c_void,
        ) -> i32,
        get_ids_of_names: unsafe extern "system" fn(
            *mut core::ffi::c_void,
            *const GUID,
            *mut *const u16,
            u32,
            u32,
            *mut i32,
        ) -> i32,
        invoke: unsafe extern "system" fn(
            *mut core::ffi::c_void,
            i32,
            *const GUID,
            u32,
            u16,
            *mut DISPPARAMS,
            *mut VARIANT,
            *mut core::ffi::c_void,
            *mut u32,
        ) -> i32,
    }

    #[repr(C)]
    struct IDispatch {
        vtbl: *const IDispatchVtbl,
    }

    #[link(name = "ole32")]
    extern "system" {
        fn CoCreateInstance(
            rclsid: *const GUID,
            p_unk_outer: *mut core::ffi::c_void,
            dw_cls_context: u32,
            riid: *const GUID,
            ppv: *mut *mut core::ffi::c_void,
        ) -> i32;
    }

    #[link(name = "oleaut32")]
    extern "system" {
        fn SysAllocString(psz: *const u16) -> usize;
        fn SysFreeString(bstr: usize);
    }

    const CLSID_SHELL: GUID = GUID {
        data1: 0x1370_9620,
        data2: 0xC279,
        data3: 0x11CE,
        data4: [0xA4, 0x9E, 0x44, 0x45, 0x53, 0x54, 0x00, 0x00],
    };
    const IID_IDISPATCH: GUID = GUID {
        data1: 0x0002_0400,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };
    const GUID_NULL: GUID = GUID {
        data1: 0,
        data2: 0,
        data3: 0,
        data4: [0; 8],
    };
    const CLSCTX_INPROC_SERVER: u32 = 0x1;
    const CLSCTX_LOCAL_SERVER: u32 = 0x4;
    const DISPATCH_METHOD: u16 = 1;
    const VT_BSTR: u16 = 8;

    let mut disp_ptr: *mut core::ffi::c_void = core::ptr::null_mut();
    let hr = unsafe {
        CoCreateInstance(
            &CLSID_SHELL,
            core::ptr::null_mut(),
            CLSCTX_INPROC_SERVER | CLSCTX_LOCAL_SERVER,
            &IID_IDISPATCH,
            &mut disp_ptr,
        )
    };
    if hr < 0 || disp_ptr.is_null() {
        return Err(format!("CoCreateInstance(Shell) hr=0x{:08X}", hr as u32));
    }

    let disp = disp_ptr as *mut IDispatch;
    let vtbl = unsafe { &*(*disp).vtbl };
    let method_name = wide("Open");
    let mut name_ptr = method_name.as_ptr();
    let mut dispid: i32 = 0;
    let hr_id = unsafe {
        (vtbl.get_ids_of_names)(
            disp_ptr,
            &GUID_NULL,
            &mut name_ptr,
            1,
            0x0400, // LOCALE_USER_DEFAULT
            &mut dispid,
        )
    };
    if hr_id < 0 {
        unsafe { (vtbl.release)(disp_ptr) };
        return Err(format!("GetIDsOfNames(Open) hr=0x{:08X}", hr_id as u32));
    }

    let w_dir = wide(dir);
    let bstr = unsafe { SysAllocString(w_dir.as_ptr()) };
    let mut arg = VARIANT {
        vt: VT_BSTR,
        r1: 0,
        r2: 0,
        r3: 0,
        val: bstr,
        pad: 0,
    };
    let mut params = DISPPARAMS {
        rgvarg: &mut arg,
        rgdispid_named_args: core::ptr::null_mut(),
        c_args: 1,
        c_named_args: 0,
    };
    let hr_inv = unsafe {
        (vtbl.invoke)(
            disp_ptr,
            dispid,
            &GUID_NULL,
            0x0400,
            DISPATCH_METHOD,
            &mut params,
            core::ptr::null_mut(),
            core::ptr::null_mut(),
            core::ptr::null_mut(),
        )
    };
    unsafe {
        if bstr != 0 {
            SysFreeString(bstr);
        }
        (vtbl.release)(disp_ptr);
    }
    if hr_inv >= 0 {
        Ok("IShellDispatch::Open".to_string())
    } else {
        Err(format!("Invoke(Open) hr=0x{:08X}", hr_inv as u32))
    }
}

/// 方式 3：ShellExecuteW
#[cfg(windows)]
fn shell_execute_w(file: &str, verb: Option<&str>) -> Result<String, String> {
    #[link(name = "shell32")]
    extern "system" {
        fn ShellExecuteW(
            hwnd: isize,
            op: *const u16,
            file: *const u16,
            params: *const u16,
            dir: *const u16,
            show: i32,
        ) -> isize;
    }
    let op = verb.map(wide);
    let f = wide(file);
    let ret = unsafe {
        ShellExecuteW(
            0,
            op.as_ref().map(|v| v.as_ptr()).unwrap_or(core::ptr::null()),
            f.as_ptr(),
            core::ptr::null(),
            core::ptr::null(),
            1,
        )
    };
    if ret > 32 {
        Ok(format!("hInst={}", ret))
    } else {
        Err(format!("hInst={}", ret))
    }
}

/// 方式 4：CreateProcessW(explorer.exe) + 精简环境块 + JobObject 阻断 0xC0000142 弹窗
#[cfg(windows)]
fn spawn_explorer_guarded(target: &str, select_file: bool) -> Result<String, String> {
    #[repr(C)]
    struct STARTUPINFOW {
        cb: u32,
        lp_reserved: *mut u16,
        lp_desktop: *mut u16,
        lp_title: *mut u16,
        dw_x: u32,
        dw_y: u32,
        dw_x_size: u32,
        dw_y_size: u32,
        dw_x_count_chars: u32,
        dw_y_count_chars: u32,
        dw_fill_attribute: u32,
        dw_flags: u32,
        w_show_window: u16,
        cb_reserved2: u16,
        lp_reserved2: *mut u8,
        h_std_input: isize,
        h_std_output: isize,
        h_std_error: isize,
    }

    #[repr(C)]
    struct PROCESS_INFORMATION {
        h_process: isize,
        h_thread: isize,
        dw_process_id: u32,
        dw_thread_id: u32,
    }

    #[repr(C)]
    struct JOBOBJECT_BASIC_LIMIT_INFORMATION {
        per_process_user_time_limit: i64,
        per_job_user_time_limit: i64,
        limit_flags: u32,
        minimum_working_set_size: usize,
        maximum_working_set_size: usize,
        active_process_limit: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }

    #[repr(C)]
    struct IO_COUNTERS {
        read_operation_count: u64,
        write_operation_count: u64,
        other_operation_count: u64,
        read_transfer_count: u64,
        write_transfer_count: u64,
        other_transfer_count: u64,
    }

    #[repr(C)]
    struct JOBOBJECT_EXTENDED_LIMIT_INFORMATION {
        basic_limit_information: JOBOBJECT_BASIC_LIMIT_INFORMATION,
        io_info: IO_COUNTERS,
        process_memory_limit: usize,
        job_memory_limit: usize,
        peak_process_memory_used: usize,
        peak_job_memory_used: usize,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateProcessW(
            lp_application_name: *const u16,
            lp_command_line: *mut u16,
            lp_process_attributes: *const core::ffi::c_void,
            lp_thread_attributes: *const core::ffi::c_void,
            b_inherit_handles: i32,
            dw_creation_flags: u32,
            lp_environment: *const u16,
            lp_current_directory: *const u16,
            lp_startup_info: *const STARTUPINFOW,
            lp_process_information: *mut PROCESS_INFORMATION,
        ) -> i32;
        fn CreateJobObjectW(
            lp_job_attributes: *const core::ffi::c_void,
            lp_name: *const u16,
        ) -> isize;
        fn SetInformationJobObject(
            h_job: isize,
            job_object_information_class: u32,
            lp_job_object_information: *const core::ffi::c_void,
            cb_job_object_information_length: u32,
        ) -> i32;
        fn AssignProcessToJobObject(h_job: isize, h_process: isize) -> i32;
        fn ResumeThread(h_thread: isize) -> u32;
        fn WaitForSingleObject(h_handle: isize, dw_milliseconds: u32) -> u32;
        fn GetExitCodeProcess(h_process: isize, lp_exit_code: *mut u32) -> i32;
        fn CloseHandle(h_object: isize) -> i32;
        fn GetLastError() -> u32;
    }

    const CREATE_SUSPENDED: u32 = 0x0000_0004;
    const CREATE_UNICODE_ENVIRONMENT: u32 = 0x0000_0400;
    const JOB_OBJECT_EXTENDED_LIMIT_INFO: u32 = 9;
    const JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION: u32 = 0x0000_0400;

    let exe = format!(
        "{}\\explorer.exe",
        std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into())
    );
    let cmd = if select_file {
        format!("\"{}\" /select,\"{}\"", exe, target)
    } else {
        format!("\"{}\" \"{}\"", exe, target)
    };
    let mut cmd_w = wide(&cmd);
    let exe_w = wide(&exe);

    // 构造精简干净环境块（彻底避开 51KB 膨胀环境块）
    let mut env_w: Vec<u16> = Vec::with_capacity(512);
    for key in [
        "SystemRoot",
        "SystemDrive",
        "WINDIR",
        "COMSPEC",
        "TEMP",
        "TMP",
        "PATH",
        "USERPROFILE",
    ] {
        if let Ok(val) = std::env::var(key) {
            let line = format!("{}={}", key, val);
            env_w.extend(line.encode_utf16());
            env_w.push(0);
        }
    }
    env_w.push(0);

    let mut si: STARTUPINFOW = unsafe { std::mem::zeroed() };
    si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
    let mut pi: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };

    let ok = unsafe {
        CreateProcessW(
            exe_w.as_ptr(),
            cmd_w.as_mut_ptr(),
            core::ptr::null(),
            core::ptr::null(),
            0,
            CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT,
            env_w.as_ptr(),
            core::ptr::null(),
            &si,
            &mut pi,
        )
    };
    if ok == 0 {
        let e = unsafe { GetLastError() };
        return Err(format!("CreateProcessW err={}", e));
    }

    let job = unsafe { CreateJobObjectW(core::ptr::null(), core::ptr::null()) };
    if job != 0 {
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        info.basic_limit_information.limit_flags = JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
        unsafe {
            SetInformationJobObject(
                job,
                JOB_OBJECT_EXTENDED_LIMIT_INFO,
                &info as *const _ as *const core::ffi::c_void,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            AssignProcessToJobObject(job, pi.h_process);
        }
    }

    unsafe { ResumeThread(pi.h_thread) };
    let wait = unsafe { WaitForSingleObject(pi.h_process, 400) };
    let mut exit_code: u32 = 0;
    if wait == 0 {
        unsafe { GetExitCodeProcess(pi.h_process, &mut exit_code) };
    }
    unsafe {
        CloseHandle(pi.h_thread);
        CloseHandle(pi.h_process);
        if job != 0 {
            CloseHandle(job);
        }
    }
    if wait == 0 && exit_code == 0xC000_0142 {
        Err("退出码 0xC0000142（已由 JobObject 静默拦截）".to_string())
    } else {
        Ok("CreateProcess(JobGuarded)".to_string())
    }
}
