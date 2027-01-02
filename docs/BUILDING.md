# 从源码构建 Strata

面向 Windows 11 x64。只想使用应用时，请参考[首页的下载步骤](../README.md#第一次使用)。以下命令均在项目根目录的 64 位 PowerShell 中执行。

## 准备工具

本次验证使用 Rust 1.101.0 的 `x86_64-pc-windows-gnu` 工具链、LLVM-MinGW x64 UCRT 和 PowerShell 7。其他组合尚未复测。

1. 安装 [Rustup](https://rustup.rs/)。已有 Rust 的电脑可以为当前目录单独选择 Windows GNU 工具链。
2. 解压 [LLVM-MinGW](https://github.com/mstorsjo/llvm-mingw/releases) 的 Windows x64 UCRT 工具包，将其中的 `bin` 加入当前会话的 `PATH`。确保可以找到 `x86_64-w64-mingw32-windres.exe`。也可以将 `FW_WINDRES` 设为该程序的完整路径。
3. 首次构建时 Cargo 会按 `Cargo.lock` 下载依赖。依赖缓存完整时可以设置 `$env:CARGO_NET_OFFLINE = 'true'` 离线构建。

```powershell
rustup toolchain install stable-x86_64-pc-windows-gnu --component rustfmt --component clippy
rustup override set stable-x86_64-pc-windows-gnu
rustc -Vv
Get-Command cargo, x86_64-w64-mingw32-windres
```

如果使用便携工具链，根目录应有 `cargo\bin\cargo.exe`、`rustup\` 和 `llvm-mingw*\bin\`。可为 `build.ps1` 传入 `-ToolchainRoot`，或把 `STRATA_TOOLCHAIN_ROOT` 设置为该根目录。脚本只在构建期间调整自身进程的环境。

如果项目路径中包含中文，GNU 链接器有时无法写入中间文件。脚本会在路径仅含 ASCII 字符的系统临时目录下为本项目分配独立构建目录，最终文件仍写入指定位置。若临时路径也含中文且链接失败，可显式指定一个可写的英文目录作为 `CARGO_TARGET_DIR`。

## 构建和验证

```powershell
$out = '.\dist\0.5.5'
.\build.ps1 -Test -OutputDirectory $out
.\verify-release.ps1 -Directory $out -Package
```

脚本生成 `Strata.exe` 和 `Strata.exe.sha256`，运行独立的 `--self-test`，再由验证脚本核对产品资源、架构和摘要。`-Package` 将 EXE、摘要、项目许可证和第三方声明打包，逐项校验后生成 ZIP 的 SHA-256 文件。已有程序正在运行时，请选择另一个输出目录。

图标由 `build.rs` 从[矢量源文件](../previews/stacked-bubbles.svg)生成。0.5.5 还会在构建时调用 Windows 的字体渲染接口，生成未读数字和加号的识别模板。请在 Windows 上构建，字体和工具链差异可能影响产物摘要。`Strata.manifest` 和版本信息会随图标一起嵌入 EXE。默认不设置更新地址。

## 完整回归

在可以使用 Windows 桌面的会话运行，保持测试环境稳定。完整测试包含模拟窗口，桌面上可能短暂出现测试界面。

```powershell
.\build.ps1 -VerifyAll -OutputDirectory '.\dist\check'
.\build.ps1 -ClientCheck fixtures
.\build.ps1 -ClientCheck replay
```

- `-VerifyAll` 运行 rustfmt、Clippy、单元测试、模拟窗口集成测试和界面预览。它会重绘 `previews` 下的示例 PNG，测试进程编号和字体可能使图片出现差异。它会跳过真实更新服务器连通性检查。侧栏五帧图可用 `.\build.ps1 -ClientCheck 'mounted_checks::slide_checks::rail_preview'` 单独生成。
- `fixtures` 仅操作测试程序创建的窗口。`replay` 读取 `checks` 中的三份合成数据，验证内存保护逻辑。文件名沿用测试约定，数据是人工设置的低内存、连续增长和正常波动场景，未附带真实进程采样。
- `live-check` 中还有交互测试。部分测试会移动或接入真实客户端，运行前请阅读[测试命令说明](./TESTING.md)。不要在真实桌面上对所有功能无差别执行 `--include-ignored`。
- 应用不会自动将测试资料发送到网络。若需要[验证发布清单](./RELEASING.md)，请显式配置测试目录或服务器。

## 主要文件

| 路径 | 用途 |
| --- | --- |
| `src/main.rs`、`src/host.rs`、`src/host/resize.rs` | 消息循环、窗口接入、缩放和还原 |
| `src/host/wechat.rs`、`src/theme.rs` | 微信边框测量、系统主题与手动模式 |
| `src/chrome.rs` | 原生工具栏布局、边缘和标题栏按钮 |
| `src/host/work.rs`、`src/host/work/map.rs` | 企微标题空白与原生按钮的鼠标区域 |
| `src/accounts.rs`、`src/badge.rs`、`src/budget.rs` | 账号管理、未读判断、内存保护 |
| `src/ui.rs`、`src/ui/`、`src/sidebar.rs`、`src/motion.rs` | 界面绘制、侧栏和动画 |
| `src/preferences.rs`、`src/config.rs` | 设置草稿、保存和配置迁移 |
| `src/digits/`、`src/digits.rs` | 构建期字形模板与运行期数字识别 |
| `src/releases.rs`、`src/upgrade.rs` | 可选的更新通道与本地升级 |
| `src/tests.rs`、`src/live.rs`、`src/live/` | 模拟窗口测试和手动检查 |
| `checks/`、`previews/` | 回放样例、辅助脚本、图标和模拟界面预览 |

提交改动前请检查 `git status`，避免带入个人配置、真实桌面截图和本机诊断结果。依赖版本变更时，请同步更新 `Cargo.lock` 和 `THIRD-PARTY-NOTICES.txt`。
