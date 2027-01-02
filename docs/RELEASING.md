# 发布 Strata

## GitHub Releases

只需在仓库创建发行版，用户即可下载 Windows 便携包。此方式不需要自建更新服务器。仓库默认只跟踪源码、文档和测试资源。

1. 核对 `Cargo.toml` 与 `Cargo.lock` 中 Strata 的版本。同步更新首页下载链接、使用说明、版本记录、问题模板和本文档的示例版本。复核依赖许可证并更新 `THIRD-PARTY-NOTICES.txt` 首行的产品版本，打包时会自动核对。
2. 在 Windows 11 x64 上按[构建说明](./BUILDING.md)配置好工具链，使用全新的输出目录。

```powershell
$out = '.\dist\0.5.3'
.\build.ps1 -VerifyAll -OutputDirectory $out
.\verify-release.ps1 -Directory $out -Package
```

3. [核对升级与回退](./TESTING.md#验证本地升级)，检查 `git diff --cached --check` 和暂存文件清单。仅提交模拟账号图，不包含个人配置、原始日志、真实窗口画面或可执行文件。提交并推送与构建对应的源码。创建 `v0.5.3` 标签并指向该提交。保持首页的下载链接与标签和附件文件名一致。
4. 在仓库的 Releases 中新建发行版，附上 `Strata-0.5.3-win64.zip` 与 `Strata-0.5.3-win64.zip.sha256`。发行说明应写明 Windows 11 x64、解压步骤和已知限制。GitHub 会同时提供该标签的源码存档。
5. 发布后，从仓库首页点击下载链接，核对附件的 SHA-256、文件内容和版本。若文件发生变化，请使用新版本号发布。

[GitHub 发行版操作说明](https://docs.github.com/zh/repositories/releasing-projects-on-github/managing-releases-in-a-repository)

## 可选的自有更新服务器

只使用 GitHub 分发便携包时可以跳过本节。若需要自动检查更新，将 HTTPS 目录写入**下一版**，并用本地升级或便携包分发一次。已经发出的无地址版本不能自行发现新服务器。后续版本继续使用同一个目录，就能从该服务检查和更新。

1. 使用具有有效 HTTPS 证书、可匿名读取静态文件的目录。下面的 `https://updates.example.com/strata/` 只是示例，请改成自己控制的地址。可指定端口，路径使用英文字母、数字、点、下划线和连字符。不要在地址中写用户名、密码、查询参数或临时令牌。
2. 在 `Cargo.toml` 里设置新版本，如 `0.5.4`。同步更新 `Cargo.lock` 中 Strata 自身的版本，保持构建时的 `--locked` 检查。下面的命令在项目根目录的 PowerShell 中执行，其中版本号应与项目一致。

```powershell
$version = '0.5.4'
$base = 'https://updates.example.com/strata/'
$out = Join-Path '.\dist' $version
.\build.ps1 -VerifyAll -UpdateBaseUrl $base -OutputDirectory $out
.\verify-release.ps1 -Directory $out -Package -PrepareUpdate
```

3. 只有 `updates` 目录下的文件需要提供给更新服务。先发布版本目录中的文件，用新的 `latest.json` 最后切换版本。清单应允许重新验证缓存，版本目录中的文件发布后不宜原地改写。

```text
strata/
├── latest.json
└── 0.5.4/
    ├── Strata.exe
    └── Strata.exe.sha256
```

4. 发布完成后可显式运行 `.\build.ps1 -OnlineTest -UpdateBaseUrl $base -OutputDirectory $out` 检查版本清单能否访问和解析。验证程序不上传文件。正式使用前可在测试电脑先核对手动检查、下载、确认重启和窗口恢复。保留旧文件以便回退。

## 更新范围

- [历史预留界面](../checks/channel-reserved-preview-044.png)来自 0.4.4 的离线测试。0.5.3 默认构建只提供[本地升级](../previews/about-light.png)。编译时传入地址后才显示自动检查开关和「检查更新」。启用后约在启动 30 秒时首次检查，之后每小时检查一次。设置红点只表示存在可升级的 Strata 版本。关闭自动检查后仍能手动检查。
- 不传 `-UpdateBaseUrl` 时，`build.ps1` 生成本地升级版。旧配置、外部项目的发布信息和上一次构建留下的环境变量无法给该脚本指定服务器。若直接使用 Cargo，可通过构建时环境变量 `STRATA_UPDATE_BASE_URL` 指定同一参数。
- `-PrepareUpdate` 生成的 `updates/latest.json` 中的摘要和大小与本次 EXE 对应。清单中的产品、平台和文件名固定为 `Strata`、`windows-x64` 和 `Strata.exe`。版本采用三段数字。客户端只从同一目录取得 `latest.json` 和 `<版本>/Strata.exe`，拒绝 HTTP 重定向和清单中另给的下载地址。
- 只有点击「立即更新」后才下载。程序核对大小、SHA-256、Windows x64 文件格式、产品名、原始文件名和版本，再让用户确认是否安装。清单最大 16 KiB，EXE 最大 48 MiB。文件摘要用于比对完整性，此版本未使用发布者数字签名。保护好服务器和发布权限。
