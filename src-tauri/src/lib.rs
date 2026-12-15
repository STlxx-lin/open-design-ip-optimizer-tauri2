//! Tauri 外壳。
//!
//! 本阶段只提供界面所需的命令骨架：前端通过 `backend_status` 判断后端是否就绪，
//! 未就绪时自动降级到 `src/mock.ts` 的仿真数据。真实扫描、测速与写 hosts 逻辑
//! 在后端阶段接入，命令名保持不变。

use serde::Serialize;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BackendStatus {
    ready: bool,
}

#[tauri::command]
fn backend_status() -> BackendStatus {
    // TODO(后端阶段): 扫描器接入后改为 true，并实现下列命令。
    BackendStatus { ready: false }
}

#[tauri::command]
fn get_status() -> Result<serde_json::Value, String> {
    Err("后端尚未实现".into())
}

#[tauri::command]
fn get_candidates() -> Result<serde_json::Value, String> {
    Err("后端尚未实现".into())
}

#[tauri::command]
fn start_scan() -> Result<(), String> {
    Err("后端尚未实现".into())
}

#[tauri::command]
fn cancel_scan() -> Result<(), String> {
    Err("后端尚未实现".into())
}

#[tauri::command]
fn set_active_line(_slot: String) -> Result<(), String> {
    Err("后端尚未实现".into())
}

#[tauri::command]
fn assign_line(_slot: String, _ip: String) -> Result<(), String> {
    Err("后端尚未实现".into())
}

#[tauri::command]
fn set_monitor(_on: bool) -> Result<(), String> {
    Err("后端尚未实现".into())
}

pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            backend_status,
            get_status,
            get_candidates,
            start_scan,
            cancel_scan,
            set_active_line,
            assign_line,
            set_monitor
        ])
        .run(tauri::generate_context!())
        .expect("启动 Tauri 应用失败");
}
