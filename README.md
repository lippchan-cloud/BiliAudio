# BiliAudio

把 B 站视频或合集保存为本地 **MP3 / M4A**。支持多 P、按范围选择、增量补集、暂停和重试。应用使用 Rust、Tauri 2 和 Vue 3，内置 yt-dlp 与 FFmpeg，无需另装 Python 或音视频工具。

## 下载与安装

[查看全部发布文件](https://github.com/lippchan-cloud/BiliAudio/releases/latest) · [中文操作手册](https://github.com/lippchan-cloud/BiliAudio/releases/latest/download/BiliAudio-Guide-zh-CN.pdf) · [SHA-256 校验](https://github.com/lippchan-cloud/BiliAudio/releases/latest/download/SHA256SUMS.txt)

| 系统 | 芯片或处理器 | 安装包 |
| --- | --- | --- |
| macOS 13 及以上 | Apple 芯片，M 系列 | [下载 ARM64 DMG](https://github.com/lippchan-cloud/BiliAudio/releases/download/v1.1.4/BiliAudio-1.1.4-macos-arm64.dmg) |
| macOS 13 及以上 | Intel Mac | [下载 x64 DMG](https://github.com/lippchan-cloud/BiliAudio/releases/download/v1.1.4/BiliAudio-1.1.4-macos-x64.dmg) |
| Windows 10 / 11 | Intel 或 AMD 64 位电脑 | [下载 x64 EXE](https://github.com/lippchan-cloud/BiliAudio/releases/download/v1.1.4/BiliAudio-1.1.4-windows-x64-setup.exe) |
| Windows 11 | ARM 处理器，例如 Snapdragon X | [下载 ARM64 EXE](https://github.com/lippchan-cloud/BiliAudio/releases/download/v1.1.4/BiliAudio-1.1.4-windows-arm64-setup.exe) |

**Mac**　在苹果菜单的「关于本机」查看芯片。双击 DMG，把 BiliAudio 拖入「应用程序」，从那里启动。应用使用临时签名，未经过 Apple 公证。

**Windows**　在「设置 → 系统 → 系统信息」中查看系统类型。运行对应的 EXE，按向导安装到当前账户。缺少 WebView2 时需要联网安装。应用和安装程序没有商业代码签名，系统可能提示未知发布者。

请从本仓库的 Releases 下载，使用 SHA256SUMS.txt 核对完整性。无需关闭系统保护。Windows 安装引导程序与应用的架构可以不同，构建会检查实际安装的主程序、FFmpeg、FFprobe 和 yt-dlp。

1.1.4 优先使用 Rust 直接获取可用音轨，遇到不支持的源再启动内置下载器。升级前先暂停任务并退出旧版，安装后在「下载队列」点「全部继续」。

正在处理的任务排在前面。顶部按本轮完成的曲目数统计进度。获取音轨和连接时显示动态条与已用时间，传输时显示容量和速度，已知总量时显示百分比。转码按音频时长单独计算。

![下载队列和进度条示意图，使用演示数据](docs/images/queue.png)

## 提取单曲或整个合集

1. 在「提取音频」粘贴视频链接、BV 号、短链或 UP 主的合集与系列页链接，点「解析」。
2. 勾选分集或选择全部。输入 <code>2-4,6</code> 可选中第 2、3、4、6 集。以后再粘贴同一列表，选择「仅未下载」即可补集。
3. 选择格式、码率和保存位置，点「开始下载」。在「下载历史」中播放或打开文件夹。

默认保存在系统音乐目录下的 BiliAudio 文件夹。转码不会提升原始音质。历史记录按输出目录、曲目、格式和码率识别已下载项，删除历史会失去对应的增量依据。恢复任务时能否续传取决于源站。

修改或清空输入会取消上次选集，请重新解析。搜索时只能操作单条任务，清除搜索后才可批量操作。清空历史前请核对记录数，本地音频会保留。

## 登录和使用范围

公开内容可先匿名解析。需要账号时，点右上角「登录 B 站」，打开 B 站官方登录页扫码，在手机上确认。请保持登录页打开，直到窗口自动关闭。验证成功后右上角显示头像和昵称。点开可查看 UID、等级与大会员标识，或刷新资料、切换账号。网络异常时可以重试，明确提示登录失效时请重新登录。若状态没有更新，回到主窗口点「等待登录确认」里的「已扫码，检查登录」。如果登录窗口已关闭且仍显示未登录，请重新打开登录页扫码。

默认仅本次会话有效，可选用 macOS 钥匙串或 Windows 凭据管理器。退出或切换账号会暂停任务，移除已记住的登录状态。下载时可能生成临时会话文件，正常结束后清理。不要把 Cookie、私人链接、账号信息或带鉴权参数的日志发到 Issues。

仅处理有权下载、转换的内容，遵守内容授权和平台规则。登录不会解锁账号无权访问的内容。遇到请求限制时请稍后手动继续。站点接口、地区和账号权限都可能影响可用性。

## 构建与测试

[构建流程](.github/workflows/packages.yml) 使用匹配架构的 macOS 和 Windows 运行器，发布前分别确认二进制架构、执行本地转码测试并验证安装包。前端使用 Node 22。桌面应用使用稳定版 Rust 和 Tauri 2。依赖版本见 package-lock.json 与 src-tauri/Cargo.lock。

- 在原生 Mac 上用 bash scripts/components.sh macos-arm64 或 macos-x64 构建工具。Windows 工具由 Linux x64 主机通过 LLVM-MinGW 交叉编译，参数改为 windows-x64 或 windows-arm64，然后将生成的 .build/components/目标/bin 复制至相同架构的 Windows 构建机的对应目录。
- 在对应主机安装 Tauri 系统依赖，运行 npm ci 和 python scripts/package.py。macOS 上可用 python3。结果写入 delivery 目录。Windows 构建脚本会在临时目录测试安装和卸载，请在干净的构建机执行。
- 在 src-tauri 目录中运行 cargo test --release --locked --features custom-protocol 执行本地测试。测试需要先准备好工具、内嵌手册和前端静态文件。联网验证命令为 cargo test --release --features custom-protocol public_preview -- --ignored --nocapture，仅请求公开元数据。另可将测试名替换为 public_audio_headers，检查 Rust 获取音轨响应头的路径。
- scripts/guide.py 使用 Playwright 与 Chrome 从 docs/guide.html 生成 PDF。应用使用内嵌的离线 HTML 手册。

组件来源、校验值和构建选项见 [组件说明](docs/components.txt)、[完整性校验脚本](scripts/sources.py) 和 [音频组件构建脚本](scripts/components.sh)。请在反馈问题时注明系统、架构和复现步骤。
