use std::io::{self, BufRead, Write};

use jimi_serial_prototype::ipc;
use serde_json::{json, Value};

fn tool(
    name: &str,
    description: &str,
    properties: Value,
    required: &[&str],
    read_only: bool,
) -> Value {
    json!({ "name": name, "description": description, "inputSchema": { "type": "object", "properties": properties, "required": required, "additionalProperties": false },
        "annotations": { "readOnlyHint": read_only, "destructiveHint": name == "flash_start", "openWorldHint": false } })
}

fn tools() -> Value {
    json!({"tools": [
        tool("devices_list", "列出本机芯工坊设备、串口状态和已授权目标。", json!({}), &[], true),
        tool("firmware_import", "将本机 BIN 或带清单的 ZIP 导入芯工坊暂存，返回 image ID。", json!({"path":{"type":"string","description":"本机固件的绝对路径"}}), &["path"], false),
        tool("flash_start", "烧录到桌面端已经授权的串口和 Base MAC。成功会恢复同设备监控。立即返回任务 ID，使用 flash_status 查询。", json!({"port":{"type":"string"},"mac":{"type":"string"},"image":{"type":"string"},"offset":{"type":"string","description":"单 BIN 写入地址，例如 0x20000，ZIP 使用清单"}}), &["port","mac","image"], false),
        tool("flash_status", "按 flash_start 返回的任务 ID 读取对应设备的进度、校验结果、报告路径和恢复后的监控会话。", json!({"id":{"type":"integer","minimum":1}}), &["id"], true),
        tool("logs_position", "读取本机监控状态、会话 ID、最新序号和日志路径。响应只含元数据。", json!({"port":{"type":"string"}}), &["port"], true),
    ]})
}

fn handle(request: Value) -> Option<Value> {
    let id = request.get("id")?.clone();
    let result = match request["method"].as_str() {
        Some("initialize") => {
            json!({"protocolVersion":request["params"]["protocolVersion"].as_str().unwrap_or("2025-06-18"),
            "capabilities":{"tools":{}}, "serverInfo":{"name":"jimi-studio","version":env!("CARGO_PKG_VERSION")},
            "instructions":"桌面端独占串口。仅对明确由用户指定并在桌面端授权的 Base MAC 烧录。烧录失败后先读取失败阶段；不得自动再次写入。日志文件和任务报告只保存在本机。"})
        }
        Some("ping") => json!({}),
        Some("tools/list") => tools(),
        Some("tools/call") => {
            let evidence = ipc::call(
                &json!({"tool": request["params"]["name"], "arguments": request["params"].get("arguments").cloned().unwrap_or(json!({}))}),
            );
            match evidence {
                Ok(value) => {
                    json!({"content":[{"type":"text","text":value.to_string()}],"structuredContent":value})
                }
                Err(error) => {
                    json!({"content":[{"type":"text","text":error.to_string()}],"isError":true})
                }
            }
        }
        _ => {
            return Some(
                json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Method not found"}}),
            )
        }
    };
    Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
}

fn main() -> io::Result<()> {
    let mut stdout = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let response = match serde_json::from_str::<Value>(&line) {
            Ok(request) => handle(request),
            Err(_) => Some(
                json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}}),
            ),
        };
        if let Some(response) = response {
            writeln!(stdout, "{response}")?;
            stdout.flush()?;
        }
    }
    Ok(())
}
