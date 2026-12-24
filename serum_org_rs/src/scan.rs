//! 目录遍历与类型判定（含 Windows FindFirstFileExW 零额外 stat 遍历、目录级分类缓存与盘型自适应并发）

use rayon::prelude::*;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use crate::brand;
use crate::cache::{CachedEntry, ScanCache};
use crate::classify;
use crate::types::{Kind, Rec};

/// Windows 长路径前缀
pub fn lp(p: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let s = p.to_string_lossy();
        if s.len() > 240 && !s.starts_with(r"\\?\") {
            return PathBuf::from(format!(r"\\?\{}", s));
        }
    }
    p.to_path_buf()
}

pub fn is_preset_ext(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    l.ends_with(".fxp") || l.ends_with(".fxb") || l.ends_with(".serumpreset")
}

/// macOS 资源分支 / 系统垃圾文件，不是真预设
fn is_junk(name: &str) -> bool {
    name.starts_with("._")
        || name.starts_with('.')
        || name.eq_ignore_ascii_case("Thumbs.db")
        || name.eq_ignore_ascii_case("desktop.ini")
}

fn rel_dirs(root: &Path, parent: &Path) -> Vec<String> {
    let rel = parent.strip_prefix(root).unwrap_or(parent);
    rel.components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().to_string()),
            _ => None,
        })
        .collect()
}

/// 只读前 32 字节判断归属，不解压
pub fn detect_kind(path: &Path) -> Kind {
    let mut buf = [0u8; 32];
    let n = match File::open(lp(path)).and_then(|mut f| f.read(&mut buf)) {
        Ok(n) => n,
        Err(_) => return Kind::Other,
    };
    if n >= 9 && &buf[..9] == b"XferJson\x00" {
        return Kind::Serum2;
    }
    if n >= 20 && &buf[0..4] == b"CcnK" {
        let tag = &buf[8..12];
        if matches!(tag, b"FPCh" | b"FBCh" | b"FxCk" | b"FxBk") {
            return match &buf[16..20] {
                b"XfsX" => Kind::Serum1,
                b"syl1" => Kind::Sylenth1,
                _ => Kind::Other,
            };
        }
    }
    Kind::Other
}

/// 扫描收集到的文件元数据
#[derive(Clone)]
pub struct ScannedFile {
    pub path: PathBuf,
    pub path_str: String,
    pub size: u64,
    pub mtime: u64,
}

#[cfg(windows)]
mod win_walk {
    use super::*;
    use std::collections::VecDeque;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::sync::{Arc, Mutex};

    const INVALID_HANDLE_VALUE: isize = -1;
    const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    const FIND_EX_INFO_BASIC: u32 = 1;
    const FIND_EX_SEARCH_NAME_MATCH: u32 = 0;
    const FIND_FIRST_EX_LARGE_FETCH: u32 = 2;

    #[repr(C)]
    struct FILETIME {
        dw_low_date_time: u32,
        dw_high_date_time: u32,
    }

    #[repr(C)]
    struct WIN32_FIND_DATAW {
        dw_file_attributes: u32,
        ft_creation_time: FILETIME,
        ft_last_access_time: FILETIME,
        ft_last_write_time: FILETIME,
        n_file_size_high: u32,
        n_file_size_low: u32,
        dw_reserved0: u32,
        dw_reserved1: u32,
        c_file_name: [u16; 260],
        c_alternate_file_name: [u16; 14],
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn FindFirstFileExW(
            lp_file_name: *const u16,
            f_info_level_id: u32,
            lp_find_file_data: *mut WIN32_FIND_DATAW,
            f_search_op: u32,
            lp_search_filter: *const core::ffi::c_void,
            dw_additional_flags: u32,
        ) -> isize;
        fn FindNextFileW(h_find_file: isize, lp_find_file_data: *mut WIN32_FIND_DATAW) -> i32;
        fn FindClose(h_find_file: isize) -> i32;
        fn CreateFileW(
            lp_file_name: *const u16,
            dw_desired_access: u32,
            dw_share_mode: u32,
            lp_security_attributes: *const core::ffi::c_void,
            dw_creation_disposition: u32,
            dw_flags_and_attributes: u32,
            h_template_file: isize,
        ) -> isize;
        fn DeviceIoControl(
            h_device: isize,
            dw_io_control_code: u32,
            lp_in_buffer: *const core::ffi::c_void,
            n_in_buffer_size: u32,
            lp_out_buffer: *mut core::ffi::c_void,
            n_out_buffer_size: u32,
            lp_bytes_returned: *mut u32,
            lp_overlapped: *const core::ffi::c_void,
        ) -> i32;
        fn CloseHandle(h_object: isize) -> i32;
    }

    /// 检测盘符是否为机械硬盘（有寻道惩罚）
    pub fn is_rotational_drive(root: &Path) -> bool {
        let s = root.to_string_lossy();
        let bytes = s.as_bytes();
        if bytes.len() < 2 || bytes[1] != b':' {
            return false;
        }
        let vol = format!(r"\\.\{}:", bytes[0] as char);
        let wide: Vec<u16> = vol.encode_utf16().chain(std::iter::once(0)).collect();
        let h = unsafe {
            CreateFileW(
                wide.as_ptr(),
                0,
                0x1 | 0x2, // FILE_SHARE_READ | FILE_SHARE_WRITE
                core::ptr::null(),
                3, // OPEN_EXISTING
                0,
                0,
            )
        };
        if h == INVALID_HANDLE_VALUE {
            return false;
        }
        #[repr(C)]
        struct StoragePropertyQuery {
            property_id: u32,
            query_type: u32,
            additional_parameters: [u8; 1],
        }
        #[repr(C)]
        struct DeviceSeekPenaltyDescriptor {
            version: u32,
            size: u32,
            incurs_seek_penalty: u8,
        }
        const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;
        let query = StoragePropertyQuery {
            property_id: 7, // StorageDeviceSeekPenaltyProperty
            query_type: 0,  // PropertyStandardQuery
            additional_parameters: [0],
        };
        let mut desc = DeviceSeekPenaltyDescriptor {
            version: 0,
            size: 0,
            incurs_seek_penalty: 0,
        };
        let mut ret: u32 = 0;
        let ok = unsafe {
            DeviceIoControl(
                h,
                IOCTL_STORAGE_QUERY_PROPERTY,
                &query as *const _ as *const core::ffi::c_void,
                std::mem::size_of::<StoragePropertyQuery>() as u32,
                &mut desc as *mut _ as *mut core::ffi::c_void,
                std::mem::size_of::<DeviceSeekPenaltyDescriptor>() as u32,
                &mut ret,
                core::ptr::null(),
            )
        };
        unsafe { CloseHandle(h) };
        ok != 0 && desc.incurs_seek_penalty != 0
    }

    fn wide_pattern(dir: &Path) -> Vec<u16> {
        let mut s = dir.as_os_str().to_os_string();
        let raw = s.to_string_lossy();
        if !raw.ends_with('\\') && !raw.ends_with('/') {
            s.push("\\");
        }
        s.push("*");
        let raw2 = s.to_string_lossy();
        if raw2.len() > 240 && !raw2.starts_with(r"\\?\") {
            let prefixed = format!(r"\\?\{}", raw2);
            return prefixed.encode_utf16().chain(std::iter::once(0)).collect();
        }
        s.encode_wide().chain(std::iter::once(0)).collect()
    }

    /// Windows 高速目录遍历：FindExInfoBasic + LARGE_FETCH，直接拿 size/mtime，零额外 stat
    pub fn collect_entries(
        root: &Path,
        walk_threads: usize,
        mut on_found: impl FnMut(usize),
    ) -> Vec<ScannedFile> {
        let queue = Arc::new(Mutex::new(VecDeque::from([root.to_path_buf()])));
        let out: Arc<Mutex<Vec<ScannedFile>>> = Arc::new(Mutex::new(Vec::with_capacity(8192)));
        let found_count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let active = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let done_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let n_workers = walk_threads.clamp(1, 16);

        std::thread::scope(|s| {
            for _ in 0..n_workers {
                let q = Arc::clone(&queue);
                let out = Arc::clone(&out);
                let cnt = Arc::clone(&found_count);
                let act = Arc::clone(&active);
                s.spawn(move || {
                    let mut local_files: Vec<ScannedFile> = Vec::with_capacity(256);
                    let mut local_dirs: Vec<PathBuf> = Vec::with_capacity(32);
                    loop {
                        let dir = {
                            let mut g = q.lock().unwrap();
                            match g.pop_front() {
                                Some(d) => {
                                    act.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
                                    d
                                }
                                None => {
                                    if act.load(std::sync::atomic::Ordering::Acquire) == 0 {
                                        break;
                                    }
                                    drop(g);
                                    std::thread::yield_now();
                                    continue;
                                }
                            }
                        };

                        let pat = wide_pattern(&dir);
                        let mut data: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
                        let handle = unsafe {
                            FindFirstFileExW(
                                pat.as_ptr(),
                                FIND_EX_INFO_BASIC,
                                &mut data,
                                FIND_EX_SEARCH_NAME_MATCH,
                                core::ptr::null(),
                                FIND_FIRST_EX_LARGE_FETCH,
                            )
                        };
                        if handle != INVALID_HANDLE_VALUE {
                            loop {
                                let len = data
                                    .c_file_name
                                    .iter()
                                    .position(|&c| c == 0)
                                    .unwrap_or(data.c_file_name.len());
                                let name_os = std::ffi::OsString::from_wide(&data.c_file_name[..len]);
                                if let Some(name) = name_os.to_str() {
                                    if name != "." && name != ".." {
                                        let attrs = data.dw_file_attributes;
                                        if (attrs & FILE_ATTRIBUTE_DIRECTORY) != 0 {
                                            if (attrs & FILE_ATTRIBUTE_REPARSE_POINT) == 0 {
                                                local_dirs.push(dir.join(name));
                                            }
                                        } else if !is_junk(name) && is_preset_ext(name) {
                                            let p = dir.join(name);
                                            let size = ((data.n_file_size_high as u64) << 32)
                                                | (data.n_file_size_low as u64);
                                            let mtime = ((data.ft_last_write_time.dw_high_date_time
                                                as u64)
                                                << 32)
                                                | (data.ft_last_write_time.dw_low_date_time
                                                    as u64);
                                            let path_str = p.to_string_lossy().to_string();
                                            local_files.push(ScannedFile {
                                                path: p,
                                                path_str,
                                                size,
                                                mtime,
                                            });
                                        }
                                    }
                                }
                                if unsafe { FindNextFileW(handle, &mut data) } == 0 {
                                    break;
                                }
                            }
                            unsafe { FindClose(handle) };
                        }

                        if !local_dirs.is_empty() {
                            let mut g = q.lock().unwrap();
                            for d in local_dirs.drain(..) {
                                g.push_back(d);
                            }
                        }
                        if !local_files.is_empty() {
                            let add = local_files.len();
                            {
                                let mut g = out.lock().unwrap();
                                g.extend(local_files.drain(..));
                            }
                            cnt.fetch_add(add, std::sync::atomic::Ordering::Relaxed);
                        }
                        act.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
                    }
                });
            }

            // 在当前调用线程轮询已发现数量并驱动进度回调，无需 progress: Send
            let mut last_reported = 0usize;
            loop {
                std::thread::sleep(std::time::Duration::from_millis(60));
                let cur = found_count.load(std::sync::atomic::Ordering::Relaxed);
                if cur != last_reported {
                    last_reported = cur;
                    on_found(cur);
                }
                let q_empty = q_is_empty(&queue);
                if q_empty && active.load(std::sync::atomic::Ordering::Acquire) == 0 {
                    done_flag.store(true, std::sync::atomic::Ordering::Release);
                    break;
                }
            }
        });

        Arc::try_unwrap(out).map(|m| m.into_inner().unwrap()).unwrap_or_default()
    }

    fn q_is_empty(q: &Mutex<VecDeque<PathBuf>>) -> bool {
        q.lock().map(|g| g.is_empty()).unwrap_or(true)
    }
}

#[cfg(not(windows))]
mod non_win_walk {
    use super::*;

    pub fn is_rotational_drive(_root: &Path) -> bool {
        false
    }

    pub fn collect_entries(
        root: &Path,
        walk_threads: usize,
        mut on_found: impl FnMut(usize),
    ) -> Vec<ScannedFile> {
        let mut out = Vec::with_capacity(4096);
        let walker = jwalk::WalkDir::new(root)
            .skip_hidden(false)
            .follow_links(false)
            .parallelism(jwalk::Parallelism::RayonNewPool(walk_threads))
            .into_iter()
            .filter_map(|e| e.ok());
        for entry in walker {
            if !entry.file_type().is_file() {
                continue;
            }
            let p = entry.path();
            let Some(fname) = p.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if is_junk(fname) || !is_preset_ext(fname) {
                continue;
            }
            let meta = entry.metadata().ok();
            let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
            let mtime = meta
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let path_str = p.to_string_lossy().to_string();
            out.push(ScannedFile {
                path: p,
                path_str,
                size,
                mtime,
            });
            if out.len() % 256 == 0 {
                on_found(out.len());
            }
        }
        out
    }
}

#[cfg(windows)]
use win_walk::{collect_entries, is_rotational_drive};
#[cfg(not(windows))]
use non_win_walk::{collect_entries, is_rotational_drive};

/// 仅收集路径与大小（保留公开接口兼容）
pub fn collect_paths(root: &Path) -> Vec<(PathBuf, u64)> {
    let par = std::thread::available_parallelism()
        .map(|n| n.get() * 2)
        .unwrap_or(8);
    collect_entries(root, par, |_| {})
        .into_iter()
        .map(|e| (e.path, e.size))
        .collect()
}

/// 从路径推导 `(brand, pack)`
pub fn classify_dir(root: &Path, parent: &Path) -> (String, String) {
    let dirs = rel_dirs(root, parent);
    let fb = parent
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("Unknown");
    let provisional = classify::provisional_name(&dirs, fb);
    let prov_brand = brand::brand_of(&provisional);
    let brand_norm = brand::normalize(&prov_brand);
    let pack = classify::infer_pack(&dirs, fb, &brand_norm);
    let brand_name = brand::brand_of(&pack);
    (brand_name, pack)
}

pub fn build_rec(root: &Path, path: &Path, size: u64) -> Rec {
    let kind = detect_kind(path);
    let parent = path.parent().unwrap_or(root);
    let (brand_name, pack) = classify_dir(root, parent);
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string();

    Rec {
        path: path.to_string_lossy().to_string(),
        kind,
        brand: brand_name,
        pack,
        name: stem,
        size,
        dup_of: None,
    }
}

/// 分块并行扫描（无缓存版本，兼容 CLI 等调用方）
pub fn scan_all(
    root: &Path,
    threads: usize,
    chunk_size: usize,
    progress: impl FnMut(usize, usize),
) -> Vec<Rec> {
    scan_all_with_cache(root, threads, chunk_size, None, progress)
}

/// 带持久化增量缓存与目录级分类缓存的高速扫描
pub fn scan_all_with_cache(
    root: &Path,
    threads: usize,
    chunk_size: usize,
    mut cache: Option<&mut ScanCache>,
    mut progress: impl FnMut(usize, usize),
) -> Vec<Rec> {
    let rotational = is_rotational_drive(root);
    let walk_threads = if rotational {
        3
    } else {
        threads.clamp(4, 16)
    };
    let io_threads = if rotational {
        4
    } else {
        threads.max(4)
    };

    let mut files = collect_entries(root, walk_threads, |discovered| {
        progress(0, discovered);
    });

    // 按路径排序，保证机械盘打开文件时的目录与磁道局部性
    files.sort_by(|a, b| a.path_str.cmp(&b.path_str));
    let total = files.len();
    progress(0, total);

    // 目录级分类缓存：15,552 个文件通常只分布在 ~1,200 个叶目录，减少 >92% 的厂牌/包名重复计算
    let mut dir_memo: HashMap<PathBuf, (String, String)> = HashMap::with_capacity(2048);
    let mut dir_refs: Vec<(String, String)> = Vec::with_capacity(total);
    for f in &files {
        let parent = f.path.parent().unwrap_or(root);
        if let Some(pair) = dir_memo.get(parent) {
            dir_refs.push(pair.clone());
        } else {
            let pair = classify_dir(root, parent);
            dir_memo.insert(parent.to_path_buf(), pair.clone());
            dir_refs.push(pair);
        }
    }

    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(io_threads)
        .build()
        .ok();
    let mut recs: Vec<Rec> = Vec::with_capacity(total);
    let mut done = 0usize;
    let cs = chunk_size.max(256);

    for (file_chunk, dir_chunk) in files.chunks(cs).zip(dir_refs.chunks(cs)) {
        // 先查增量缓存，未命中的才需要实际打开文件读前 32 字节
        let cached_kinds: Vec<Option<Kind>> = file_chunk
            .iter()
            .map(|f| {
                cache
                    .as_deref()
                    .and_then(|c| c.lookup(&f.path_str, f.size, f.mtime))
            })
            .collect();

        let make_rec = |idx: usize| -> (Rec, bool) {
            let f = &file_chunk[idx];
            let (ref brand_name, ref pack) = dir_chunk[idx];
            let (kind, newly_read) = match cached_kinds[idx] {
                Some(k) => (k, false),
                None => (detect_kind(&f.path), true),
            };
            let stem = f
                .path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string();
            (
                Rec {
                    path: f.path_str.clone(),
                    kind,
                    brand: brand_name.clone(),
                    pack: pack.clone(),
                    name: stem,
                    size: f.size,
                    dup_of: None,
                },
                newly_read,
            )
        };

        let got: Vec<(Rec, bool)> = match &pool {
            Some(p) => p.install(|| (0..file_chunk.len()).into_par_iter().map(make_rec).collect()),
            None => (0..file_chunk.len()).map(make_rec).collect(),
        };

        for (idx, (rec, newly_read)) in got.into_iter().enumerate() {
            if newly_read {
                if let Some(c) = cache.as_deref_mut() {
                    let f = &file_chunk[idx];
                    c.entries.insert(
                        f.path_str.clone(),
                        CachedEntry {
                            size: f.size,
                            mtime: f.mtime,
                            kind: rec.kind,
                        },
                    );
                }
            }
            recs.push(rec);
        }

        done += file_chunk.len();
        progress(done, total);
    }

    recs
}

/// 去重范围
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dedupe {
    /// 不去重
    Off,
    /// 只在同一个包内去重（默认）—— 不同包即使内容相同也各自保留
    Pack,
    /// 全局去重（同名同大小只留一份，可能掏空某些包）
    Global,
}

impl Dedupe {
    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "off" | "none" => Some(Dedupe::Off),
            "pack" | "local" => Some(Dedupe::Pack),
            "global" | "all" => Some(Dedupe::Global),
            _ => None,
        }
    }
}

/// 标记重复，返回重复数量。
pub fn mark_dups(recs: &mut [Rec], mode: Dedupe) -> usize {
    if mode == Dedupe::Off {
        return 0;
    }
    let mut seen: HashMap<(Kind, String, String, u64), usize> = HashMap::new();
    let mut order: Vec<usize> = (0..recs.len()).collect();
    order.sort_by_key(|&i| (recs[i].path.len(), recs[i].path.clone()));

    let mut dups = 0;
    for i in order {
        let pack_key = match mode {
            Dedupe::Global => String::new(),
            _ => recs[i].pack.to_lowercase(),
        };
        let key = (
            recs[i].kind,
            pack_key,
            recs[i].name.to_lowercase(),
            recs[i].size,
        );
        if let Some(&keep) = seen.get(&key) {
            let p = recs[keep].path.clone();
            recs[i].dup_of = Some(p);
            dups += 1;
        } else {
            seen.insert(key, i);
        }
    }
    dups
}

/// 统计包数
pub fn count_packs(recs: &[Rec]) -> usize {
    let mut s: std::collections::HashSet<(&str, &str)> = std::collections::HashSet::new();
    for r in recs {
        s.insert((r.brand.as_str(), r.pack.as_str()));
    }
    s.len()
}

/// 文件是否存在
pub fn exists(p: &Path) -> bool {
    fs::metadata(lp(p)).is_ok()
}
