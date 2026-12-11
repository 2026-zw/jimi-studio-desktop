export const STUDIO_ORIGIN = 'https://iot.studio.jimitu.top';

export interface ApiParam {
  name: string;
  type: string;
  required: boolean;
  desc: string;
  default?: string;
  example?: string;
}

export interface ApiErrorCode {
  code: string;
  status: number;
  desc: string;
}

export interface ApiItem {
  id: string;
  name: string;
  method: 'GET' | 'POST' | 'PUT' | 'DELETE' | 'PATCH';
  path: string;
  category: string;
  desc: string;
  baseUrl?: string;
  contentType?: string;
  notes?: string[];
  headers?: ApiParam[];
  pathParams?: ApiParam[];
  queryParams?: ApiParam[];
  bodyParams?: ApiParam[];
  bodyExample?: string;
  responseExample?: string;
  responseParams?: ApiParam[];
  errorCodes?: ApiErrorCode[];
}

export const API_CATEGORIES = [
  '固件仓库与上传',
  '固件版本与维护',
  '平台与产品型号',
  '串口云端监控',
] as const;

export const API_ITEMS: ApiItem[] = [
  // 1. 固件仓库与上传
  {
    id: 'post-firmware-upload',
    name: '上传新固件',
    method: 'POST',
    path: '/studio/api/firmwares',
    category: '固件仓库与上传',
    desc: '向固件仓库上传新的固件文件（支持 .bin、.ufw、.fw 或包含多段分包的 .zip）。系统将自动计算 SHA-256 校验和并提取清单配置。',
    contentType: 'multipart/form-data',
    notes: [
      '单文件最大支持 50 MB。',
      'mode 支持三种：Full (整包出厂固件，起始偏移地址固定为 0x0)、OTA (应用升级包，写入地址必须大于 0)、多段 (多段分区固件，必须打包为 ZIP，且包含 jimi-manifest.json 或在 parts 参数中指定)。',
      '请求成功后返回 201 Created 以及完整的固件元数据记录。',
    ],
    headers: [
      { name: 'Content-Type', type: 'string', required: true, desc: 'multipart/form-data; boundary=...' },
    ],
    bodyParams: [
      { name: 'file', type: 'File (Binary)', required: true, desc: '固件二进制文件，支持 .bin, .ufw, .fw, .zip' },
      { name: 'product', type: 'string', required: false, desc: '关联产品或芯片型号（如 ESP32-S3、ESP32-C3 等）' },
      { name: 'name', type: 'string', required: false, desc: '固件显示名称（默认取上传文件名）' },
      { name: 'mode', type: 'string', required: false, desc: '固件模式：Full | OTA | 多段（默认 Full）' },
      { name: 'offset', type: 'string', required: false, desc: '烧录十六进制偏移地址（如 0x0、0x10000、0x20000）' },
      { name: 'parts', type: 'string (JSON)', required: false, desc: '多段固件的分段清单 JSON 字符串，例如 [{"name":"app.bin","offset":"0x10000"}]' },
      { name: 'remark', type: 'string', required: false, desc: '固件备注说明信息' },
    ],
    bodyExample: `// cURL 或 FormData 示例字段：
file: (binary .bin 文件)
product: "ESP32-S3"
name: "S3_Factory_v2.5.0"
mode: "Full"
offset: "0x0"
remark: "正式出厂整包固件"`,
    responseExample: `{
  "id": "fw-17412890-a1b2c",
  "name": "S3_Factory_v2.5.0",
  "product": "ESP32-S3",
  "mode": "Full",
  "offset": "0x0",
  "size": 1843200,
  "sha256": "4b5d2e3f8901a1b2c3d4e5f678901234567890abcdef1234567890abcdef1234",
  "originalName": "firmware-s3.bin",
  "downloadUrl": "/studio/api/firmwares/fw-17412890-a1b2c/download",
  "manifestUrl": "/studio/api/firmwares/fw-17412890-a1b2c/manifest",
  "createdAt": "2026-11-07T09:10:00.000Z"
}`,
    responseParams: [
      { name: 'id', type: 'string', required: true, desc: '系统分配的固件唯一主键 ID' },
      { name: 'name', type: 'string', required: true, desc: '固件显示名称' },
      { name: 'product', type: 'string', required: true, desc: '关联产品或芯片型号' },
      { name: 'mode', type: 'string', required: true, desc: '固件模式（Full / OTA / 多段）' },
      { name: 'offset', type: 'string', required: true, desc: '写入物理地址偏移量' },
      { name: 'size', type: 'integer', required: true, desc: '固件字节大小 (Bytes)' },
      { name: 'sha256', type: 'string', required: true, desc: '固件文件 SHA-256 完整性哈希' },
      { name: 'downloadUrl', type: 'string', required: true, desc: '固件二进制文件专属下载链接' },
      { name: 'manifestUrl', type: 'string', required: true, desc: '烧录清单 Manifest 数据接口' },
      { name: 'createdAt', type: 'string', required: true, desc: '上传时间 (ISO 8601)' },
    ],
    errorCodes: [
      { code: 'file_required', status: 400, desc: '未选择上传文件或文件扩展名不受支持' },
      { code: 'file_too_large', status: 413, desc: '上传文件体积超过 50 MB 限制' },
      { code: 'invalid_offset', status: 400, desc: 'OTA 模式下写入偏移地址必须大于 0' },
      { code: 'invalid_parts', status: 400, desc: '多段固件必须为 ZIP 且分段清单格式有误' },
    ],
  },
  {
    id: 'get-firmwares-list',
    name: '获取固件列表',
    method: 'GET',
    path: '/studio/api/firmwares',
    category: '固件仓库与上传',
    desc: '查询当前固件仓库中已发布的所有有效固件列表。支持按关键字和产品型号过滤，前端固件管理列表与在线烧录固件下拉框均调用此接口。',
    queryParams: [
      { name: 'keyword', type: 'string', required: false, desc: '搜索关键词，匹配名称、备注或原始文件名' },
      { name: 'product', type: 'string', required: false, desc: '按产品/芯片型号精准筛选' },
    ],
    responseExample: `[
  {
    "id": "fw-17412890-a1b2c",
    "name": "S3_Factory_v2.5.0",
    "product": "ESP32-S3",
    "mode": "Full",
    "offset": "0x0",
    "size": 1843200,
    "sha256": "4b5d2e3f8901a1b2c3d4e5f678901234567890abcdef1234567890abcdef1234",
    "originalName": "firmware-s3.bin",
    "downloadUrl": "/studio/api/firmwares/fw-17412890-a1b2c/download",
    "manifestUrl": "/studio/api/firmwares/fw-17412890-a1b2c/manifest",
    "createdAt": "2026-11-07T09:10:00.000Z",
    "updatedAt": "2026-11-07T09:10:00.000Z"
  }
]`,
  },
  {
    id: 'get-firmware-detail',
    name: '获取固件详情',
    method: 'GET',
    path: '/studio/api/firmwares/{id}',
    category: '固件仓库与上传',
    desc: '查询指定固件 ID 的详细元数据配置、文件大小、SHA-256 校验和以及分段信息。',
    pathParams: [
      { name: 'id', type: 'string', required: true, desc: '固件唯一主键 ID' },
    ],
    responseExample: `{
  "id": "fw-17412890-a1b2c",
  "name": "S3_Factory_v2.5.0",
  "product": "ESP32-S3",
  "mode": "Full",
  "offset": "0x0",
  "size": 1843200,
  "sha256": "4b5d2e3f8901a1b2c3d4e5f678901234567890abcdef1234567890abcdef1234",
  "originalName": "firmware-s3.bin",
  "downloadUrl": "/studio/api/firmwares/fw-17412890-a1b2c/download",
  "manifestUrl": "/studio/api/firmwares/fw-17412890-a1b2c/manifest",
  "createdAt": "2026-11-07T09:10:00.000Z"
}`,
    errorCodes: [
      { code: 'not_found', status: 404, desc: '未找到指定固件记录或已被移入回收站' },
    ],
  },
  {
    id: 'get-firmware-download',
    name: '下载固件文件',
    method: 'GET',
    path: '/studio/api/firmwares/{id}/download',
    category: '固件仓库与上传',
    desc: '直接获取并下载该固件的二进制文件流 (.bin / .zip)，响应头自动携带 Content-Disposition 文件名。',
    pathParams: [
      { name: 'id', type: 'string', required: true, desc: '固件唯一主键 ID' },
    ],
    responseExample: `// HTTP 200 OK
// Content-Type: application/octet-stream
// Content-Disposition: attachment; filename="firmware-s3.bin"
// [二进制文件流数据]`,
    errorCodes: [
      { code: 'not_found', status: 404, desc: '固件元数据记录不存在' },
      { code: 'file_missing', status: 410, desc: '服务端底层物理文件已丢失或损坏' },
    ],
  },
  {
    id: 'get-firmware-manifest',
    name: '获取固件清单 (Manifest)',
    method: 'GET',
    path: '/studio/api/firmwares/{id}/manifest',
    category: '固件仓库与上传',
    desc: '获取针对烧录工具（如 WebSerial Flasher、鹿戴马烧录工具或自动化烧录脚本）的固件清单，包含各分段的物理偏移量、下载链接与 SHA-256 哈希。',
    pathParams: [
      { name: 'id', type: 'string', required: true, desc: '固件唯一主键 ID' },
    ],
    responseExample: `{
  "id": "fw-17412890-a1b2c",
  "name": "S3_Factory_v2.5.0",
  "product": "ESP32-S3",
  "mode": "Full",
  "format": "single-binary",
  "container": {
    "file": "firmware-s3.bin",
    "url": "/studio/api/firmwares/fw-17412890-a1b2c/download",
    "size": 1843200,
    "sha256": "4b5d2e3f8901a1b2c3d4e5f678901234567890abcdef1234567890abcdef1234"
  },
  "parts": [
    {
      "file": "firmware-s3.bin",
      "url": "/studio/api/firmwares/fw-17412890-a1b2c/download",
      "offset": "0x0",
      "size": 1843200,
      "sha256": "4b5d2e3f8901a1b2c3d4e5f678901234567890abcdef1234567890abcdef1234"
    }
  ]
}`,
    errorCodes: [
      { code: 'not_found', status: 404, desc: '未找到指定固件' },
    ],
  },

  // 2. 固件版本与维护
  {
    id: 'patch-firmware-metadata',
    name: '更新固件元数据',
    method: 'PATCH',
    path: '/studio/api/firmwares/{id}',
    category: '固件版本与维护',
    desc: '修改固件的名称、备注、所属产品型号、写入模式或起始偏移地址，无需重新上传大体积文件。',
    contentType: 'application/json',
    pathParams: [
      { name: 'id', type: 'string', required: true, desc: '固件唯一主键 ID' },
    ],
    bodyParams: [
      { name: 'name', type: 'string', required: false, desc: '固件显示名称' },
      { name: 'product', type: 'string', required: false, desc: '所属产品型号（不能为空）' },
      { name: 'mode', type: 'string', required: false, desc: '写入模式（Full / OTA）' },
      { name: 'offset', type: 'string', required: false, desc: '烧录十六进制偏移地址（如 0x10000）' },
      { name: 'remark', type: 'string', required: false, desc: '固件备注说明' },
    ],
    bodyExample: `{
  "name": "S3_Factory_v2.5.1_Patch",
  "product": "ESP32-S3",
  "mode": "OTA",
  "offset": "0x20000",
  "remark": "修复网络连接超时重试问题"
}`,
    responseExample: `{
  "id": "fw-17412890-a1b2c",
  "name": "S3_Factory_v2.5.1_Patch",
  "product": "ESP32-S3",
  "mode": "OTA",
  "offset": "0x20000",
  "size": 1843200,
  "sha256": "4b5d2e3f8901a1b2c3d4e5f678901234567890abcdef1234567890abcdef1234",
  "originalName": "firmware-s3.bin",
  "downloadUrl": "/studio/api/firmwares/fw-17412890-a1b2c/download",
  "manifestUrl": "/studio/api/firmwares/fw-17412890-a1b2c/manifest",
  "updatedAt": "2026-11-07T09:15:00.000Z"
}`,
    errorCodes: [
      { code: 'product_required', status: 400, desc: '产品型号不能为空' },
      { code: 'replace_required', status: 400, desc: '切换单文件与多段模式时，请通过替换接口重新提交文件' },
      { code: 'invalid_offset', status: 400, desc: 'OTA 模式下写入地址必须大于 0' },
      { code: 'not_found', status: 404, desc: '固件不存在' },
    ],
  },
  {
    id: 'post-firmware-replace',
    name: '替换固件二进制文件',
    method: 'POST',
    path: '/studio/api/firmwares/{id}/replace',
    category: '固件版本与维护',
    desc: '保留固件原有的 ID 和历史引用，重新上传替换底层二进制文件并自动重算 SHA-256 和文件大小。',
    contentType: 'multipart/form-data',
    pathParams: [
      { name: 'id', type: 'string', required: true, desc: '固件唯一主键 ID' },
    ],
    bodyParams: [
      { name: 'file', type: 'File (Binary)', required: true, desc: '新固件文件 (.bin / .zip)' },
      { name: 'name', type: 'string', required: false, desc: '新固件名称' },
      { name: 'product', type: 'string', required: false, desc: '产品型号' },
      { name: 'mode', type: 'string', required: false, desc: '模式（Full / OTA / 多段）' },
      { name: 'offset', type: 'string', required: false, desc: '偏移地址' },
      { name: 'remark', type: 'string', required: false, desc: '备注说明' },
    ],
    bodyExample: `// cURL 或 FormData：
file: (新 binary .bin 文件)
name: "S3_Factory_v2.5.2_Hotfix"
remark: "热修复版本"`,
    responseExample: `{
  "id": "fw-17412890-a1b2c",
  "name": "S3_Factory_v2.5.2_Hotfix",
  "product": "ESP32-S3",
  "mode": "Full",
  "offset": "0x0",
  "size": 1845248,
  "sha256": "99ff11ee2233...",
  "originalName": "firmware-s3-hotfix.bin",
  "downloadUrl": "/studio/api/firmwares/fw-17412890-a1b2c/download",
  "manifestUrl": "/studio/api/firmwares/fw-17412890-a1b2c/manifest",
  "updatedAt": "2026-11-07T09:20:00.000Z"
}`,
  },
  {
    id: 'delete-firmware',
    name: '软删除固件 (移入回收站)',
    method: 'DELETE',
    path: '/studio/api/firmwares/{id}',
    category: '固件版本与维护',
    desc: '将固件从主仓库中隐藏并标记移入回收站，支持随时撤回恢复。',
    pathParams: [
      { name: 'id', type: 'string', required: true, desc: '固件唯一主键 ID' },
    ],
    responseExample: `{
  "id": "fw-17412890-a1b2c",
  "deletedAt": "2026-11-07T09:22:00.000Z"
}`,
    errorCodes: [
      { code: 'not_found', status: 404, desc: '固件不存在' },
    ],
  },
  {
    id: 'get-firmwares-trash',
    name: '获取回收站固件列表',
    method: 'GET',
    path: '/studio/api/firmwares/trash',
    category: '固件版本与维护',
    desc: '查询所有已被软删除的固件记录（回收站最多保留 50 条，超出将自动粉碎最早记录）。',
    responseExample: `[
  {
    "id": "fw-17412890-a1b2c",
    "name": "S3_Deprecated_v1.0",
    "product": "ESP32-S3",
    "deletedAt": "2026-11-07T09:22:00.000Z"
  }
]`,
  },
  {
    id: 'post-firmware-restore',
    name: '从回收站恢复固件',
    method: 'POST',
    path: '/studio/api/firmwares/{id}/restore',
    category: '固件版本与维护',
    desc: '将回收站中的指定固件还原到固件仓库主列表。',
    pathParams: [
      { name: 'id', type: 'string', required: true, desc: '固件唯一主键 ID' },
    ],
    responseExample: `{
  "id": "fw-17412890-a1b2c",
  "name": "S3_Deprecated_v1.0",
  "product": "ESP32-S3",
  "status": "restored"
}`,
    errorCodes: [
      { code: 'not_found', status: 404, desc: '该固件不在回收站中' },
    ],
  },
  {
    id: 'delete-firmware-permanent',
    name: '彻底粉碎删除固件',
    method: 'DELETE',
    path: '/studio/api/firmwares/{id}/permanent',
    category: '固件版本与维护',
    desc: '从服务器磁盘中彻底擦除物理文件与元数据记录，操作不可逆。',
    pathParams: [
      { name: 'id', type: 'string', required: true, desc: '固件唯一主键 ID' },
    ],
    responseExample: `{
  "ok": true,
  "id": "fw-17412890-a1b2c"
}`,
    errorCodes: [
      { code: 'not_found', status: 404, desc: '固件记录不存在' },
    ],
  },

  // 3. 平台与产品型号
  {
    id: 'get-products',
    name: '获取支持的产品与芯片型号列表',
    method: 'GET',
    path: '/studio/api/products',
    category: '平台与产品型号',
    desc: '获取平台当前支持的所有硬件设备芯片系列列表，供上传表单与检索下拉框使用。',
    responseExample: `[
  "ESP32-S3",
  "ESP32-C3",
  "ESP32-C6",
  "ESP32",
  "ESP32-S2",
  "ESP8266",
  "未分类"
]`,
  },
  {
    id: 'get-health',
    name: '服务健康检查',
    method: 'GET',
    path: '/studio/api/health',
    category: '平台与产品型号',
    desc: '检查 JIMI Studio 固件与串口服务后台的在线状态与运行时间。',
    responseExample: `{
  "ok": true,
  "service": "jimi-studio-api",
  "time": "2026-11-07T09:25:00.000Z"
}`,
  },

  // 4. 串口云端监控
  {
    id: 'get-serial-sessions',
    name: '获取云端串口会话列表',
    method: 'GET',
    path: '/studio/api/serial/sessions',
    category: '串口云端监控',
    desc: '查询当前正在由工坊托管或监控的云端虚拟串口会话列表。',
    responseExample: `[
  {
    "id": "sess_882910fa",
    "deviceId": "A4:CB:8F:DA:1A:2C",
    "baudRate": 115200,
    "label": "ESP32-S3 #1",
    "connectedAt": "2026-11-07T09:00:00.000Z"
  }
]`,
  },
  {
    id: 'post-serial-sessions',
    name: '创建/注册串口监控会话',
    method: 'POST',
    path: '/studio/api/serial/sessions',
    category: '串口云端监控',
    desc: '向云端注册一个新的串口设备监控实例，建立双向事件总线。',
    contentType: 'application/json',
    bodyParams: [
      { name: 'deviceId', type: 'string', required: true, desc: '设备硬件唯一物理标识（MAC）' },
      { name: 'baudRate', type: 'integer', required: false, desc: '串口通信波特率（如 115200）' },
      { name: 'label', type: 'string', required: false, desc: '设备显示名称' },
    ],
    bodyExample: `{
  "deviceId": "A4:CB:8F:DA:1A:2C",
  "baudRate": 115200,
  "label": "ESP32-S3开发板"
}`,
    responseExample: `{
  "success": true,
  "session": {
    "id": "sess_882910fa",
    "deviceId": "A4:CB:8F:DA:1A:2C",
    "status": "ready"
  }
}`,
  },
  {
    id: 'get-serial-stream',
    name: '订阅串口实时日志流 (SSE)',
    method: 'GET',
    path: '/studio/api/serial/sessions/{id}/stream',
    category: '串口云端监控',
    desc: '基于 Server-Sent Events (SSE) 协议实时接收该设备上报的打印日志分块。',
    pathParams: [
      { name: 'id', type: 'string', required: true, desc: '串口会话 ID' },
    ],
    responseExample: `// HTTP 200 OK
// Content-Type: text/event-stream
// Cache-Control: no-cache
data: {"type":"rx","text":"ESP-ROM:esp32s3-20210327\\r\\n"}
data: {"type":"rx","text":"I (577) cpu_start: Pro cpu start\\r\\n"}`,
  },
  {
    id: 'post-serial-events',
    name: '向会话上报日志/事件',
    method: 'POST',
    path: '/studio/api/serial/sessions/{id}/events',
    category: '串口云端监控',
    desc: '客户端向云端广播串口接收到的原始数据片段或控制事件。',
    contentType: 'application/json',
    pathParams: [
      { name: 'id', type: 'string', required: true, desc: '串口会话 ID' },
    ],
    bodyParams: [
      { name: 'type', type: 'string', required: true, desc: '事件类型（如 rx, status, error）' },
      { name: 'data', type: 'string', required: true, desc: '事件数据载荷' },
    ],
    bodyExample: `{
  "type": "rx",
  "data": "I (583) app_init: Application started successfully"
}`,
    responseExample: `{
  "ok": true
}`,
  },
  {
    id: 'post-serial-heartbeat',
    name: '串口监控会话心跳保活',
    method: 'POST',
    path: '/studio/api/serial/sessions/{id}/heartbeat',
    category: '串口云端监控',
    desc: '定时向服务端下发保活脉冲，避免会话因超时被系统回收。',
    pathParams: [
      { name: 'id', type: 'string', required: true, desc: '串口会话 ID' },
    ],
    responseExample: `{
  "ok": true,
  "alive": true
}`,
  },
  {
    id: 'delete-serial-session',
    name: '销毁/关闭串口会话',
    method: 'DELETE',
    path: '/studio/api/serial/sessions/{id}',
    category: '串口云端监控',
    desc: '安全释放会话句柄并关闭所有 SSE 长连接。',
    pathParams: [
      { name: 'id', type: 'string', required: true, desc: '串口会话 ID' },
    ],
    responseExample: `{
  "ok": true,
  "message": "Session closed"
}`,
  },
];
