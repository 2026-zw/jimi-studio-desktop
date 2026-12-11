export const isDesktop = location.origin === 'https://jimidesktop.localhost';

export async function desktopCall(path, body, headers) {
  const options = body instanceof Blob
    ? { method: 'POST', body, headers }
    : body === undefined ? undefined : {
      method: 'POST', body: JSON.stringify(body), headers: { 'Content-Type': 'application/json' },
    };
  const response = await fetch('/desktop/' + path, options);
  const result = await response.json();
  if (!response.ok) throw new Error(result.error || '桌面操作失败');
  return result;
}

export function sendHttpRequest(request, body) {
  const metadata = new TextEncoder().encode(JSON.stringify(request));
  const size = new DataView(new ArrayBuffer(4));
  size.setUint32(0, metadata.byteLength);
  const frame = new Blob([size.buffer, metadata, body ?? ''], { type: 'application/octet-stream' });
  return desktopCall('http-request', frame);
}

const levels = {
  E: 'E', ERROR: 'E', W: 'W', WARN: 'W', WARNING: 'W', I: 'I', INFO: 'I',
  D: 'D', DEBUG: 'D', V: 'V', VERBOSE: 'V', TRACE: 'V',
};

export function displayLine(line) {
  const text = line.text.replace(/[\r\n]+$/, '');
  const prefix = /^\s*(?:\[([A-Z]+)\]|([EWIDV])(?=\s+\(|\s+[\w.-]+:|\/)|(ERROR|WARN(?:ING)?|INFO|DEBUG|VERBOSE|TRACE)(?=[:\s]))\s*/.exec(text);
  const level = prefix ? levels[prefix[1] || prefix[2] || prefix[3]] ?? '' : '';
  const detail = level ? text.slice(prefix[0].length) : text;
  const lead = level ? /^(?:[/:][ \t]*)?(?:\(\s*\d+\s*\)[ \t]*)?/.exec(detail)[0] : '';
  const tagged = /^([^:\r\n]+):[ \t]*/.exec(detail.slice(lead.length));
  const bodyStart = level ? prefix[0].length + lead.length + (tagged?.[0].length ?? 0) : 0;
  return {
    seq: line.seq,
    time: line.time.slice(11, 23),
    level,
    tag: tagged?.[1] ?? '',
    message: text.slice(bodyStart),
    rawPrefix: text.slice(0, bodyStart),
    raw: text,
  };
}
