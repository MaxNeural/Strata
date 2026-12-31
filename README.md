![Strata · 在一个窗口里切换微信、企业微信和钉钉](./previews/strata-overview.svg)

<p align="center">
  <strong><a href="https://github.com/MaxNeural/Strata/releases/download/v0.5.0/Strata-0.5.0-win64.zip">下载 Strata v0.5.0 便携版</a></strong>
  &nbsp; · &nbsp; <a href="https://github.com/MaxNeural/Strata/releases/latest">最新发行版</a>
  &nbsp; · &nbsp; <a href="./docs/USAGE.md#升级与回退">从旧版升级</a>
  &nbsp; · &nbsp; <a href="./docs/PREVIEW.md">界面预览</a>
</p>

**Strata** 是一款为 Windows 11 x64 设计的聊天窗口管理器。比如你同时开着两个微信、一个企业微信和一个钉钉，可以把四个主窗口收到同一条侧栏里。给每个账号起个容易辨认的名字，再为最常用的那个设一个快捷键。

你仍在各自的客户端里登录、打字和收发文件。想把其中一个窗口挪到第二块屏幕上，右键账号，点「弹出窗口」就行。

## 第一次使用

1. **下载并解压** [Strata-0.5.0-win64.zip](https://github.com/MaxNeural/Strata/releases/download/v0.5.0/Strata-0.5.0-win64.zip) 到固定文件夹。双击 `Strata.exe` 即可运行，无需安装 Rust。
2. **打开聊天主窗口**。登录已安装的微信、企业微信或钉钉。Strata 默认由你选择接入哪些窗口，登录页、会议和文档会保持独立。
3. **点「一键接入」** 收纳已找到的主窗口。只想接入一部分，点「选择账号」。之后还可以从左侧「添加账号」。

> **升级后仍看到旧版？** Strata 同时只运行一个实例。点右上角 × 默认会收至托盘。请在旧版「设置 → 关于 → 本地升级」里选择解压出的新版 `Strata.exe`，保留同目录的 `Strata.exe.sha256`。[查看升级步骤和自启动检查](./docs/USAGE.md#升级与回退)

## 日常怎么用

| 想做的事 | 操作 |
| --- | --- |
| 快速分清两个微信 | 右键账号 → 修改备注与标识，选用头像、备注首字或本地图片。拖动账号即可排序。 |
| 直接打开工作账号 | 在该账号的「呼出快捷键」里录入组合键。全局的「显示 / 隐藏快捷键」在设置首页。 |
| 看谁有新消息 | 侧栏点「只看未读」，或把鼠标停在托盘图标上。识别到红点但读不到数字时，显示「新消息」。 |
| 给聊天区多留点空间 | 点击侧栏顶部的收展按钮。可在设置里切换浅色、深色或跟随系统，聊天软件保留自己的主题。 |
| 把所有窗口还原 | 右键 Strata 托盘图标 → 退出并恢复所有窗口。聊天客户端继续运行。 |

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="./previews/tray-dark.png">
    <img src="./previews/tray-light.png" width="300" alt="托盘未读浮层示例。工作账号有 17 条未读，个人账号有新消息但数量未知">
  </picture>
</p>

## v0.5.0 有哪些变化

- **接入进度看得见。** 首页会区分已发现窗口、等待登录和等待超时。钉钉主窗口还没出现时，可以取消等待或重新尝试。
- **常用设置放在同一页。** 改完点「完成」保存，也可以取消。快捷键冲突时保留原来的组合。
- **拖动和缩放少做重复绘制。** 侧栏只重画变化的部分，连续调整大小时合并请求，松手后再对齐客户端。

[完整版本记录](./CHANGELOG.md) · [性能实测与局限](./docs/PERFORMANCE.md) · [使用说明与常见问题](./docs/USAGE.md)

## 兼容性与隐私

- 便携包不含聊天客户端。能同时登录几个账号取决于各客户端。未读提醒受版本、窗口布局、缩放和免打扰影响，请以客户端为准。
- Strata 通过 Windows 原生窗口接口管理窗口，结合可访问性信息、窗口事件、托盘信号和局部像素识别头像与角标。不读取聊天数据库，不保存聊天画面，不代发消息。
- 设置、账号备注和自定义图片路径保存在 `%APPDATA%\Strata\settings.json`。这个发行包未配置在线更新服务，新版从本仓库的 [Releases](https://github.com/MaxNeural/Strata/releases) 获取。

## 反馈与开发

[反馈问题](https://github.com/MaxNeural/Strata/issues/new?template=01-bug.yml) · [提出建议](https://github.com/MaxNeural/Strata/issues/new?template=02-suggestion.yml) · [构建](./docs/BUILDING.md) · [测试](./docs/TESTING.md) · [发布](./docs/RELEASING.md)

反馈会公开。请写明版本、屏幕缩放和复现步骤，遮住头像、账号、聊天内容和二维码，不要上传个人配置文件。

项目采用 [MIT 许可证](./LICENSE)。[第三方依赖](./THIRD-PARTY-NOTICES.txt)保留各自的许可条款。微信、企业微信和钉钉的名称及标识归各自权利人所有。
