---
name: jimi-studio-desktop
description: Assist with Jimi Studio Desktop on Windows. Use when asked to read or compare local serial logs, import local ESP32 firmware, flash an authorized device, resume monitoring, or prepare cURL requests for Studio's API tester.
---

# 芯工坊桌面端

根据用户给出的任务选择串口日志、烧录或接口测试流程。阅读此说明本身不代表用户已授权上传、烧录、复位或发送串口命令。

## 查看串口日志

- 优先使用用户从监控页「给 Agent 看」复制的会话路径。若已接入本机 MCP，可用 `logs_position` 按串口获取路径与最新序号。
- 使用随应用发布的 `jimi-serial-logs.exe` 并传入确切的 `serial.jsonl` 路径。读日志正文可加 `--text`，输出北京时间、序号和无颜色控制码的文本。明确要求读取全部日志时，使用 `--after 0` 读到文件末尾。指定范围时，使用 `--after <起始序号减一> --through <结束序号>`。需要续读同一文件时，使用 `--after <最后已读序号>`。设备拔插或切换会话后先确认新路径，序号只在会话内有效。
- 用日志序号和采集时间标注异常。保留相邻日志和多行续行的上下文。日志采集由桌面端负责，Agent 读取本地文件即可。

## 导入固件、烧录与恢复监控

- 本机 MCP 使用随应用发布的 `jimi-studio-agent.exe`。如果用户要求接入且尚未注册，可按[项目说明](../../../README.md)登记可执行文件的实际路径。运行时保持桌面端打开。
- 用 `devices_list` 核对用户指定的 COM 口与 Base MAC，再用 `firmware_import` 暂存用户选定的 BIN 或 ZIP。导入在本机完成。
- 得到用户明确的烧录指令后，用 `devices_list` 确认已授权的目标。「给 Agent 看」默认授权所选设备，用户也可以撤销。用 `flash_start` 提交同一 COM 口、Base MAC 和暂存返回的镜像 ID。单 BIN 的写入地址来自固件构建产物。多段 ZIP 的根目录必须有 `jimi-manifest.json`，其中 `parts` 列出每个 BIN 的 `file` 和 `offset`。
- 多台设备可分别授权。查看 `devices_list.authorized_targets` 中每个 COM 口对应的 Base MAC，并为每台设备各提交一次 `flash_start`。不同 COM 口可同时烧录，同一个 COM 口须等当前任务完成。
- 用各次 `flash_start` 返回的 ID 调用 `flash_status`，分别查询写入校验、报告路径和监控恢复结果。身份不符时停止该任务。写入已校验但监控恢复失败时，报告两者的状态，可从桌面端单独恢复监控。之后用 `logs_position` 定位对应设备的新会话。

## 接口测试

- 根据桌面端「API 文档」准备可直接粘贴到「接口测试」的一条 cURL，标明所需参数和文件。用户提供的本机文件由其在请求编辑器中选择。
- 云端固件库写操作需要用户明确指定目标和操作。串口监控、日志分析、MCP 暂存和本机烧录流程使用本机数据。
