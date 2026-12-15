# open-design IP 优选 · Tauri 2 桌面界面

把 open-design IP 优选工具做成桌面界面。本阶段交付**界面**：扫描、结果、主/备线路切换、持续监控开关都已实现并可交互，数据来自仿真后端；Rust 侧保留同名命令空实现，接上真实扫描与写 hosts 即可，界面代码不用改。

## 运行

需要 Node 18+ 与 Rust（Tauri 2.13 依赖要求 rustc ≥ 1.92，工程已用 `rust-toolchain.toml` 固定到 stable）。

```bash
npm install
npm run tauri dev      # 桌面窗口（自动拉起 Vite）
npm run dev            # 仅前端，浏览器预览
npm run tauri build    # 打包，产物在 src-tauri/target/release/bundle/nsis/
```

## 自动打包

`.github/workflows/build.yml`：推送到 `main`、推送 `v*` 标签或手动触发时，在 `windows-latest` 上执行 `npm run tauri build`，上传 artifact（`open-design-ip-optimizer-windows`），并自动发布一个正式 Release（标签取 `v<tauri.conf.json 里的 version>`，标签已存在时覆盖该 Release 的安装包；推 `v*` 标签则以标签名为准）。PR 只构建、不发布。升级版本时改 `src-tauri/tauri.conf.json` 的 `version` 再推送即可得到新标签。

## 界面

- 左栏：当前线路的 p50 延迟（焦点）+ 主/备分段控件 + 「优选」「应用」。
- 右栏：扫描结果列表（IP / 机房 / p50 / p95）；点行只是选中（左侧出现强调色竖条），按「应用」才把选中的 IP 落到当前线路。
- 顶栏：持续监控开关。
- 「优选」= 扫描并选中第一名（不直接生效）；按「应用」才把选中的 IP 落到当前线路。没有待应用改动时「应用」禁用。
- 应用成功后自动重置网络缓存（Windows 下执行 `ipconfig /flushdns`），左下角短暂提示结果。

## 设计约束

色阶 4 阶 + 1 强调色，层次只用 1px 发丝线，全局无阴影、渐变、光晕与卡片嵌套；数字全部 `tabular-nums`；动效统一 `cubic-bezier(0.22, 1, 0.36, 1)`。令牌集中在 `src/styles/tokens.css`。

窗口 1200×760，最小 1040×640。

## 结构

```
src/
  styles/tokens.css   色阶、字阶、间距、缓动
  styles/app.css      布局与组件样式
  backend.ts          界面唯一依赖的后端接口
  mock.ts             仿真后端（浏览器预览用）
  ipc.ts              Tauri 命令封装，未就绪时自动降级到 mock
  hooks/              useScan 扫描状态机、useTween 数字补间
  components/         TopBar / FocalStatus / LineSegmented / OptimizeButton / MonitorSwitch / ResultList
src-tauri/            Tauri 2 骨架，命令为 TODO 空实现
scripts/              截图自查、布局实测、图标生成
```

## 自查

```bash
npm run dev           # 另开一个终端
npm run shots         # 渲染 @2x 截图并真实触发点击/拖拽，输出交互核对结果到 out/
node scripts/measure.mjs   # 尺寸、字体、对齐、溢出实测
```

## 备注

- 结果列表里出现的候选都已通过硬淘汰（p95 < 999ms）与证书、域名校验，因此不另设状态列。
- 后端阶段需要实现的命令：`backend_status`、`get_status`、`get_candidates`、`start_scan`、`cancel_scan`、`set_active_line`、`assign_line`、`set_monitor`，事件 `scan:progress`、`scan:candidate`、`scan:done`。
