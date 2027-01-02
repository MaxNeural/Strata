# Strata v0.5.3 界面预览

[项目首页](../README.md) · [使用指南](./USAGE.md) · [下载便携版](https://github.com/MaxNeural/Strata/releases/latest)

下面是 Strata 用[模拟窗口和示例账号](../src/tests.rs)绘制的界面。图中的账号、快捷键和进程号仅供演示。实际使用中，右侧的聊天内容由你安装的客户端显示。

## 找到聊天窗口

如果微信和钉钉都已登录，首页会告诉你找到了几个窗口。选「一键接入」收纳全部，或用「选择账号」挑出这次要用的窗口。

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../previews/candidates-dark.png">
  <img src="../previews/candidates.png" width="780" alt="首页发现两个可接入窗口，提供一键接入和选择账号">
</picture>

[首次打开](../previews/home-light.png) · [添加账号](../previews/add.png) · [正在等待登录](../previews/waiting.png) · [钉钉超时重试](../previews/retry-launch.png)

## 区分工作和个人账号

右键头像，选「修改备注与标识」。在保存前就能看到头像或备注首字的效果。图中的 Ctrl + Alt + J 是给工作账号单独设置的快捷键。

| 浅色 | 深色 |
| --- | --- |
| [![浅色账号编辑面板](../previews/account-settings.png)](../previews/account-settings.png) | [![深色账号编辑面板](../previews/account-settings-dark.png)](../previews/account-settings-dark.png) |

[查看账号右键菜单](../previews/account-menu.png) · [浅色侧栏收展过程](../previews/rail-light.png) · [深色侧栏收展过程](../previews/rail-dark.png)

## 在托盘查看未读

鼠标停在托盘图标上，即可看到接入账号的头像和备注。图中「工作」有 17 条未读，「个人」只有红点。点账号可以切换过去，点「暂不处理」保留未读并停止本轮闪烁。

| 浅色 | 深色 |
| --- | --- |
| ![浅色未读浮层，按账号区分数字和红点](../previews/tray-light.png) | ![深色未读浮层，按账号区分数字和红点](../previews/tray-dark.png) |

[单账号](../previews/tray-single.png) · [长备注与 99+](../previews/tray-counts-long.png) · [100% 缩放](../previews/tray-single-100.png) · [125% 缩放](../previews/tray-single-125.png) · [150% 缩放](../previews/tray-single-150.png)

## 调整常用设置

主题、账号侧栏、未读检测、开机启动、自动接入和全局快捷键放在第一页。想调整关闭按钮或托盘图标，点「窗口行为」。想确认当前版本，点「关于」。

| 浅色 | 深色 |
| --- | --- |
| [![常用设置浅色版](../previews/settings-light.png)](../previews/settings-light.png) | [![常用设置深色版](../previews/settings.png)](../previews/settings.png) |

[跟随系统](../previews/settings-system.png) · [尚未保存的修改](../previews/settings-pending.png) · [窗口行为](../previews/keys.png) · [版本与本地升级](../previews/about-light.png)

## 找回一个窗口

打开「设置 → 窗口管理」。多个窗口名称相同时，可以按平台和进程号区分，或先点「定位」确认。下图演示了权限不同、接入失败和独立运行三种状态。

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../previews/management-list-dark.png">
  <img src="../previews/management-list.png" width="780" alt="窗口管理按进程号列出可定位的窗口，并显示提权、重试或接入操作">
</picture>

[接入与恢复说明](./USAGE.md#第一次接入) · [常见问题](./USAGE.md#常见问题)
