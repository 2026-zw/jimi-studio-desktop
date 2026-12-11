export const httpMethods = ['GET', 'POST', 'PUT', 'PATCH', 'DELETE', 'HEAD', 'OPTIONS'] as const;

interface CurlField {
  key: string;
  value: string;
}

interface CurlFormField extends CurlField {
  kind: 'file' | 'text';
}

const valueOptions: Record<string, string> = {
  '-X': '--request', '-H': '--header', '-d': '--data', '-F': '--form',
  '-A': '--user-agent', '-e': '--referer', '-b': '--cookie',
};
const dataOptions = new Set(['--data', '--data-ascii', '--data-raw', '--data-binary', '--data-urlencode', '--json']);
const outputOptions = new Set(['--compressed', '--silent', '--show-error', '--include', '--verbose', '--globoff', '-g']);
const managedHeaders = /^(?:sec-|proxy-|access-control-request-|(?:accept-charset|accept-encoding|connection|content-length|date|dnt|expect|host|keep-alive|origin|referer|te|trailer|transfer-encoding|upgrade|user-agent|via)$)/i;

function tokenize(input: string): string[] {
  const cmd = input.includes('^"');
  const powerShell = /\x60(?:\r?\n|")|\bcurl\.exe\b/i.test(input);
  const tokens: string[] = [];
  let value = '';
  let started = false;
  let quote = '';
  for (let index = 0; index < input.length; index++) {
    const char = input[index]!;
    const next = input[index + 1];
    if (cmd && char === '^' && next) {
      if (next === '"') {
        if (quote && input.slice(index + 2, index + 4) === '^"') {
          value += '"';
          index += 3;
        } else {
          quote = quote ? '' : '"';
          index++;
        }
        started = true;
      } else if (next === '\n' || (next === '\r' && input[index + 2] === '\n')) {
        index += next === '\r' ? 2 : 1;
      } else {
        value += next;
        started = true;
        index += next === '\\' && input.slice(index + 2, index + 4) === '^\\' ? 3 : 1;
      }
      continue;
    }
    if (quote === "'") {
      if (char !== "'") value += char;
      else if (powerShell && next === "'") { value += "'"; index++; }
      else quote = '';
      continue;
    }
    if (char === quote) {
      quote = '';
      continue;
    }
    if ((char === '\\' || char === '^' || char === '\x60') && next && (!quote || quote === '"')) {
      if (next === '\n' || (next === '\r' && input[index + 2] === '\n')) {
        index += next === '\r' ? 2 : 1;
        continue;
      }
      if (char === '\\' && (!quote || /["\\$]/.test(next)) ||
          char === '\x60' && powerShell || char === '^' && !quote) {
        value += next;
        started = true;
        index++;
        continue;
      }
    }
    if (char === '$') {
      if (!quote && next === "'" && !powerShell) {
        const literal = input.slice(index + 2).match(/^(?:[^'\\]|\\[\s\S])*'/)?.[0];
        if (!literal) throw new Error('cURL 中有未闭合的引号');
        value += literal.slice(0, -1).replace(/\\(x[0-9a-f]{1,2}|u[0-9a-f]{4}|[0-7]{1,3}|[\s\S])/gi, (_, escaped: string) => {
          const escapes: Record<string, string> = { n: '\n', r: '\r', t: '\t', b: '\b', f: '\f', v: '\v', a: '\x07', e: '\x1b', "'": "'", '"': '"', '\\': '\\' };
          if (/^[xu][0-9a-f]+$/i.test(escaped)) return String.fromCharCode(Number.parseInt(escaped.slice(1), 16));
          if (/^[0-7]+$/.test(escaped)) return String.fromCharCode(Number.parseInt(escaped, 8));
          return escapes[escaped] ?? '\\' + escaped;
        });
        started = true;
        index += literal.length + 1;
        continue;
      }
      if (next && /[A-Za-z_0-9{($?*#@!]/.test(next)) {
        throw new Error('请将 Shell 变量或替换表达式换成实际值');
      }
    }
    if (!quote && /[|;&<>()\x60]/.test(char)) throw new Error('请只粘贴一条 cURL 命令');
    if (!quote && /\s/.test(char)) {
      if (started) { tokens.push(value); value = ''; started = false; }
      continue;
    }
    if (!quote && (char === "'" || char === '"')) quote = char;
    else value += char;
    started = true;
  }
  if (quote) throw new Error('cURL 中有未闭合的引号');
  if (started) tokens.push(value);
  return tokens;
}

function encodeData(value: string): string {
  const equal = value.indexOf('=');
  if (equal === -1 && value.includes('@')) throw new Error('--data-urlencode 引用了本地文件，请粘贴实际内容');
  const name = equal > 0 ? value.slice(0, equal + 1) : '';
  return name + encodeURIComponent(value.slice(equal + 1));
}

function parseForm(value: string, literal: boolean): CurlFormField {
  const equal = value.indexOf('=');
  if (equal <= 0) throw new Error('表单字段应为 名称=值 或 名称=@文件');
  const key = value.slice(0, equal);
  const data = value.slice(equal + 1);
  if (literal) return { key, value: data, kind: 'text' };
  if (data.startsWith('<') || data.includes(';')) {
    throw new Error('表单中的文件元数据或文件内容引用暂不支持，可导入普通表单字段后编辑');
  }
  if (data.startsWith('@')) {
    const file = data.slice(1).replace(/^"(.*)"$/, '$1');
    if (!file || file === '-' || file.includes(',')) throw new Error('每个表单文件字段需要选择一个文件');
    return { key, value: file.split(/[\\/]/).at(-1) || file, kind: 'file' };
  }
  return { key, value: data, kind: 'text' };
}

export function parseCurl(input: string) {
  const [command, ...args] = tokenize(input.trim());
  if (!command || !/(?:^|[\\/])curl(?:\.exe)?$/i.test(command)) throw new Error('请粘贴以 curl 或 curl.exe 开头的命令');

  let url = '';
  let explicitMethod = '';
  let query = false;
  let head = false;
  let json = false;
  let followRedirects = false;
  let optionsEnded = false;
  const headers: CurlField[] = [];
  const data: string[] = [];
  const form: CurlFormField[] = [];
  const managed = new Set<string>();
  const setUrl = (value: string) => {
    if (url) throw new Error('每次仅支持一个请求 URL');
    url = value;
  };

  for (let index = 0; index < args.length; index++) {
    const arg = args[index]!;
    if (optionsEnded || !arg.startsWith('-')) { setUrl(arg); continue; }
    if (arg === '--') { optionsEnded = true; continue; }
    if (/^-[sSviLGI]+$/.test(arg)) {
      followRedirects ||= arg.includes('L');
      query ||= arg.includes('G');
      head ||= arg.includes('I');
      continue;
    }
    const named = arg.match(/^(--[^=]+)=(.*)$/s);
    const short = arg.match(/^(-[XHdFAeb])(.+)$/s);
    const flag = named?.[1] ?? short?.[1] ?? arg;
    const option = valueOptions[flag] ?? flag;
    if (outputOptions.has(option)) continue;
    if (option === '--location') { followRedirects = true; continue; }
    if (option === '--get') { query = true; continue; }
    if (option === '--head') { head = true; continue; }
    if (![...Object.values(valueOptions), '--url', '--form-string'].includes(option) && !dataOptions.has(option)) {
      throw new Error('暂不支持 cURL 选项 ' + flag);
    }

    const value = named?.[2] ?? short?.[2] ?? args[++index];
    if (value === undefined) throw new Error(flag + ' 缺少参数');
    if (option === '--url') setUrl(value);
    else if (option === '--request') explicitMethod = value.toUpperCase();
    else if (option === '--cookie') {
      if (value && !value.includes('=')) throw new Error('无法读取命令引用的 Cookie 文件');
      managed.add('cookie');
    }
    else if (option === '--user-agent' || option === '--referer') managed.add(option.slice(2));
    else if (option === '--header') {
      const empty = /^[\w-]+;$/.test(value);
      const colon = empty ? value.length - 1 : value.indexOf(':');
      if (colon <= 0) throw new Error('请求头应为 名称: 值');
      const key = value.slice(0, colon).trim();
      if (key.toLowerCase() === 'cookie' || managedHeaders.test(key)) managed.add(key.toLowerCase());
      else {
        const fieldValue = value.slice(colon + 1).trim();
        try {
          if (/[\0\r\n]/.test(fieldValue)) throw new Error('multiline header');
          new Headers([[key, fieldValue]]);
        } catch {
          throw new Error('无效的请求头名称或值');
        }
        headers.push({ key, value: fieldValue });
      }
    } else if (option === '--form' || option === '--form-string') form.push(parseForm(value, option === '--form-string'));
    else if (option === '--data-urlencode') data.push(encodeData(value));
    else {
      if (option !== '--data-raw' && value.startsWith('@')) throw new Error(flag + ' 引用了本地文件，请粘贴实际内容');
      json ||= option === '--json';
      data.push(value);
    }
  }

  if (!/^(?:https?:\/\/|\/(?!\/))/i.test(url)) throw new Error('请求地址须为 HTTP(S) URL 或本站路径');
  if (form.length && (data.length || head || query)) throw new Error('Multipart 表单无法与这些选项一起使用');
  const method = explicitMethod || (head ? 'HEAD' : query ? 'GET' : data.length || form.length ? 'POST' : 'GET');
  if (!httpMethods.some(item => item === method)) throw new Error('浏览器请求不支持方法 ' + method);
  if (!query && (data.length || form.length) && ['GET', 'HEAD'].includes(method)) {
    throw new Error('浏览器的 GET 和 HEAD 无法携带请求体，可用 -G 将数据放入 URL');
  }
  if (json && data.length && !headers.some(h => h.key.toLowerCase() === 'accept')) {
    headers.push({ key: 'Accept', value: 'application/json' });
  }
  let body = data.join(json ? '' : '&');
  if (query && data.length) {
    const path = url.split('#', 1)[0] ?? url;
    url = path + (path.includes('?') ? '&' : '?') + body;
    body = '';
  } else if (data.length && !headers.some(h => h.key.toLowerCase() === 'content-type')) {
    headers.push({ key: 'Content-Type', value: json ? 'application/json' : 'application/x-www-form-urlencoded' });
  }

  let bodyMode: 'none' | 'json' | 'text' | 'form' = form.length ? 'form' : data.length && !query ? 'text' : 'none';
  if (bodyMode === 'text' && headers.some(h => h.key.toLowerCase() === 'content-type' && /(?:\/|\+)json\b/i.test(h.value))) {
    try { JSON.parse(body); bodyMode = 'json'; } catch { /* Keep the exact text for API validation tests. */ }
  }
  return { url, method, headers, bodyMode, body, form, followRedirects, managed: [...managed] };
}
