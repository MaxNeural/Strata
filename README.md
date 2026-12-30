<p align="center">
  <img src="./previews/Strata-256.png" width="84" height="84" alt="Strata 双层气泡图标">
</p>

<h1 align="center">Strata</h1>

<p align="center">在一个窗口里切换微信、企业微信和钉钉。</p>

<p align="center"><strong>Windows 11 x64</strong> · v0.4.4 · MIT</p>

**[下载 Windows 11 便携版](https://github.com/MaxNeural/Strata/releases/download/v0.4.4/Strata-0.4.4-win64.zip)**　·　[查看最新发行版](https://github.com/MaxNeural/Strata/releases/latest)　·　[提建议或反馈问题](https://github.com/MaxNeural/Strata/issues/new/choose)

## 第一次使用

Strata 目前仅支持 **Windows 11 x64**。请先安装需要使用的聊天客户端，登录和收发消息仍由各客户端完成。

1. 打开本仓库的 **Releases**，在 **Assets** 下下载 `Strata-0.4.4-win64.zip`。旁边的 `Source code` 是给开发者的源码。
2. 把整个 ZIP 解压到一个固定文件夹，双击 `Strata.exe`。无需安装 Rust 或编译代码。
3. 选择「添加账号」，接入已经登录的聊天主窗口。多个窗口可用「一键接入」。按住 Shift 点击平台图标可手动指定客户端程序。
4. 在左侧切换账号。右键账号可以改备注、设快捷键，也可以选择「弹出」让它恢复为独立窗口。

**如何退出**　点右上角 × 默认会收至托盘。需要完全退出并恢复所有窗口时，请选择「设置 → 退出应用」。

![Strata 添加账号界面，支持微信、企业微信和钉钉](./previews/add.png)

## 常用功能

| 想做什么 | 操作 |
| --- | --- |
| 区分工作和个人账号 | 右键账号，设置备注、颜色、头像和独立呼出快捷键 |
| 快速找到新消息 | 选择「只看未读」，或将鼠标移到托盘图标查看各账号提醒 |
| 给聊天区留出空间 | 点击账号栏顶部的收展按钮，在紧凑与展开模式间切换 |
| 在后台快速呼出窗口 | 在「设置 → 窗口与键位」设置全局显示 / 隐藏快捷键 |

[查看账号设置](./previews/account-settings.png) · [浅色侧栏](./checks/rail-light-044.png) · [深色侧栏](./checks/rail-dark-044.png) · [托盘提醒](./previews/tray-dark.png) · [完整使用说明](./docs/USAGE.md)

## 兼容性与隐私

- Strata 用 Rust 和 Windows 原生 API 管理客户端窗口。三个客户端仍独立运行，能同时登录几个账号取决于各客户端。
- 未读提醒通过客户端已绘制的局部画面、窗口事件和托盘信号判断。客户端更新、缩放比例或免打扰设置都可能影响识别，请以客户端显示为准。
- Strata 不读取聊天数据库，不保存聊天画面。设置、备注和自定义图片路径保存在本机的 `%APPDATA%\Strata\settings.json`。本页截图使用模拟账号。
- 此版本未配置在线更新服务。请从本仓库的 [Releases](https://github.com/MaxNeural/Strata/releases) 获取新版。升级前请正常退出 Strata。详见[本地升级说明](./docs/USAGE.md#升级与回退)。

## 提建议和反馈问题

欢迎到 [Issues](https://github.com/MaxNeural/Strata/issues) 搜索已有讨论，或点击 [New issue](https://github.com/MaxNeural/Strata/issues/new/choose) 选择「功能建议」或「问题反馈」。反馈问题时，请尽量写明 Strata 版本、客户端版本、屏幕缩放和复现步骤。

**反馈是公开的。** 请遮住截图中的头像、聊天内容、二维码和账号信息。请勿上传个人配置文件。

## 开发与许可

开发者可以从[构建与测试](./docs/BUILDING.md)开始，查看[版本记录](./CHANGELOG.md)和[发布说明](./docs/RELEASING.md)。

Strata 采用 [MIT 许可证](./LICENSE)。[第三方依赖](./THIRD-PARTY-NOTICES.txt)保留各自的许可条款。微信、企业微信和钉钉的名称及标识归各自权利人所有。便携包不包含这些客户端。
