(() => {
  if (window.top !== window || location.origin !== 'https://iot.studio.jimitu.top') return;

  const openPorts = new Set();
  const serialPort = window.SerialPort?.prototype;
  let lastReported = '';

  function report() {
    const terminal = /^#\/terminal(?:\/|$)/.test(location.hash);
    document.documentElement.dataset.jimiWorkspace = terminal ? 'terminal' : 'tools';
    const flash = /^#\/flash(?:[/?]|$)/.test(location.hash);
    const burning = flash && Array.from(document.querySelectorAll('main button'))
      .some((button) => button.textContent.includes('正在烧录'));
    const current = JSON.stringify({ burning, serial_open: openPorts.size > 0 });
    if (current !== lastReported && window.ipc) {
      window.ipc.postMessage(current);
      lastReported = current;
    }
  }

  if (serialPort) {
    const open = serialPort.open;
    const close = serialPort.close;
    serialPort.open = async function (...args) {
      openPorts.add(this);
      report();
      try {
        await open.apply(this, args);
      } catch (error) {
        openPorts.delete(this);
        report();
        throw error;
      }
    };
    serialPort.close = async function (...args) {
      await close.apply(this, args);
      openPorts.delete(this);
      report();
    };
    navigator.serial.addEventListener('disconnect', (event) => {
      openPorts.delete(event.port ?? event.target);
      report();
    });
  }

  const install = () => {
    const skin = document.createElement('style');
    skin.textContent = [
      ':root { --background: 208 26% 96%; --primary: 174 83% 24%; --radius: 8px; font-family: "Microsoft YaHei UI", "Segoe UI", sans-serif; }',
      '[data-layout-region="sidebar"], [data-layout-region="layout"] > :has(+ [data-layout-region="sidebar"]) { display: none !important; }',
      'html[data-jimi-workspace="tools"] [data-layout-region="header"] { display: none !important; }',
      'html:not(.dark) main { background: #f2f6f8; }',
      '[data-layout-region="main"] { width: 100% !important; padding-left: 0 !important; }',
      'html:not(.dark) .el-button--primary { --el-button-bg-color: #086c63; --el-button-border-color: #086c63; --el-button-hover-bg-color: #198477; --el-button-hover-border-color: #198477; }',
    ].join('\n');
    document.head.append(skin);
    window.addEventListener('hashchange', report);
    let reportScheduled = false;
    new MutationObserver(() => {
      if (reportScheduled) return;
      reportScheduled = true;
      requestAnimationFrame(() => {
        reportScheduled = false;
        report();
      });
    }).observe(document.body, { childList: true, characterData: true, subtree: true });
    report();
  };
  if (document.body) install();
  else document.addEventListener('DOMContentLoaded', install, { once: true });
})();
