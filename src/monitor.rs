//! monitor —— 资源监控（远端 SSH + 本地主机）。
//!
//! 远端：复用 M1b 暴露的 russh Handle 在同一 SSH 连接上开独立的 exec channel，
//! 执行只读采集命令解析 `/proc` 与 `df` 得到 CPU / 内存 / 磁盘 / 负载 / 开机时长。
//! 本地：用 sysinfo 直接采集本机同名字段（跨 Windows/Linux/macOS，无需系统调用分叉）。
//! 两边返回同一个 `ResourceSnapshot`，前端一套渲染即可。
//!
//! 前端按固定间隔（每 2s）轮询；远端每次轮询独立开 exec channel（开销小，断开即回收），
//! 命令均为 `async fn`（Tauri 2 原生支持），直接 `.await` russh 的异步 API。
//! 采集脚本纯只读（无写入 / 删除 / 特权），并在解析处做数值护栏（缺失字段降级为 0）。

use russh::client::Handle;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;
use sysinfo::{Disks, System};
use tauri::State;

use crate::session::ssh::SshHandler;
use crate::session::SessionRegistry;

/// 单个挂载点 / 文件系统的用量（字节）。
#[derive(Serialize)]
pub struct DiskUsage {
    /// 挂载点（Linux 如 `/`、`/home`；Windows 为盘符 `C:\`）
    pub mount: String,
    /// 文件系统或设备名（`/dev/nvme0n1p2`、`ext4`、`NTFS`）
    pub fs: String,
    /// 总量（字节）
    pub total_bytes: u64,
    /// 已用（字节 = 总量 - 可用）
    pub used_bytes: u64,
}

/// 远端资源快照（回传前端，snake_case 与 serde 对齐）。
#[derive(Serialize)]
pub struct ResourceSnapshot {
    /// CPU 使用率（%，基于两次 /proc/stat 采样的节拍增量；首帧为 0）
    pub cpu_percent: f64,
    /// 逻辑核数
    pub cpu_cores: u32,
    /// 物理内存总量（KiB）
    pub mem_total_kib: u64,
    /// 物理内存已用（KiB = 总量 - 可用）
    pub mem_used_kib: u64,
    /// 各挂载点 / 文件系统用量（已剔虚拟文件系统，根分区 / 系统盘排最前）
    pub disks: Vec<DiskUsage>,
    /// 1 分钟平均负载
    pub load1: f64,
    /// 5 分钟平均负载
    pub load5: f64,
    /// 15 分钟平均负载
    pub load15: f64,
    /// 开机时长（秒）
    pub uptime_secs: u64,
    /// 磁盘读速率（字节/秒，两次采样的增量；首帧为 0）
    pub disk_read_bps: f64,
    /// 磁盘写速率（字节/秒，同上）
    pub disk_write_bps: f64,
    /// IO 等待占比（%，Linux iowait；其他平台 / 首次采样为 None）
    pub iowait_percent: Option<f64>,
}

/// CPU 增量状态：上次采集的 (busy 节拍, total 节拍, iowait 节拍)，用于算百分比（按 session_id 隔离）。
type CpuTicks = (u64, u64, u64);
static CPU_PREV: OnceLock<Mutex<HashMap<String, CpuTicks>>> = OnceLock::new();

fn cpu_prev() -> &'static Mutex<HashMap<String, CpuTicks>> {
    CPU_PREV.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 磁盘吞吐增量状态：上次累计 (读字节, 写字节, 采样时刻)，按 session_id 隔离。
type DiskSample = (u64, u64, Instant);
static DISK_PREV: OnceLock<Mutex<HashMap<String, DiskSample>>> = OnceLock::new();

/// 由累计读写字节算出字节/秒；首帧或计数器回绕（重启）返回 0。
fn disk_rates(session_id: &str, read_bytes: u64, write_bytes: u64) -> (f64, f64) {
    let now = Instant::now();
    let mut prev = DISK_PREV
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap();
    let rates = match prev.get(session_id) {
        Some(&(pr, pw, at)) if read_bytes >= pr && write_bytes >= pw => {
            let secs = now.duration_since(at).as_secs_f64();
            if secs > 0.05 {
                (
                    (read_bytes - pr) as f64 / secs,
                    (write_bytes - pw) as f64 / secs,
                )
            } else {
                (0.0, 0.0)
            }
        }
        _ => (0.0, 0.0),
    };
    prev.insert(session_id.to_string(), (read_bytes, write_bytes, now));
    rates
}

/// 是否为整盘设备名：分区（sda1 / nvme0n1p1）、loop、dm/md 等不参与吞吐累计，
/// 避免同一份 IO 被分区 / 逻辑卷重复计算。
fn is_whole_disk(name: &str) -> bool {
    if let Some(rest) = name.strip_prefix("nvme") {
        return rest.contains('n') && !rest.contains('p');
    }
    if let Some(rest) = name.strip_prefix("mmcblk") {
        return !rest.contains('p');
    }
    ["xvd", "sd", "vd", "hd"]
        .iter()
        .find_map(|p| name.strip_prefix(p))
        .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_lowercase()))
}

/// 取会话底层 russh Handle（Arc 共享，不影响原 PTY 会话）。
fn ssh_handle(
    registry: &SessionRegistry,
    session_id: &str,
) -> Result<std::sync::Arc<Handle<SshHandler>>, String> {
    registry
        .get_ssh_handle(session_id)
        .ok_or_else(|| "目标会话未连接或已结束（无法监控）".to_string())
}

/// 开独立 exec channel 执行只读命令并回收全部 stdout（与 M3 key_push 同模式）。
async fn run_exec(handle: &Handle<SshHandler>, cmd: &str) -> Result<String, String> {
    let mut chan = handle
        .channel_open_session()
        .await
        .map_err(|e| format!("开 exec 通道失败: {e}"))?;
    chan.exec(true, cmd)
        .await
        .map_err(|e| format!("执行命令失败: {e}"))?;
    let mut out = String::new();
    loop {
        match chan.wait().await {
            Some(russh::ChannelMsg::Data { data }) => {
                if let Ok(s) = std::str::from_utf8(&data) {
                    out.push_str(s);
                }
            }
            Some(russh::ChannelMsg::Close | russh::ChannelMsg::Eof) | None => break,
            _ => {}
        }
    }
    Ok(out)
}

/// 解析一行中以空白分隔、可解析为 u64 的数字（忽略非数字 token）。
fn nums(line: &str) -> Vec<u64> {
    line.split_whitespace()
        .filter_map(|t| t.parse::<u64>().ok())
        .collect()
}

/// 列表最多展示的挂载点数：侧栏空间有限，按根分区优先 + 挂载点排序取前若干个。
const DISK_LIMIT: usize = 8;

/// 虚拟 / 内存 / 容器文件系统：占用统计没有意义，直接从磁盘列表剔除。
const PSEUDO_FS: &[&str] = &[
    "tmpfs",
    "devtmpfs",
    "devfs",
    "udev",
    "none",
    "overlay",
    "squashfs",
    "proc",
    "sysfs",
    "cgroup",
    "cgroup2",
    "ramfs",
    "autofs",
    "mqueue",
    "hugetlbfs",
    "devpts",
    "tracefs",
    "debugfs",
    "securityfs",
    "pstore",
    "bpf",
    "configfs",
    "fusectl",
    "efivarfs",
    "nsfs",
];

/// 是否为不该进磁盘列表的挂载（虚拟文件系统、overlay、loop 设备、容器与 snap 挂载）。
fn is_pseudo_disk(fs: &str, mount: &str) -> bool {
    let fs = fs.to_ascii_lowercase();
    // nfs/cifs 等网络盘、zfs 池是真实占用，只按名字精确匹配虚拟文件系统
    if PSEUDO_FS
        .iter()
        .any(|p| fs == *p || fs.starts_with(&format!("{p}.")))
    {
        return true;
    }
    // df 的「文件系统」列是设备名而非 fs 类型：发行版常见 usr-overlay / opt-overlay 之类，
    // 它们是根分区/持久分区的叠加视图，列出来只是同一块盘的重复项
    if fs.contains("overlay") || fs.starts_with("/dev/loop") {
        return true;
    }
    const SKIP_MOUNT: &[&str] = &[
        "/proc",
        "/sys",
        "/dev",
        "/run",
        "/snap",
        "/var/lib/docker",
        "/var/lib/containers",
    ];
    SKIP_MOUNT
        .iter()
        .any(|m| mount == *m || mount.starts_with(&format!("{m}/")))
}

/// 统一整理磁盘列表：剔虚拟文件系统 / 去重 / 根分区（Windows 为系统盘）置顶 + 挂载点排序。
fn finalize_disks(list: Vec<DiskUsage>) -> Vec<DiskUsage> {
    let mut list: Vec<DiskUsage> = list
        .into_iter()
        .filter(|d| d.total_bytes > 0 && !is_pseudo_disk(&d.fs, &d.mount))
        .collect();
    list.sort_by(|a, b| a.mount.cmp(&b.mount));
    list.dedup_by(|a, b| a.mount == b.mount);
    let sys_drive = std::env::var("SystemDrive").unwrap_or_default();
    let is_system = |d: &DiskUsage| {
        d.mount == "/" || (!sys_drive.is_empty() && d.mount.starts_with(sys_drive.as_str()))
    };
    // sort_by_key 需要所有权，用元组 (不是系统盘, 挂载点) 保证稳定排序
    list.sort_by_key(|d| (!is_system(d), d.mount.clone()));
    list.truncate(DISK_LIMIT);
    list
}

/// 采集当前会话资源快照。
#[tauri::command]
pub async fn monitor_snapshot(
    registry: State<'_, SessionRegistry>,
    session_id: String,
) -> Result<ResourceSnapshot, String> {
    let handle = ssh_handle(&registry, &session_id)?;
    // 纯只读采集：awk 解析 /proc/stat、/proc/loadavg、/proc/meminfo、/proc/uptime，df 解析根分区。
    // 各段以 `前缀 数值…` 单行输出，便于前端无关地解析（安全：无写入/删除/特权操作）。
    let cmd = concat!(
        "echo CPU $(awk '/^cpu /{print $2,$3,$4,$5,$6,$7,$8}' /proc/stat);",
        "echo CORES $(nproc);",
        "echo LOAD $(awk '{print $1,$2,$3}' /proc/loadavg);",
        "echo MEMT $(awk '/^MemTotal/{print $2}' /proc/meminfo);",
        "echo MEMF $(awk '/^MemAvailable/{print $2}' /proc/meminfo);",
        // 磁盘按挂载点整表输出（-P 保证每个文件系统一行），用标记包裹便于按块解析
        "echo DISK_BEGIN; df -B1 -P 2>/dev/null; echo DISK_END;",
        // 整盘读写扇区累计（/proc/diskstats），用于算读写速率
        "echo DSTAT_BEGIN; cat /proc/diskstats 2>/dev/null; echo DSTAT_END;",
        "echo UP $(awk '{print $1}' /proc/uptime);",
    );
    let out = run_exec(&handle, cmd).await?;
    parse_snapshot(&session_id, &out)
}

/// 解析采集脚本输出为结构化快照（缺失字段降级为 0，避免单点解析失败整体报错）。
fn parse_snapshot(session_id: &str, out: &str) -> Result<ResourceSnapshot, String> {
    let mut cpu_cores = 1u32;
    let mut mem_total_kib = 0u64;
    let mut mem_avail_kib = 0u64;
    let mut disks: Vec<DiskUsage> = Vec::new();
    let mut in_disks = false;
    let mut in_dstat = false;
    let mut disk_read_bytes = 0u64;
    let mut disk_write_bytes = 0u64;
    let mut load1 = 0.0f64;
    let mut load5 = 0.0f64;
    let mut load15 = 0.0f64;
    let mut uptime_secs = 0u64;

    let mut busy = 0u64;
    let mut total = 0u64;
    let mut iowait = 0u64;

    for line in out.lines() {
        let trimmed = line.trim();
        if trimmed == "DISK_BEGIN" {
            in_disks = true;
            continue;
        }
        if trimmed == "DISK_END" {
            in_disks = false;
            continue;
        }
        if trimmed == "DSTAT_BEGIN" {
            in_dstat = true;
            continue;
        }
        if trimmed == "DSTAT_END" {
            in_dstat = false;
            continue;
        }
        // /proc/diskstats：主设备号 次设备号 设备名 读完成 读合并 读扇区 … 写扇区（第 10 列）
        if in_dstat {
            let f: Vec<&str> = trimmed.split_whitespace().collect();
            if f.len() >= 10 && is_whole_disk(f[2]) {
                if let (Ok(sr), Ok(sw)) = (f[5].parse::<u64>(), f[9].parse::<u64>()) {
                    disk_read_bytes = disk_read_bytes.saturating_add(sr.saturating_mul(512));
                    disk_write_bytes = disk_write_bytes.saturating_add(sw.saturating_mul(512));
                }
            }
            continue;
        }
        if in_disks {
            // df -P 列：文件系统 总字节 已用 可用 使用率 挂载点（挂载点可能含空格）
            let mut cols = trimmed.split_whitespace();
            let (Some(fs), Some(total), Some(used)) = (cols.next(), cols.next(), cols.next())
            else {
                continue;
            };
            let _ = (cols.next(), cols.next()); // 跳过「可用 / 使用率」两列
            let (Ok(total_bytes), Ok(used_bytes)) = (total.parse::<u64>(), used.parse::<u64>())
            else {
                continue;
            };
            let mount = cols.collect::<Vec<_>>().join(" ");
            if mount.is_empty() {
                continue;
            }
            disks.push(DiskUsage {
                mount,
                fs: fs.to_string(),
                total_bytes,
                used_bytes,
            });
            continue;
        }
        let prefix = line.split_whitespace().next().unwrap_or("");
        let rest = line.trim_start_matches(prefix).trim();
        match prefix {
            "CPU" => {
                let n = nums(rest);
                if n.len() >= 4 {
                    total = n.iter().sum();
                    let idle = n[3];
                    iowait = n.get(4).copied().unwrap_or(0);
                    busy = total.saturating_sub(idle).saturating_sub(iowait);
                }
            }
            "CORES" => {
                if let Some(c) = nums(rest).first() {
                    cpu_cores = (*c).max(1) as u32;
                }
            }
            "LOAD" => {
                // loadavg 为浮点，用浮点解析（nums() 仅解析整数会丢精度）
                let f: Vec<f64> = rest
                    .split_whitespace()
                    .filter_map(|t| t.parse::<f64>().ok())
                    .collect();
                if f.len() >= 3 {
                    load1 = f[0];
                    load5 = f[1];
                    load15 = f[2];
                }
            }
            "MEMT" => {
                if let Some(v) = nums(rest).first() {
                    mem_total_kib = *v;
                }
            }
            "MEMF" => {
                if let Some(v) = nums(rest).first() {
                    mem_avail_kib = *v;
                }
            }
            "UP" => {
                if let Some(v) = rest.split_whitespace().next() {
                    if let Ok(f) = v.parse::<f64>() {
                        uptime_secs = f as u64;
                    }
                }
            }
            _ => {}
        }
    }

    // CPU / IO 等待百分比：基于两次采样的节拍增量（首帧无基线 → 0）
    let mut prev = cpu_prev().lock().unwrap();
    let (cpu_percent, iowait_percent) = match prev.get(session_id) {
        Some(&(pbusy, ptotal, piowait)) if ptotal < total => {
            let d_total = total - ptotal;
            if d_total > 0 {
                let d_busy = busy.saturating_sub(pbusy);
                let d_iowait = iowait.saturating_sub(piowait);
                (
                    (d_busy as f64 / d_total as f64) * 100.0,
                    (d_iowait as f64 / d_total as f64) * 100.0,
                )
            } else {
                (0.0, 0.0)
            }
        }
        _ => (0.0, 0.0),
    };
    prev.insert(session_id.to_string(), (busy, total, iowait));
    drop(prev);

    let (disk_read_bps, disk_write_bps) = disk_rates(session_id, disk_read_bytes, disk_write_bytes);

    let mem_used_kib = mem_total_kib.saturating_sub(mem_avail_kib);

    Ok(ResourceSnapshot {
        cpu_percent,
        cpu_cores,
        mem_total_kib,
        mem_used_kib,
        disks: finalize_disks(disks),
        load1,
        load5,
        load15,
        uptime_secs,
        disk_read_bps,
        disk_write_bps,
        iowait_percent: Some(iowait_percent),
    })
}

/// 本地采集器：sysinfo 的 CPU 使用率来自两次采样之间的节拍差，
/// 必须跨轮询复用同一个 System 实例，否则每次都是首帧 0。
/// 初始化失败的结果也缓存下来，避免每次轮询重复尝试。
static LOCAL_SYSTEM: OnceLock<Result<Mutex<System>, String>> = OnceLock::new();

fn local_system() -> Result<&'static Mutex<System>, String> {
    LOCAL_SYSTEM
        .get_or_init(|| {
            System::new()
                .map(Mutex::new)
                .map_err(|e| format!("初始化本地采集器失败: {e}"))
        })
        .as_ref()
        .map_err(|e| e.clone())
}

/// 本地磁盘列表（sysinfo 单例）：每轮 refresh 一次，同时取「自上次刷新以来」的读写字节。
static LOCAL_DISKS: OnceLock<Mutex<Option<Disks>>> = OnceLock::new();
/// 本地 IO 采样时刻：sysinfo 给的是增量字节，需要除以真实轮询间隔得到速率。
static LOCAL_IO_AT: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();
/// 本地 CPU 节拍基线：算 iowait 占比（仅 Linux 有 /proc/stat）。
/// 仅 Linux 的 local_iowait_percent 使用，其他平台不定义以免触发 dead_code。
#[cfg(target_os = "linux")]
static LOCAL_CPU_PREV: OnceLock<Mutex<Option<(u64, u64)>>> = OnceLock::new();

/// 本地磁盘用量 + 本轮读写字节增量（usage 为「自上次 refresh 以来」的字节数）。
fn local_disks() -> (Vec<DiskUsage>, u64, u64) {
    let cell = LOCAL_DISKS.get_or_init(|| Mutex::new(None));
    let Ok(mut guard) = cell.lock() else {
        return (Vec::new(), 0, 0);
    };
    if guard.is_none() {
        *guard = Disks::new_with_refreshed_list().ok();
    }
    let Some(disks) = guard.as_mut() else {
        return (Vec::new(), 0, 0);
    };
    disks.refresh(false);
    let list = (&*disks)
        .into_iter()
        .map(|d| {
            let total = d.total_space();
            // Linux 给的是 ext4 / xfs；个别平台为空时退回设备名，至少能区分盘
            let fs = d.file_system().to_string_lossy().to_string();
            let fs = if fs.is_empty() {
                d.name().to_string_lossy().to_string()
            } else {
                fs
            };
            DiskUsage {
                mount: d.mount_point().to_string_lossy().to_string(),
                fs,
                total_bytes: total,
                used_bytes: total.saturating_sub(d.available_space()),
            }
        })
        .collect();
    let (read, write) = (&*disks).into_iter().fold((0u64, 0u64), |(r, w), d| {
        let usage = d.usage();
        (
            r.saturating_add(usage.read_bytes),
            w.saturating_add(usage.written_bytes),
        )
    });
    (finalize_disks(list), read, write)
}

/// 把本轮增量字节换算成字节/秒（首帧无基线 → 0）。
fn local_io_rates(read_bytes: u64, write_bytes: u64) -> (f64, f64) {
    let now = Instant::now();
    let mut at = LOCAL_IO_AT.get_or_init(|| Mutex::new(None)).lock().unwrap();
    let rates = match *at {
        Some(prev) => {
            let secs = now.duration_since(prev).as_secs_f64();
            if secs > 0.05 {
                (read_bytes as f64 / secs, write_bytes as f64 / secs)
            } else {
                (0.0, 0.0)
            }
        }
        None => (0.0, 0.0),
    };
    *at = Some(now);
    rates
}

/// 本地 IO 等待占比：Linux 直接读 /proc/stat（sysinfo 不提供 iowait），其他平台返回 None。
#[cfg(target_os = "linux")]
fn local_iowait_percent() -> Option<f64> {
    let stat = std::fs::read_to_string("/proc/stat").ok()?;
    let line = stat.lines().find(|l| l.starts_with("cpu "))?;
    let n = nums(line);
    if n.len() < 5 {
        return None;
    }
    let total: u64 = n.iter().sum();
    let iowait = n[4];
    let mut prev = LOCAL_CPU_PREV
        .get_or_init(|| Mutex::new(None))
        .lock()
        .ok()?;
    let pct = match *prev {
        Some((ptotal, piowait)) if total > ptotal => {
            let d_total = total - ptotal;
            let pct = (iowait.saturating_sub(piowait) as f64 / d_total as f64) * 100.0;
            Some(pct.clamp(0.0, 100.0))
        }
        _ => None,
    };
    *prev = Some((total, iowait));
    pct
}

#[cfg(not(target_os = "linux"))]
fn local_iowait_percent() -> Option<f64> {
    None
}

/// 采集本地主机资源快照（字段与远端完全一致，前端同一套渲染）。
/// 首次调用 CPU 使用率为 0（sysinfo 需要两次采样），之后按轮询间隔给出真实值。
#[tauri::command]
pub async fn local_monitor_snapshot() -> Result<ResourceSnapshot, String> {
    let (cpu_percent, cpu_cores, mem_total, mem_used, uptime, load) = {
        let mut sys = local_system()?
            .lock()
            .map_err(|_| "本地采集状态不可用".to_string())?;
        sys.refresh_cpu_usage();
        sys.refresh_memory();
        (
            sys.global_cpu_usage() as f64,
            sys.cpus().len() as u32,
            sys.total_memory(),
            sys.used_memory(),
            System::uptime().unwrap_or(0),
            System::load_average().unwrap_or_default(),
        )
    };
    let (disks, read_bytes, write_bytes) = local_disks();
    let (disk_read_bps, disk_write_bps) = local_io_rates(read_bytes, write_bytes);
    Ok(ResourceSnapshot {
        cpu_percent,
        cpu_cores: cpu_cores.max(1),
        // sysinfo 内存单位为字节，快照结构沿用远端 /proc 的 KiB
        mem_total_kib: mem_total / 1024,
        mem_used_kib: mem_used / 1024,
        disks,
        load1: load.one,
        load5: load.five,
        load15: load.fifteen,
        uptime_secs: uptime,
        disk_read_bps,
        disk_write_bps,
        iowait_percent: local_iowait_percent(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 只有整盘参与吞吐统计：分区、loop、dm 等设备必须排除，避免重复累计。
    #[test]
    fn whole_disk_filter_skips_partitions_and_virtual_devices() {
        for name in ["sda", "sdb", "vda", "xvda", "nvme0n1", "mmcblk0", "hda"] {
            assert!(is_whole_disk(name), "{name} 应计入磁盘吞吐");
        }
        for name in [
            "sda1",
            "vda2",
            "nvme0n1p1",
            "mmcblk0p2",
            "loop0",
            "dm-0",
            "md0",
            "sr0",
        ] {
            assert!(!is_whole_disk(name), "{name} 不应计入磁盘吞吐");
        }
    }

    /// df 整表解析：虚拟文件系统 / overlay 视图被剔除，根分区置顶，其余按挂载点排序。
    #[test]
    fn df_block_parses_mounts_and_drops_virtual_fs() {
        let out = concat!(
            "CPU 100 20 30 8000 50 0 10\n",
            "CORES 8\n",
            "LOAD 0.10 0.20 0.30\n",
            "MEMT 16384000\n",
            "MEMF 8192000\n",
            "DISK_BEGIN\n",
            "Filesystem     1B-blocks       Used  Available Capacity Mounted on\n",
            "udev             8192000          0    8192000       0% /dev\n",
            "tmpfs            1638400       1234    1637166       1% /run\n",
            "usr-overlay     107374182400 42949672960 64424509440  40% /usr\n",
            "/dev/sda4       107374182400 42949672960 64424509440  40% /\n",
            "/dev/sda5       53687091200 5368709120 48318361600  10% /persistent\n",
            "/dev/sda2       1073741824  209715200  863850624  20% /boot\n",
            "DISK_END\n",
            "UP 12345.67\n",
        );
        let snap = parse_snapshot("test-df-mounts", out).unwrap();
        let mounts: Vec<&str> = snap.disks.iter().map(|d| d.mount.as_str()).collect();
        assert_eq!(mounts, vec!["/", "/boot", "/persistent"]);
        assert_eq!(snap.disks[0].fs, "/dev/sda4");
        assert_eq!(snap.disks[0].total_bytes, 107_374_182_400);
        assert_eq!(snap.disks[0].used_bytes, 42_949_672_960);
        assert_eq!(snap.load1, 0.10);
        assert_eq!(snap.uptime_secs, 12345);
    }

    /// 挂载点本身含空格时，前 5 列之后的剩余内容整体作为挂载点（不能只取第一段）。
    #[test]
    fn df_mount_point_with_spaces_is_kept_whole() {
        let out = concat!(
            "DISK_BEGIN\n",
            "Filesystem 1B-blocks Used Available Capacity Mounted on\n",
            "/dev/sdb1 1000 400 600 40% /mnt/my disk\n",
            "DISK_END\n",
        );
        let snap = parse_snapshot("test-df-spaces", out).unwrap();
        assert_eq!(snap.disks.len(), 1);
        assert_eq!(snap.disks[0].mount, "/mnt/my disk");
        assert_eq!(snap.disks[0].total_bytes, 1000);
        assert_eq!(snap.disks[0].used_bytes, 400);
    }
}
