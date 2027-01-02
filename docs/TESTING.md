# 可选的 Windows 桌面检查

执行前请阅读[构建步骤](./BUILDING.md)。常规回归使用 `.\build.ps1 -VerifyAll`。如果只想测试三个模拟窗口，请运行 `.\build.ps1 -ClientCheck fixtures`。

**真实客户端测试会影响当前桌面。** 标有「临时接入」「真实」的项目会暂时接管已登录窗口，可能影响焦点、位置和当前会话的已读状态。请先从管理器中弹出目标窗口。只读观察需要保持接入。测试不登录账号、不代发消息。避免公开原始日志、配置和桌面截图。

| 本机复测命令 | 范围 |
|---|---|
| `.\build.ps1 -ClientCheck 'mounted_checks::acceptance::cycles'` | 模拟窗口切换 100 次、最小化还原 20 次，核对最终边界和弹出后的独立状态 |
| `.\build.ps1 -ClientCheck 'mounted_checks::acceptance::resize_lifecycle'` | 用响应缓慢的模拟窗口验证尺寸合并、切换和弹出后不再修改尺寸 |
| `.\build.ps1 -ClientCheck 'mounted_checks::surfaces::paint_budget'` | 在模拟窗口里对照全量与分区绘制、悬停更新、边缘缩放、最小化释放及五档缩放下的画面一致性 |
| `.\build.ps1 -ClientCheck 'mounted_checks::slide_checks::rail_cache'` | 复查缓存复用、角标更新、失效条件、空闲释放和立刻退出时保存状态 |
| `.\build.ps1 -ClientCheck 'mounted_checks::displays::switch_screens'` | 在实际显示器间移动模拟窗口。需要具有不同缩放比例的物理显示器 |
| `.\build.ps1 -ClientCheck 'mounted_checks::displays::real_screens' -Clients weixin,wecom,ding` | 临时接入真实客户端并移动到另一块屏幕，检查混合缩放下的坐标和还原。请先保存工作 |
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

### 微信边缘与钉钉头像

| 命令 | 检查范围 |
| --- | --- |
| `.\build.ps1 -ClientCheck 'mounted_checks::edges::mounted_edges'` | 观察已接入窗口的边缘与裁剪范围，测试时保持目标窗口可见 |
| `.\build.ps1 -ClientCheck 'mounted_checks::ding_portrait'` | 检查钉钉头像识别范围，避免混淆个人头像与企业图标 |

### 企微顶部拖动

| 命令 | 检查范围 |
| --- | --- |
| `.\build.ps1 -ClientCheck 'mounted_checks::work_header::controls'` | 独立模拟客户端。核对空白和控件的位置，按住期间记录偏移。需要测试窗在前台 |
| `.\build.ps1 -ClientCheck 'frame_checks::work_header_hits'` | 只读检查已接入企微的顶部区域 |
| `.\build.ps1 -ClientCheck 'frame_checks::work_drag'` | 先选中已接入的真实企微，再于 35 秒内从搜索框上方拖动整个窗口。只读比较外框、容器和企微的位置 |

在 PowerShell 中设置 `$env:STRATA_SUSTAINED='wecom'` 后运行 `.\build.ps1 -ClientCheck motion`，可在离屏模拟窗口连续移动和缩放前后检查相同的 10 个坐标。结束后用 `Remove-Item Env:STRATA_SUSTAINED` 清除本次设置。

## 验证本地升级

在两个新目录里分别解压上一版 0.5.4 和本次 0.5.5 便携包，先对照各发行页的 SHA-256 确认 ZIP，再执行以下命令。请保留两个 EXE 各自的 `Strata.exe.sha256`。

```powershell
$env:STRATA_PREVIOUS_EXE = (Resolve-Path -LiteralPath '.\dist\old\Strata.exe').Path
$env:STRATA_NEXT_EXE = (Resolve-Path -LiteralPath '.\dist\new\Strata.exe').Path
$env:STRATA_PREVIOUS_SHA = (Get-FileHash -LiteralPath $env:STRATA_PREVIOUS_EXE -Algorithm SHA256).Hash.ToLowerInvariant()
$env:STRATA_NEXT_SHA = (Get-FileHash -LiteralPath $env:STRATA_NEXT_EXE -Algorithm SHA256).Hash.ToLowerInvariant()
.\build.ps1 -ClientCheck 'upgrade::local_package_rollback'
```

[测试代码](../src/upgrade.rs)只在单独的临时目录里替换副本，覆盖模拟启动失败、恢复旧文件、成功升级、自检、更新校验文件和回退。它不会为当前桌面的账号执行升级。需要验证接入恢复时，请另行准备可以中断的测试会话。

## 本机资源采样

在 64 位 PowerShell 中运行 `.\checks\Measure-Strata.ps1 -Seconds 600`。默认每 2 秒记录一次启动时已存在的 Strata 和客户端进程，结果写到 `checks` 目录的新 CSV。用 `-ProcessIds` 限定本次采样的进程。关注 `sharedMiB`、`privateMiB` 与 `freeCommitMiB`。共享提交量和工作集是不同口径，不能相加当作物理内存占用。

`checks/resources.rs` 是可单独编译的进程资源计数器。在已配置好 Rust 的终端中运行 `rustc .\checks\resources.rs -o .\resources.exe`，再传入进程编号、一个新的 CSV 文件路径和采样秒数。用 `.\checks\Summarize-Strata.ps1 -InputPath '.\checks\样本文件名.csv'` 可按进程汇总采样结果。请将示例路径替换为实际文件名。原始文件有本机进程号和时间信息，请只在本机使用。
