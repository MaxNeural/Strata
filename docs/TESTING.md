# 可选的 Windows 桌面检查

执行前请阅读[构建步骤](./BUILDING.md)。常规回归使用 `.\build.ps1 -VerifyAll`。如果只想测试三个模拟窗口，请运行 `.\build.ps1 -ClientCheck fixtures`。

**真实客户端测试会影响当前桌面。** 标有「临时接入」「真实」的项目会暂时接管已登录窗口，可能影响焦点、位置和当前会话的已读状态。请先从管理器中弹出目标窗口。只读观察需要保持接入。测试不登录账号、不代发消息。避免公开原始日志、配置和桌面截图。

| 本机复测命令 | 范围 |
|---|---|
| `.\build.ps1 -ClientCheck survey` | 枚举可接入主窗，不读取消息正文 |
| `.\build.ps1 -ClientCheck motion` | 模拟空窗和三个受控窗口的连续拖动与缩放 |
| `.\build.ps1 -ClientCheck 'mounted_checks::slide_checks::slide'` | 三个受控窗口的收展帧间隔、位置、尺寸变化次数、反向点击和空窗状态。设置 `$env:STRATA_BENCH_PRIMARY='1'` 和 `$env:STRATA_TRACK_PAINT='1'` 可在主屏可见时检查模拟标记 |
| `.\build.ps1 -ClientCheck 'mounted_checks::slide_checks::rail_preview'` | 只用模拟数据生成浅色和深色的五帧对照图，检查底部命中区域 |
| `.\build.ps1 -ClientCheck 'mounted_checks::slide_checks::work_visibility'` | 模拟企微在屏幕外暂停绘制，检查透明区域内的数字变化、提醒和清零 |
| `.\build.ps1 -ClientCheck 'mounted_checks::slide_checks::real_slide' -Clients weixin,wecom,ding` | 在管理器正常退出后临时接入三个独立的真实窗口，核对收展对齐和还原结果 |
| `.\build.ps1 -ClientCheck 'mounted_checks::pinning'` | 对三个受控窗口施加偏移和尺寸变化，核对标题区、侧栏切换与自动回正 |
| `.\build.ps1 -ClientCheck 'mounted_checks::background'` | 后台消息模拟，检查左侧真实绘制、延迟与账号归属。设置 `$env:STRATA_BG_REPS='20'` 可运行 420 次变化 |
| `.\build.ps1 -ClientCheck 'mounted_checks::recover'` | 企微无刷新、局部绘制损坏、通知窗与最小化恢复，均使用模拟客户端 |
| `.\build.ps1 -ClientCheck 'mounted_checks::stale_rails'` | 三端模拟停止绘制，测试无事件补查、多次相同提示、数字变化和清零 |
| `.\build.ps1 -ClientCheck 'mounted_checks::real_pinning' -Clients weixin,wecom,ding` | 将三个独立的真实客户端临时接入测试窗，检查两种侧栏宽度、标题栏各处命中、移动、缩放、最大化还原和弹出。测试期间需保持测试窗在前台 |
| `.\build.ps1 -ClientCheck 'mounted_checks::passive'` | 只读对照运行中 Strata 的未读账号汇总和客户端导航栏角标状态。可用 `$env:STRATA_CHECK_SECONDS='60'` 指定时长，`$env:STRATA_CHECK_MS='420'` 指定采样间隔（毫秒） |
| `.\build.ps1 -ClientCheck latency` | 两个测试进程产生可控角标变化。先设 `$env:STRATA_BENCH_MS='auto'` 可走正式版调度，否则默认比较三档固定周期 |
| `.\build.ps1 -ClientCheck 'capture_checks::bounded_copies'` | 在两个受控窗口连续读取 4,096 次，核对前后台计数、强制绘制请求数和 GDI 资源释放 |
| `.\build.ps1 -ClientCheck 'capture_checks::idle_and_toggle'` | 使用正式消息循环验证闲置降频、关闭检测、快速开关、重新采集和无账号停表 |
| `.\build.ps1 -ClientCheck 'mounted_checks::rail_scale'` | 用当前微信窗口的缩放检查导航栏位置、头像和消息入口，只记录几何与是否可识别 |
| `.\build.ps1 -ClientCheck 'mounted_checks::pointer_drag'` | 在可见的模拟客户端上从顶部拖动一次，记录本测试窗收到的鼠标移动和最后的边界，成功后自动退出 |
| `.\build.ps1 -ClientCheck replay` | 用三份合成 CSV 检查低内存、持续增长和短时波动，不申请大块内存 |
| `.\build.ps1 -ClientCheck edit_focus` | 仅在两个测试进程中验证输入光标，运行时要让测试窗保持前台 |
| `.\build.ps1 -ClientCheck 'frame_checks::caption_cycle' -Clients weixin,wecom` | 临时接入，按截图尺寸核对边框和横线命中，测试三轮 Strata 最小化还原，结束后弹出 |
| `.\build.ps1 -ClientCheck 'frame_checks::inspect_frames'` | 只读检查运行中的 Strata 所托管的窗口状态、焦点和标题栏颜色 |
| `.\build.ps1 -ClientCheck 'frame_checks::inspect_overlay'` | 查看相关标题栏和附属窗口的归属及边界，排查遮挡 |
| `.\build.ps1 -ClientCheck roundtrip -Clients weixin,wecom,ding` | 临时接入实际客户端，切换、最小化并恢复 |
| `.\build.ps1 -ClientCheck client_motion -Clients weixin,wecom,ding` | 分开计时平移、连续缩放与额外强制重绘，检查暂停、松手、弹出后的尺寸和位置。事先设 `$env:STRATA_SUSTAINED='1'` 可切到分段长测，结束后用 `Remove-Item Env:STRATA_SUSTAINED` 取消 |
| `.\build.ps1 -ClientCheck ding_entry` | 实测钉钉入口，必要时启动已安装的钉钉 |
| `.\build.ps1 -ClientCheck interactive -Clients weixin,wecom` | 提供约 150 秒的手动输入测试，结束时恢复独立窗口 |

## 本机资源采样

在 64 位 PowerShell 中运行 `.\checks\Measure-Strata.ps1 -Seconds 600`。默认每 2 秒记录一次启动时已存在的 Strata 和客户端进程，结果写到 `checks` 目录的新 CSV。用 `-ProcessIds` 限定本次采样的进程。关注 `sharedMiB`、`privateMiB` 与 `freeCommitMiB`。共享提交量和工作集是不同口径，不能相加当作物理内存占用。

`checks/resources.rs` 是可单独编译的进程资源计数器。在已配置好 Rust 的终端中运行 `rustc .\checks\resources.rs -o .\resources.exe`，再传入进程编号、一个新的 CSV 文件路径和采样秒数。仅在本机使用这些采样结果。
