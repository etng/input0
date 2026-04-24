# 输入设备感知与静音预检

## 状态：已完成 ✅

## 需求描述

解决两个直接影响可用性的问题：

1. **启动即感知当前录音设备**：应用需要在设置页 / 首页明确提示本次录音真正会使用哪个麦克风，而不是只展示配置值，避免用户插拔耳机后误录到远处设备。
2. **录音中静音预检**：按住快捷键录音时，如果当前设备持续没有有效输入，需要在录音阶段即时提醒；若用户松手时仍然没有任何有效输入，则直接中断 STT，避免出现 `.`、`我.` 这类无意义结果。

## 技术方案

### 1. 录音设备解析

- 在 `audio/capture.rs` 中新增“已解析输入设备”结构：
  - 区分 `configured` / `system_default` / `fallback_to_default`
  - 返回当前实际会被 `AudioRecorder` 使用的设备名
- 解析逻辑复用到：
  - `AudioRecorder::new()` 的真实录音设备选择
  - 新增 IPC `get_active_input_device`
- 当前端看到 `fallback_to_default` 时，明确提示“已从不可用设备回退到系统默认”

### 2. 静音预检

- `Pipeline` 新增录音阶段监测状态：
  - `recording_started_at`
  - `detected_input`
  - `no_input_warning_sent`
- 现有 `audio-level` 采样任务继续负责波形电平，同时增加：
  - 基于 RMS 的“有效输入”检测
  - 超过预警阈值且仍未检测到输入时，发送 `pipeline-warning`
- `stop_recording_sync()` 在停止录音后执行静音判定：
  - 长度超过阈值且整个录音阶段没有任何有效输入
  - 直接返回 `AppError::Audio(...)`
  - 不进入 STT / LLM / 粘贴链路

### 3. 前端提示

- `settings-store` 新增当前已解析输入设备状态
- 首页新增“当前输入设备”卡片，启动后即可看到真实录音源
- 设置页在输入设备选择器下方展示解析结果与回退状态
- Overlay 复用 `pipeline-warning`，区分：
  - `optimization_skipped`
  - `no_input_detected`

## 计划改动文件

| 文件 | 改动 |
|------|------|
| `src-tauri/src/audio/capture.rs` | 输入设备解析逻辑 + 当前实际设备查询 |
| `src-tauri/src/audio/tests.rs` | 设备解析单元测试 |
| `src-tauri/src/pipeline.rs` | 静音预检状态、warning 事件、无输入拦截 |
| `src-tauri/src/commands/audio.rs` | 新增 `get_active_input_device` IPC |
| `src-tauri/src/lib.rs` | 注册新 IPC 命令 |
| `src/stores/settings-store.ts` | 当前输入设备状态 + 加载逻辑 |
| `src/pages/Settings.tsx` | 启动时加载当前输入设备 |
| `src/components/HomePage.tsx` | 展示当前录音设备 |
| `src/components/SettingsPage.tsx` | 展示解析后的设备状态 |
| `src/hooks/useTauriEvents.ts` | 结构化 warning 事件 |
| `src/pages/Overlay.tsx` | 无输入 warning / error 映射 |
| `src/i18n/*` | 新增设备状态与无输入提示文案 |

## 验证结果

- `cargo test --lib`: 156 passed, 0 failed, 8 ignored ✅
- `pnpm build`: TypeScript 类型检查 + Vite 构建成功 ✅
- 编译 warnings：仍有既有的 `cocoa::base::{id, nil}` deprecation 警告，本次未扩散

## 手动验证要点

- 配置系统默认麦克风时，首页 / 设置页显示真实录音设备
- 配置已拔除设备时，状态展示 `fallback_to_default`
- 长按静音时，Overlay 在录音阶段出现无输入预警
- 无输入松手后，Pipeline 直接拦截，不进入 STT / LLM / 粘贴
