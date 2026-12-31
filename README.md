# open-design IP 优选 · Tauri 2 桌面端

给 `open-design.ai` 优选 Cloudflare 边缘 IP 的 Windows 桌面工具（Tauri 2 + Rust + React）。算法与 hosts 处理规则对齐上游 [open-design-ip-optimizer](https://github.com/ft5191306/open-design-ip-optimizer) 的 `cf_pin.py`。**真实后端，无 mock 降级**（mock 仅用于纯浏览器预览与界面自查）。

## 真实功能与流程

- **优选**：只扫描并把按延迟选出的第一名高亮选中，不直接改系统。扫描过程分三段实时回填：
  1. TCP 443 粗筛（并发 96，2 次尝试 1s 超时）。
  2. 服务可用性预筛：对 `open-design.ai` 做真实 SNI HTTPS `/cdn-cgi/trace`，剔除返回 4xx / CF `error code: 1034` 的 IP（CF 不允许这些边缘服务该 zone）。
  3. 精测轮：对入围候选逐个测 5 个默认域名（`cloudflare.com`、`www.cloudflare.com`、`open-design.ai`、`www.open-design.ai`、`amr-link.open-design.ai`）的 HTTPS 首字节延迟，默认 20s 窗口、超时 1.5s 记 999ms；按上游规则 p95≥999 的降级排后、其余按 p50 均值升序。
- **候选池**：上游默认 `162.159.0.0/16`、`104.26.0.0/16` 之外，用 **DoH（阿里 / Cloudflare）** 查询 `open-design.ai` 当前真实 A 记录（绕过本机 Fake-IP DNS 污染），把其所属 `/16` 纳入候选——本机实测 `open-design.ai` 只在特定段（如 `104.21/16`）开放服务。
- **应用**：先对选中 IP 做证书链 + 主机名校验与域名服务确认（避免 CF 403/1034 错误页），再请求 **UAC 提权**写入 `C:\Windows\System32\drivers\etc\hosts` 中 `# >>> CLOUDFLARE-PIN ...` 托管段（标记与上游一致），随后由管理员子进程执行 `ipconfig /flushdns` 并回读校验 hosts 已生效。首次写入前自动备份原文件到 `hosts.bak`（之后永不覆盖），保留原编码、BOM 与换行；标记段不完整时拒绝写入。非提权失败（如取消 UAC）会在界面如实提示。
- **回滚**：当 hosts 中存在托管段时启用，提权删除托管段并执行 `ipconfig /flushdns`。`hosts.bak` 备份保留在系统目录。
- **监控**：开启后每 5s 实测当前线路延迟并刷新左侧数值（只测速展示，不擅自改线）。
- **主/备切换**：切到「备线路」若已配置过 IP，会请求提权把该 IP 写入 hosts 生效。

## 重要：代理 TUN 模式的影响

若系统开着 Mihomo / Clash 的 **TUN 模式（Fake-IP 段 198.18.x）**，界面右上角会提示「代理接管中，TUN 下 hosts 可能不生效」。此时所有到 Cloudflare 的连接被虚拟网卡路由到代理出口，hosts 不决定最终线路。要让优选 IP 真正生效，请关闭 TUN 模式（或对该域名设为 DIRECT 且关闭 Fake-IP）后再优选。

## 运行与打包

需要 Node 24+ 与 Rust stable（Tauri 2.13 依赖要求 rustc ≥ 1.92，工程以 `rust-toolchain.toml` 固定 stable）。

```bash
npm install
npm run tauri dev      # 开发运行
npm run tauri build    # 打包 NSIS 安装包：src-tauri/target/release/bundle/nsis/
```

辅助脚本：

```bash
node scripts/gen-icon.mjs   # 由标志图形生成应用图标 PNG/ICO
npm run shots               # 纯浏览器下界面自查（使用 mock，仅测 UI 状态）
```

## 自动打包与发布

`.github/workflows/build.yml`：推送 `main` / `v*` 标签 / 手动触发时在 `windows-latest` 打包，上传 artifact，并把 NSIS 安装包自动发布到正式 Release（标签取 `tauri.conf.json` 的 `version`，已存在则覆盖附件）。
