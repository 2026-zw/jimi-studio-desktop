# 芯工坊串口工作台

在 Windows 上进入本目录运行 `pnpm install --frozen-lockfile` 和 `.\build.ps1`，然后打开 `target\desktop\release\芯工坊.exe`。运行需要 Microsoft Edge WebView2。[GitHub Releases](https://github.com/2026-zw/jimi-studio-desktop/releases) 提供 Windows 安装程序和便携 ZIP。选择非 C 盘的安装或解压目录。

桌面端启动时检查更新。「设置 → 软件更新」也可手动检查。点「下载更新」将新版安装包保存到下载目录并校验。点「安装并重启」才关闭芯工坊、在当前目录安装并重新启动。进行烧录时，等操作完成后再安装更新。旧版也可以先关闭芯工坊，再用发布页的安装程序升级到原安装目录。

监控默认使用 115200 bps。断开设备后可以为该串口设置波特率，重连时应用会使用保存的设置。端口打开后，监控页会显示最近一次接收时间。发送复位信号后，如果尚未收到数据，界面会提示等待。能核验 USB 序列号的设备支持「重连串口」，原会话文件会保留。终端可发送文本或 HEX，指定行结束符，按上下方向键查看当前设备的指令历史。切换端口后可以连接第二台，已有会话继续采集。「对照设备」可并排查看两台设备。点击断开只释放当前端口。

烧录先检查 Python、esptool 版本、固件文件及分段，预检通过后才暂停目标串口监控。按 Base MAC 核对实机，写入校验后恢复同一设备。进度和报告保存在本机。写入失败与恢复监控失败分别提示，恢复按钮只重连原设备。烧录使用 ESP-IDF 的 Python 和 esptool 4.x，可用 `JIMI_STUDIO_PYTHON` 指定 Python 路径。

在「烧录」选择「固件库」或「本地文件」。本地可以添加一个或多个 BIN，并为每个文件填写 4 KiB 对齐的十六进制地址。也可选择 ZIP，根目录中的 `jimi-manifest.json` 指定每个 BIN 的文件名及写入地址。

```json
{
  "parts": [
    { "file": "app.bin", "offset": "0x20000" }
  ]
}
```

清单中的地址仅为示例，实际地址以固件构建配置为准。没有清单时，可解压 ZIP 并直接添加各个 BIN。点击「开始烧录」后，应用自动核对目标和分段擦除范围，写入后逐段校验。

「接口测试」支持粘贴一条 cURL 后直接发送，也可以导入后编辑。桌面端发送真实的 HTTP 或 HTTPS 请求。「发送内容」显示实际交给 HTTP 客户端的方法、URL、请求头和请求体，响应区可切换查看响应体与响应头。响应体预览上限为 1 MiB。multipart 命令引用本地文件时，请在请求体中选择文件后再发送。

日志默认写入 `.jimi-serial/logs`，下载的固件默认保存到 `.jimi-serial/downloads`。可以在「设置」中改到非 C 盘的其他文件夹。日志目录变更对新会话生效。点击「日志位置」直接打开本次会话文件夹，暂无会话时打开日志根目录。会话文件路径可从「给 Agent 看」复制。

每个会话的文件名为 `serial.jsonl`，目录结构为「日志根目录 / COM 口 / 会话」。每条记录包含端口、会话内序号、带时区的采集时间和原始文本换行。窗口显示同一序号和本地时间，仅缓存近期日志。文本按 UTF-8 解码，界面按 `E`、`W`、`I`、`D`、`V` 区分级别，颜色不写入原始文件。

新会话目录以本机时间命名，例如 `20261211-142707`。同一秒已有会话时，依次追加 `-01`、`-02`。旧目录名仍支持读取和清理。

「清除日志」只清选中会话的显示。串口继续采集，已有日志仍可通过 Agent 或日志位置读取。「设置」中的历史日志清理按最后写入时间筛选，确认后删除匹配的历史会话，跳过正在采集的会话。

「导出文本」会把本次会话已保存的日志导出为 UTF-8 文本，位置由「设置 → 下载位置」决定。时间统一为北京时间，并保留序号和正文。导出会去掉 ANSI 颜色控制码和空白记录，序号仍可对照原始 JSONL。

在监控页打开「筛选」，可快速筛选当前显示。点「搜索本次会话」可从磁盘分页查完整日志，输入 `#序号` 可定位到某条记录，留空可浏览。每次搜索固定到当时的最新序号，重新搜索可包括新增记录。

在监控页选择设备，点击「给 Agent 看」并复制给本机 Agent。默认提示词让 Agent 从本次会话的第一条读到文件末尾，包含读取前新写入的记录。要限制起止序号，可点该设备旁的「指定范围」。双设备对照可分别设置范围。

从「API 文档 → 复制给 Agent」可复制一段带 [桌面端 Skill 链接](.agents/skills/jimi-studio-desktop/SKILL.md) 的提示词，粘贴后即可让 Agent 在线读取使用说明。

需要 Agent 导入和烧录时，保持桌面端打开，并在「给 Agent 看」中授权所选设备。Codex 可注册随包的标准输入输出 MCP 程序，例如 `codex mcp add jimi-studio -- E:\芯工坊\jimi-studio-agent.exe`。Agent 可在本机依次调用 `devices_list`、`firmware_import`、`flash_start` 和 `flash_status`。烧录成功后，可通过 `logs_position` 获取监控会话的路径和最新序号。MCP 和桌面端共用同一 Windows 本机管道，日志正文始终由本机日志文件保存，工具的日志定位结果只含元数据。

Agent 可使用同次构建生成的 `jimi-serial-logs.exe` 查看会话和读取日志。该工具只读取本机文件。`sessions` 返回带 `schema_version` 的 JSON，包括设备、启动时间、状态、`session_id` 和 `log_file`。`--port` 只选择当前目录下该端口正在采集的会话。需要补读历史会话时，使用 `sessions` 返回的 `log_file`。在目录切换后，可用 `--root` 指定之前的目录。

```powershell
.\jimi-serial-logs.exe sessions
.\jimi-serial-logs.exe --port COM12 --tail 30
.\jimi-serial-logs.exe 'E:\设备日志\COM12\会话目录' --tail 30
.\jimi-serial-logs.exe 'E:\设备日志\COM12\会话目录' --after 30
.\jimi-serial-logs.exe 'E:\设备日志\COM12\会话目录' --after 30 --through 80
.\jimi-serial-logs.exe 'E:\设备日志\COM12\会话目录' --after 0 --text
.\jimi-serial-logs.exe 'E:\设备日志\COM12\会话目录' --after 30 --follow
```

续读时将 `session_id` 和最后一个 `seq` 一起保存。不同会话的序号各自从 1 开始。`--after` 不包含已读的那一条，`--through` 包含最后一个指定序号。`--follow` 留在当前文件，按 Ctrl+C 结束。`--text` 输出北京时间纯文本，默认命令行输出为 JSONL。旧版没有会话元数据的日志仍可通过文件路径读取。

维护者可在构建成功后运行 `.\package.ps1` 生成版本化 Windows ZIP 和 SHA-256 文件。在有 NSIS 的 Windows 环境传入 `-MakeNsis makensis` 可同时生成安装包和校验文件。打包只收集程序、界面和必需资源。
