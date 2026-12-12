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
use sysinfo::{Disks, System};
use tauri::State;

use crate::session::ssh::SshHandler;
use crate::session::SessionRegistry;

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
    /// 根分区 (/) 总量（字节）
    pub disk_total_bytes: u64,
    /// 根分区 (/) 已用（字节）
    pub disk_used_bytes: u64,
    /// 1 分钟平均负载
    pub load1: f64,
    /// 5 分钟平均负载
    pub load5: f64,
    /// 15 分钟平均负载
    pub load15: f64,
    /// 开机时长（秒）
    pub uptime_secs: u64,
}

/// CPU 增量状态：上次采集的 (busy 节拍, total 节拍)，用于算百分比（按 session_id 隔离）。
static CPU_PREV: OnceLock<Mutex<HashMap<String, (u64, u64)>>> = OnceLock::new();

fn cpu_prev() -> &'static Mutex<HashMap<String, (u64, u64)>> {
    CPU_PREV.get_or_init(|| Mutex::new(HashMap::new()))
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
        "echo DISK $(df -B1 / | awk 'NR==2{print $2,$3,$4}');",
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
    let mut disk_total = 0u64;
    let mut disk_used = 0u64;
    let mut load1 = 0.0f64;
    let mut load5 = 0.0f64;
    let mut load15 = 0.0f64;
    let mut uptime_secs = 0u64;

    let mut busy = 0u64;
    let mut total = 0u64;

    for line in out.lines() {
        let prefix = line.split_whitespace().next().unwrap_or("");
        let rest = line.trim_start_matches(prefix).trim();
        match prefix {
            "CPU" => {
                let n = nums(rest);
                if n.len() >= 4 {
                    total = n.iter().sum();
                    let idle = n[3];
                    let iowait = n.get(4).copied().unwrap_or(0);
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
            "DISK" => {
                let n = nums(rest);
                if n.len() >= 3 {
                    disk_total = n[0];
                    disk_used = n[1];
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

    // CPU 百分比：基于两次采样的节拍增量（首帧无基线 → 0）
    let mut prev = cpu_prev().lock().unwrap();
    let cpu_percent = match prev.get(session_id) {
        Some(&(pbusy, ptotal)) if ptotal < total => {
            let d_total = total - ptotal;
            let d_busy = busy.saturating_sub(pbusy);
            if d_total > 0 {
                (d_busy as f64 / d_total as f64) * 100.0
            } else {
                0.0
            }
        }
        _ => 0.0,
    };
    prev.insert(session_id.to_string(), (busy, total));
    drop(prev);

    let mem_used_kib = mem_total_kib.saturating_sub(mem_avail_kib);

    Ok(ResourceSnapshot {
        cpu_percent,
        cpu_cores,
        mem_total_kib,
        mem_used_kib,
        disk_total_bytes: disk_total,
        disk_used_bytes: disk_used,
        load1,
        load5,
        load15,
        uptime_secs,
    })
}

/// 本地采集器：sysinfo 的 CPU 使用率来自两次采样之间的节拍差，
/// 必须跨轮询复用同一个 System 实例，否则每次都是首帧 0。
/// 初始化失败的结果也缓存下来，避免每次轮询重复尝试。
static LOCAL_SYSTEM: OnceLock<Result<Mutex<System>, String>> = OnceLock::new();

fn local_system() -> Result<&'static Mutex<System>, String> {
    LOCAL_SYSTEM.get_or_init(|| {
        System::new()
            .map(Mutex::new)
            .map_err(|e| format!("初始化本地采集器失败: {e}"))
    })
    .as_ref()
    .map_err(|e| e.clone())
}

/// 系统盘用量（字节）：Windows 取 %SystemDrive% 所在分区，其余平台取根分区 `/`；
/// 都找不到时退回第一块磁盘，避免整块面板空白。
fn local_disk_usage() -> (u64, u64) {
    let Ok(disks) = Disks::new_with_refreshed_list() else {
        return (0, 0);
    };
    let sys_drive = std::env::var("SystemDrive").unwrap_or_default();
    let picked = (&disks)
        .into_iter()
        .find(|d| {
            let mount = d.mount_point().to_string_lossy();
            if sys_drive.is_empty() {
                mount == "/"
            } else {
                mount.starts_with(&sys_drive)
            }
        })
        .or_else(|| (&disks).into_iter().next());
    match picked {
        Some(d) => {
            let total = d.total_space();
            (total, total.saturating_sub(d.available_space()))
        }
        None => (0, 0),
    }
}

/// 采集本地主机资源快照（字段与远端完全一致，前端同一套渲染）。
/// 首次调用 CPU 使用率为 0（sysinfo 需要两次采样），之后按轮询间隔给出真实值。
#[tauri::command]
pub async fn local_monitor_snapshot() -> Result<ResourceSnapshot, String> {
    let (cpu_percent, cpu_cores, mem_total, mem_used, uptime, load) = {
        let mut sys = local_system()?.lock().map_err(|_| "本地采集状态不可用".to_string())?;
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
    let (disk_total, disk_used) = local_disk_usage();
    Ok(ResourceSnapshot {
        cpu_percent,
        cpu_cores: cpu_cores.max(1),
        // sysinfo 内存单位为字节，快照结构沿用远端 /proc 的 KiB
        mem_total_kib: mem_total / 1024,
        mem_used_kib: mem_used / 1024,
        disk_total_bytes: disk_total,
        disk_used_bytes: disk_used,
        load1: load.one,
        load5: load.five,
        load15: load.fifteen,
        uptime_secs: uptime,
    })
}
