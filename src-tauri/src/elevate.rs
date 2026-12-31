//! Windows 提权执行 hosts 写入 / 回滚：
//! - 已是管理员：直接在本进程完成。
//! - 非管理员：用 ShellExecuteExW("runas") 以 UAC 拉起自身 `--cfpin-helper` 子命令，
//!   子进程只执行 hosts 写入并落结果 JSON，父进程等待退出码并读取结果。
//! - 临时测试可通过 hosts_file 指定 hosts 副本路径（默认系统 hosts）。

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Debug, Serialize, Deserialize)]
pub struct HelperPlan {
    pub action: String, // "apply" | "revert"
    pub ips: Vec<String>,
    pub domains: Vec<String>,
    pub hosts_file: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct HelperResult {
    pub ok: bool,
    pub message: String,
    pub mode: String,
}

static SEQ: AtomicU64 = AtomicU64::new(0);

#[cfg(target_os = "windows")]
pub fn is_admin() -> bool {
    unsafe { windows_sys::Win32::UI::Shell::IsUserAnAdmin() != 0 }
}

#[cfg(not(target_os = "windows"))]
pub fn is_admin() -> bool {
    false
}

pub fn flush_dns_real() -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let out = Command::new("ipconfig")
            .arg("/flushdns")
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("执行 ipconfig /flushdns 失败：{e}"))?;
        if out.status.success() {
            Ok(())
        } else {
            Err(format!("ipconfig /flushdns 退出码 {:?}", out.status.code()))
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err("仅支持 Windows".into())
    }
}

fn execute_plan(plan: &HelperPlan) -> HelperResult {
    let path = match &plan.hosts_file {
        Some(p) if !p.is_empty() => PathBuf::from(p),
        _ => crate::hosts::system_hosts_path(),
    };

    if plan.action == "apply" {
        if plan.ips.is_empty() {
            return HelperResult { ok: false, message: "没有可写入的 IP".into(), mode: String::new() };
        }
        match crate::hosts::apply_to_file(&path, &plan.ips, &plan.domains) {
            Ok(mode) => {
                if let Err(e) = flush_dns_real() {
                    return HelperResult {
                        ok: true,
                        message: format!("已写入 hosts，但刷新 DNS 失败：{e}"),
                        mode,
                    };
                }
                HelperResult { ok: true, message: "已写入 hosts 并重置网络缓存".into(), mode }
            }
            Err(e) => HelperResult { ok: false, message: e, mode: String::new() },
        }
    } else if plan.action == "revert" {
        match crate::hosts::revert_in_file(&path) {
            Ok(changed) => {
                let _ = flush_dns_real();
                if changed {
                    HelperResult { ok: true, message: "已移除 hosts 优选段并重置网络缓存".into(), mode: "revert".into() }
                } else {
                    HelperResult { ok: true, message: "hosts 中没有托管段，无需回滚".into(), mode: "noop".into() }
                }
            }
            Err(e) => HelperResult { ok: false, message: e, mode: String::new() },
        }
    } else {
        HelperResult { ok: false, message: format!("未知操作：{}", plan.action), mode: String::new() }
    }
}

/// 由 main 在识别到 `--cfpin-helper` 时调用（此时进程已具备写入权限）。
pub fn helper_main(plan_file: &str, result_file: &str) -> i32 {
    let res = match fs::read_to_string(plan_file) {
        Ok(text) => match serde_json::from_str::<HelperPlan>(&text) {
            Ok(plan) => execute_plan(&plan),
            Err(e) => HelperResult { ok: false, message: format!("解析计划失败：{e}"), mode: String::new() },
        },
        Err(e) => HelperResult { ok: false, message: format!("读取计划失败：{e}"), mode: String::new() },
    };
    let ok = res.ok;
    let _ = fs::write(result_file, serde_json::to_vec_pretty(&res).unwrap_or_default());
    if ok {
        0
    } else {
        1
    }
}

fn quote_arg(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\\\""))
}

pub fn run_hosts_plan(
    action: &str,
    ips: &[String],
    hosts_file: Option<&str>,
) -> Result<HelperResult, String> {
    let domains: Vec<String> = crate::hosts::DEFAULT_DOMAINS.iter().map(|s| s.to_string()).collect();
    let plan = HelperPlan {
        action: action.to_string(),
        ips: ips.to_vec(),
        domains,
        hosts_file: hosts_file.map(|s| s.to_string()),
    };

    let stamp = format!(
        "{}-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0)
    );
    let dir = std::env::temp_dir();
    let plan_path = dir.join(format!("cfpin-plan-{stamp}.json"));
    let res_path = dir.join(format!("cfpin-res-{stamp}.json"));

    fs::write(&plan_path, serde_json::to_vec_pretty(&plan).map_err(|e| e.to_string())?)
        .map_err(|e| format!("写入临时计划失败：{e}"))?;

    let result: Result<HelperResult, String> = if is_admin() || hosts_file.is_some() {
        // 已是管理员或作用于测试副本：直接子进程运行
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut cmd = Command::new(exe);
        cmd.arg("--cfpin-helper")
            .arg(&plan_path)
            .arg(&res_path)
            .arg("--no-window");
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let status = cmd.status().map_err(|e| format!("启动子进程失败：{e}"))?;
        read_helper_result(&res_path, status.success(), status.code())
    } else {
        run_elevated(&plan_path, &res_path)
    };

    let _ = fs::remove_file(&plan_path);
    let _ = fs::remove_file(&res_path);
    result
}

fn read_helper_result(
    res_path: &PathBuf,
    exited_ok: bool,
    code: Option<i32>,
) -> Result<HelperResult, String> {
    if let Ok(text) = fs::read_to_string(res_path) {
        if let Ok(r) = serde_json::from_str::<HelperResult>(&text) {
            if r.ok {
                return Ok(r);
            }
            return Err(r.message);
        }
    }
    if exited_ok {
        Err("写入子进程结束但未返回结果".into())
    } else {
        Err(format!("写入子进程失败（退出码 {:?}）", code))
    }
}

#[cfg(target_os = "windows")]
fn run_elevated(plan_path: &PathBuf, res_path: &PathBuf) -> Result<HelperResult, String> {
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError};
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
    use windows_sys::Win32::UI::Shell::{
        ShellExecuteExW, SHELLEXECUTEINFOW, SEE_MASK_NOCLOSEPROCESS,
    };

    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe_wide: Vec<u16> = std::ffi::OsStr::new(&exe).encode_wide().chain(Some(0)).collect();
    let verb: Vec<u16> = "runas".encode_utf16().chain(Some(0)).collect();
    let params = format!("--cfpin-helper {} {}", quote_arg(&plan_path.to_string_lossy()), quote_arg(&res_path.to_string_lossy()));
    let params_wide: Vec<u16> = params.encode_utf16().chain(Some(0)).collect();

    unsafe {
        let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS;
        info.lpVerb = verb.as_ptr();
        info.lpFile = exe_wide.as_ptr();
        info.lpParameters = params_wide.as_ptr();
        info.nShow = 0; // SW_HIDE

        if ShellExecuteExW(&mut info) == 0 {
            let err = GetLastError();
            if err == 1223 {
                return Err("已取消管理员授权（UAC），hosts 未改动。".into());
            }
            return Err(format!("无法请求管理员权限（错误码 {err}）"));
        }

        let handle = info.hProcess;
        if !handle.is_null() {
            // 最多等待 120 秒；超时则返回错误并关闭句柄
            let wait = WaitForSingleObject(handle, 120_000);
            if wait != 0 {
                CloseHandle(handle);
                return Err("等待提权写入超时（120s）".into());
            }
            let mut code: u32 = 1;
            let _ = GetExitCodeProcess(handle, &mut code);
            CloseHandle(handle);
            return read_helper_result(res_path, code == 0, Some(code as i32));
        }
        let _ = ptr::null::<u8>();
        Err("未能获取提权进程句柄".into())
    }
}

#[cfg(not(target_os = "windows"))]
fn run_elevated(_plan: &PathBuf, _res: &PathBuf) -> Result<HelperResult, String> {
    Err("当前仅支持 Windows".into())
}
