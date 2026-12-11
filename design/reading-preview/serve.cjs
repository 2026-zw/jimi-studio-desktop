const { execFile } = require('node:child_process');
const fs = require('node:fs');
const http = require('node:http');
const path = require('node:path');

const host = '127.0.0.1';
const port = 4179;
const upstream = 'https://iot.studio.jimitu.top/studio/api';
const preview = path.resolve(__dirname, '../studio-reading-review.html');
const routes = new Map([
  ['/preview-api/firmwares', '/firmwares'],
  ['/preview-api/firmwares/trash', '/firmwares/trash'],
]);
const bufferLimit = 8 * 1024 * 1024;

function text(response, status, body) {
  response.writeHead(status, { 'Content-Type': 'text/plain; charset=utf-8' });
  response.end(body);
}

const server = http.createServer((request, response) => {
  response.setHeader('Cache-Control', 'no-store');
  response.setHeader('X-Content-Type-Options', 'nosniff');
  if (request.headers.host !== host + ':' + port
      || (routes.has(request.url) && request.headers['sec-fetch-site'] === 'cross-site')) {
    text(response, 403, '此预览仅供本机访问。');
    return;
  }
  if (request.method !== 'GET') {
    text(response, 405, '此预览服务只读取固件目录。');
    return;
  }
  if (request.url === '/preview-api/status') {
    text(response, 200, 'jimistudio-catalog-preview');
    return;
  }
  if (request.url === '/') {
    fs.readFile(preview, (error, html) => {
      if (error) {
        text(response, 500, '缺少预览文件，请先构建。');
        return;
      }
      response.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8' });
      response.end(html);
    });
    return;
  }
  const api = routes.get(request.url);
  if (!api) {
    text(response, 404, '未找到资源。');
    return;
  }
  execFile(process.platform === 'win32' ? 'curl.exe' : 'curl', [
    '--fail', '--silent', '--show-error', '--max-time', '15',
    '--max-filesize', String(bufferLimit), upstream + api,
  ], { windowsHide: true, maxBuffer: bufferLimit, timeout: 17000 }, (error, body) => {
    if (error) {
      text(response, 502, '无法读取芯工坊固件目录，请稍后重试。');
      return;
    }
    try {
      if (!Array.isArray(JSON.parse(body))) throw new Error('invalid catalog');
      response.writeHead(200, { 'Content-Type': 'application/json; charset=utf-8' });
      response.end(body);
    } catch {
      text(response, 502, '芯工坊返回的固件目录格式有误。');
    }
  });
});

server.on('error', (error) => {
  console.error(error.message);
  process.exitCode = 1;
});
server.listen(port, host, () => console.log('http://' + host + ':' + port + '/'));
