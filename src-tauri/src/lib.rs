//! Tauri 命令层：连接真实扫描、hosts 读写与网络缓存重置。

pub mod elevate;
pub mod hosts;
pub mod scan;

use futures::stream::{self, StreamExt};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio_util::sync::CancellationToken;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    pub ip: String,
    pub colo: String,
    pub p50: f64,
    pub p95: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub primary: Line,
    pub backup: Option<Line>,
    pub active: String, // "primary" | "backup"
    pub monitor: bool,
    pub pinned: bool, // hosts 中是否有托管段
    pub message: String, // 最近一次后端操作的真实结果信息
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub id: String,
    pub ip: String,
    pub colo: String,
    pub p50: f64,
    pub p95: f64,
}

#[derive(Serialize, Deserialize, Clone, Copy)]
pub struct ScanProgress {
    pub done: usize,
    pub total: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackendStatus {
    pub ready: bool,
}

pub struct AppState {
    pub primary: Mutex<Line>,
    pub backup: Mutex<Option<Line>>,
    pub active: Mutex<String>,
    pub monitor: Mutex<bool>,
    pub initialized: Mutex<bool>,
    pub last_candidates: Mutex<Vec<Candidate>>,
    pub cancel: Mutex<Option<CancellationToken>>,
    pub known: Mutex<HashMap<String, Line>>,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            primary: Mutex::new(Line { ip: String::new(), colo: "—".into(), p50: 0.0, p95: 0.0 }),
            backup: Mutex::new(None),
            active: Mutex::new("primary".into()),
            monitor: Mutex::new(false),
            initialized: Mutex::new(false),
            last_candidates: Mutex::new(Vec::new()),
            cancel: Mutex::new(None),
            known: Mutex::new(HashMap::new()),
        }
    }
}

fn default_domains() -> Vec<String> {
    hosts::DEFAULT_DOMAINS.iter().map(|s| s.to_string()).collect()
}

fn system_hosts() -> std::path::PathBuf {
    hosts::system_hosts_path()
}

fn slot_line(state: &AppState, slot: &str) -> Option<Line> {
    if slot == "backup" {
        state.backup.lock().unwrap().clone()
    } else {
        Some(state.primary.lock().unwrap().clone())
    }
}

fn set_slot_line(state: &AppState, slot: &str, line: Line) {
    if slot == "backup" {
        *state.backup.lock().unwrap() = Some(line.clone());
    } else {
        *state.primary.lock().unwrap() = line.clone();
    }
    state.known.lock().unwrap().insert(line.ip.clone(), line);
}

fn snapshot_status(state: &AppState, pinned: bool, message: &str) -> Status {
    Status {
        primary: state.primary.lock().unwrap().clone(),
        backup: state.backup.lock().unwrap().clone(),
        active: state.active.lock().unwrap().clone(),
        monitor: *state.monitor.lock().unwrap(),
        pinned,
        message: message.to_string(),
    }
}

/// hosts 当前托管 IP；若为空则返回系统 DNS 解析 open-design.ai 的结果。
fn effective_ip_from_hosts_or_dns_sync() -> String {
    use std::net::ToSocketAddrs;
    let pinned = hosts::current_pin_ordered(&system_hosts());
    if let Some(first) = pinned.first() {
        return first.clone();
    }
    ("open-design.ai", 443)
        .to_socket_addrs()
        .ok()
        .and_then(|mut it| it.next())
        .map(|sa| sa.ip().to_string())
        .unwrap_or_default()
}

async fn build_line(ip: &str) -> Line {
    let (p50, p95) = scan::quick_measure(ip, "open-design.ai").await;
    let colo = scan::trace_colo_pub(ip).await;
    Line { ip: ip.to_string(), colo, p50: p50.round(), p95: p95.round() }
}

async fn ensure_initialized(state: &AppState) {
    {
        let done = state.initialized.lock().unwrap();
        if *done {
            return;
        }
    }
    // 解析当前 hosts 或 DNS 实际生效的 IP 并实测延迟
    let cur_ip = effective_ip_from_hosts_or_dns_sync();
    if !cur_ip.is_empty() {
        let line = build_line(&cur_ip).await;
        *state.primary.lock().unwrap() = line.clone();
        state.known.lock().unwrap().insert(line.ip.clone(), line);
    }
    *state.active.lock().unwrap() = "primary".into();
    *state.initialized.lock().unwrap() = true;
}

#[tauri::command]
fn backend_status() -> BackendStatus {
    BackendStatus { ready: true }
}

#[tauri::command]
async fn get_status(state: State<'_, AppState>) -> Result<Status, String> {
    ensure_initialized(&state).await;
    let pinned = !hosts::current_pin_ordered(&system_hosts()).is_empty();
    Ok(snapshot_status(&state, pinned, ""))
}

#[tauri::command]
fn get_candidates(state: State<'_, AppState>) -> Vec<Candidate> {
    state.last_candidates.lock().unwrap().clone()
}

#[tauri::command]
fn start_scan(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    // 取消已有扫描
    if let Some(tok) = state.cancel.lock().unwrap().take() {
        tok.cancel();
    }
    let token = CancellationToken::new();
    *state.cancel.lock().unwrap() = Some(token.clone());

    let domains = default_domains();
    let params = scan::ScanParams::default();

    tauri::async_runtime::spawn(async move {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<scan::ScanEvent>();
        let emit_handle = app.clone();
        let token_for_emit = token.clone();

        let scan_task = tauri::async_runtime::spawn(scan::run_scan(
            domains.clone(),
            params,
            token.clone(),
            tx,
        ));

        let mut emitted: HashMap<String, Candidate> = HashMap::new();
        while let Some(ev) = rx.recv().await {
            if token_for_emit.is_cancelled() {
                break;
            }
            let _ = emit_handle.emit(
                "scan:progress",
                ScanProgress { done: ev.tested_ips, total: ev.total_ips },
            );
            for r in ev.accepted {
                if r.blocked != 0 {
                    continue;
                }
                let key = r.ip.to_string();
                if !emitted.contains_key(&key) {
                    let c = Candidate {
                        id: format!("{key}#0"),
                        ip: key,
                        colo: r.colo,
                        p50: r.p50.round(),
                        p95: r.p95.round(),
                    };
                    emitted.insert(c.ip.clone(), c.clone());
                    let _ = emit_handle.emit("scan:candidate", c);
                }
            }
        }
        let _ = scan_task.await;

        if token.is_cancelled() {
            return;
        }

        // 写前校验：只对前 12 个候选做证书 + 服务双闸门校验（与上游只对入选名额做校验一致），
        // 已通过校验的排前，未能即时验证的保留在后，避免列表被清空。
        let mut ordered: Vec<Candidate> = emitted.into_values().collect();
        ordered.sort_by(|a, b| a.p50.partial_cmp(&b.p50).unwrap_or(std::cmp::Ordering::Equal));
        ordered.truncate(12);

        let domain_list = domains.clone();
        let mut verified: Vec<Candidate> = Vec::new();
        let mut unverified: Vec<Candidate> = Vec::new();
        let mut stream = stream::iter(ordered)
            .map(|c| {
                let domain_list = domain_list.clone();
                let token = token.clone();
                async move {
                    if token.is_cancelled() {
                        return (c, false);
                    }
                    let core = vec![
                        "open-design.ai".to_string(),
                        "cloudflare.com".to_string(),
                    ];
                    let ok = scan::verify_for_hosts(&c.ip, &core).await.is_ok()
                        || scan::verify_for_hosts(&c.ip, &domain_list[..1.min(domain_list.len())]).await.is_ok();
                    (c, ok)
                }
            })
            .buffer_unordered(6);
        while let Some((c, ok)) = stream.next().await {
            if ok {
                verified.push(c);
            } else {
                unverified.push(c);
            }
            if token.is_cancelled() {
                return;
            }
        }
        verified.sort_by(|a, b| a.p50.partial_cmp(&b.p50).unwrap_or(std::cmp::Ordering::Equal));
        unverified.sort_by(|a, b| a.p50.partial_cmp(&b.p50).unwrap_or(std::cmp::Ordering::Equal));
        verified.extend(unverified);

        if let Some(st) = app.try_state::<AppState>() {
            for c in &verified {
                st.known.lock().unwrap().insert(
                    c.ip.clone(),
                    Line { ip: c.ip.clone(), colo: c.colo.clone(), p50: c.p50, p95: c.p95 },
                );
            }
            *st.last_candidates.lock().unwrap() = verified.clone();
            *st.cancel.lock().unwrap() = None;
        }

        let _ = emit_handle.emit("scan:progress", ScanProgress { done: 1, total: 1 });
        let _ = emit_handle.emit("scan:done", verified);
    });

    Ok(())
}

#[tauri::command]
fn cancel_scan(state: State<'_, AppState>) -> Result<(), String> {
    if let Some(tok) = state.cancel.lock().unwrap().take() {
        tok.cancel();
    }
    Ok(())
}

/// 应用选中的 IP 到指定槽位并写入 hosts（UAC 提权）+ 重置网络缓存。
#[tauri::command]
async fn assign_line(slot: String, ip: String, state: State<'_, AppState>) -> Result<Status, String> {
    ensure_initialized(&state).await;
    let target_slot = if slot == "backup" { "backup" } else { "primary" };
    let cached_line = { state.known.lock().unwrap().get(&ip).cloned() };
    let line = match cached_line {
        Some(l) => l,
        None => build_line(&ip).await,
    };

    // 先过安全闸门再提权写 hosts，避免弹完 UAC 才发现 IP 不可用
    scan::verify_for_hosts(&ip, &default_domains()).await?;

    set_slot_line(&state, target_slot, line.clone());
    *state.active.lock().unwrap() = target_slot.to_string();

    // 生效槽位 IP 写第一位；另一槽位的 IP 若也存在则作为冗余写在后面（同样先过校验）
    let other_slot = if target_slot == "primary" { "backup" } else { "primary" };
    let mut ips = vec![ip.clone()];
    if let Some(other) = slot_line(&state, other_slot) {
        if !other.ip.is_empty() && other.ip != ip && scan::verify_for_hosts(&other.ip, &default_domains()).await.is_ok() {
            ips.push(other.ip);
        }
    }

    let res = elevate::run_hosts_plan("apply", &ips, None)?;
    if !res.ok {
        return Err(res.message);
    }

    // 回读校验：确认生效 IP 已进 hosts 并刷新缓存
    let pinned_list = hosts::current_pin_ordered(&system_hosts());
    if pinned_list.first().map(|s| s.as_str()) != Some(ip.as_str()) {
        return Err(format!(
            "hosts 写入后回读不一致（当前 hosts 主用为 {:?}）",
            pinned_list.first()
        ));
    }

    Ok(snapshot_status(&state, true, &res.message))
}

/// 切换主/备：若目标槽位已有 IP，则提权把它写入 hosts 使其真正生效。
#[tauri::command]
async fn set_active_line(slot: String, state: State<'_, AppState>) -> Result<Status, String> {
    ensure_initialized(&state).await;
    let target_slot = if slot == "backup" { "backup" } else { "primary" };
    if *state.active.lock().unwrap() == target_slot {
        let pinned = !hosts::current_pin_ordered(&system_hosts()).is_empty();
        return Ok(snapshot_status(&state, pinned, ""));
    }
    if let Some(line) = slot_line(&state, target_slot) {
        if !line.ip.is_empty() {
            scan::verify_for_hosts(&line.ip, &default_domains()).await?;
            let res = elevate::run_hosts_plan("apply", &[line.ip.clone()], None)?;
            if !res.ok {
                return Err(res.message);
            }
            let pinned_list = hosts::current_pin_ordered(&system_hosts());
            if pinned_list.first().map(|s| s.as_str()) != Some(line.ip.as_str()) {
                return Err("切换后 hosts 未生效".into());
            }
        }
    }
    *state.active.lock().unwrap() = target_slot.to_string();
    let pinned = !hosts::current_pin_ordered(&system_hosts()).is_empty();
    Ok(snapshot_status(&state, pinned, ""))
}

/// 回滚：删除 hosts 中的 CLOUDFLARE-PIN 托管段并刷新 DNS。
#[tauri::command]
async fn revert_hosts(state: State<'_, AppState>) -> Result<Status, String> {
    let res = elevate::run_hosts_plan("revert", &[], None)?;
    if !res.ok {
        return Err(res.message);
    }
    // 回滚后用当前实际解析的 IP 刷新显示
    let dns = scan::resolve_domain("open-design.ai").await;
    if let Some(first) = dns.first() {
        let line = build_line(first).await;
        *state.primary.lock().unwrap() = line.clone();
        *state.active.lock().unwrap() = "primary".to_string();
    }
    *state.backup.lock().unwrap() = None;
    Ok(snapshot_status(&state, false, &res.message))
}

#[tauri::command]
async fn flush_network_cache() -> Result<(), String> {
    elevate::flush_dns_real()
}

#[tauri::command]
async fn set_monitor(on: bool, state: State<'_, AppState>) -> Result<Status, String> {
    *state.monitor.lock().unwrap() = on;
    let pinned = !hosts::current_pin_ordered(&system_hosts()).is_empty();
    Ok(snapshot_status(&state, pinned, ""))
}

/// 持续监控开启时由前端定时调用：实测当前生效 IP 的延迟并更新显示。
#[tauri::command]
async fn refresh_latency(state: State<'_, AppState>) -> Result<Status, String> {
    ensure_initialized(&state).await;
    let active_slot = state.active.lock().unwrap().clone();
    if let Some(line) = slot_line(&state, &active_slot) {
        if !line.ip.is_empty() {
            let (p50, p95) = scan::quick_measure(&line.ip, "open-design.ai").await;
            let mut updated = line.clone();
            updated.p50 = p50.round();
            updated.p95 = p95.round();
            set_slot_line(&state, &active_slot, updated);
        }
    }
    let pinned = !hosts::current_pin_ordered(&system_hosts()).is_empty();
    Ok(snapshot_status(&state, pinned, ""))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkEnv {
    /// 系统 DNS 返回的 Fake-IP（如 198.18.x），说明代理 TUN 正在接管解析。
    pub fake_ips: Vec<String>,
    pub real_ips: Vec<String>,
}

#[tauri::command]
async fn get_network_env() -> NetworkEnv {
    NetworkEnv {
        fake_ips: scan::detect_fake_ip_dns(),
        real_ips: scan::resolve_domain("open-design.ai").await,
    }
}

pub fn run() {
    tauri::Builder::default()
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![
            backend_status,
            get_status,
            get_candidates,
            start_scan,
            cancel_scan,
            set_active_line,
            assign_line,
            revert_hosts,
            flush_network_cache,
            set_monitor,
            refresh_latency,
            get_network_env
        ])
        .run(tauri::generate_context!())
        .expect("启动 Tauri 应用失败");
}
