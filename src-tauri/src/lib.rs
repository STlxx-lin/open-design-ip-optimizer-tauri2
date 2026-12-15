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

/// 重置网络缓存：Windows 下执行 `ipconfig /flushdns`（不需要管理员权限）。
#[tauri::command]
fn flush_network_cache() -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        use std::process::Command;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        let output = Command::new("ipconfig")
            .arg("/flushdns")
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|err| format!("执行 ipconfig /flushdns 失败：{err}"))?;

        if output.status.success() {
            Ok(())
        } else {
            let detail = String::from_utf8_lossy(&output.stderr).trim().to_string();
            if detail.is_empty() {
                Err(format!("ipconfig /flushdns 退出码 {:?}", output.status.code()))
            } else {
                Err(detail)
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err("仅支持 Windows".into())
    }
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
            flush_network_cache,
            set_monitor
        ])
        .run(tauri::generate_context!())
        .expect("启动 Tauri 应用失败");
}
