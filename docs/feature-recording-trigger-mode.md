# 录音触发模式

## 状态：已完成 ✅

## 需求描述

当前语音输入只支持“按住快捷键录音，松开后结束”。这在长句输入时容易造成按键负担，也会让部分用户误以为按下后会持续录音。

新增一个可持久化的录音触发模式设置：

1. `hold_to_record`：默认行为，按下开始，松开结束
2. `press_to_toggle`：按一次开始录音，再按一次结束并进入 STT / LLM / 粘贴流程

目标是保留当前默认交互，同时给需要免长按输入的用户一个明确可切换的选项。

## 技术方案

### 1. 配置持久化

- 在 `config::AppConfig` 中新增 `recording_trigger_mode`
- 缺省值为 `hold_to_record`
- 允许通过 IPC 配置读写与导入导出持久化

### 2. 快捷键回调路由

- 将全局快捷键 / Fn 监听统一路由到“按下边缘”和“松开边缘”处理器
- 根据当前触发模式决定行为：
  - `hold_to_record`：Pressed 开始，Released 结束
  - `press_to_toggle`：仅在 Pressed 上切换；Released 忽略
- 复用现有异常处理、overlay 生命周期、ESC 取消逻辑

### 3. 前端设置与文案

- 设置页新增“录音触发方式”选项
- 首页“使用方式”和快捷键提示根据当前模式切换文案
- 导入导出包含该设置，避免用户换机器后行为回退

## 计划改动文件

| 文件 | 改动 |
|------|------|
| `src-tauri/src/config/mod.rs` | 新增配置字段与默认值 |
| `src-tauri/src/config/tests.rs` | 配置默认值 / 读写 / update_field 测试 |
| `src-tauri/src/commands/config.rs` | 配置命令同步更新运行时触发模式 |
| `src-tauri/src/lib.rs` | 快捷键按下/松开路由支持两种录音触发模式 |
| `src-tauri/src/input/fn_monitor.rs` | 注释更新为支持可配置触发模式 |
| `src/stores/settings-store.ts` | 新增前端状态与持久化 |
| `src/components/SettingsPage.tsx` | 新增录音触发方式 UI |
| `src/components/HomePage.tsx` | 首页使用说明按模式切换 |
| `src/components/DataPage.tsx` | 导入导出新增该设置 |
| `src/i18n/*` | 新增模式文案 |

## 验证结果

- `cargo test --lib`
- `pnpm build`
- 手动验证：
  - `hold_to_record` 下保持现有行为不变
  - `press_to_toggle` 下按一次开始，再按一次结束
  - `Fn` 热键在两种模式下行为一致
  - 导入导出后模式仍能正确恢复

本次已完成：

- `cargo test --lib`: 157 passed, 0 failed, 8 ignored ✅
- `pnpm build`: TypeScript 类型检查 + Vite 构建成功 ✅

待继续通过开发版手动烟测两种触发模式的实际录音链路。
