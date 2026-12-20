import { reactive } from 'vue';
import { desktopCall, isDesktop } from './desktop-preview';

function detectionNotice(state) {
  const detected = state.detected ?? [];
  if (state.source === 'local' && detected.includes(state.componentPath)) {
    return detected.length > 1 ? '已确认当前配置的 scrcpy，并检测到其他可用目录。' : '已确认当前配置的 scrcpy 可用。';
  }
  if (detected.length) return '检测到本机 scrcpy，可以选择使用。';
  if (state.installed) return '当前组件可用。未发现其他本机 scrcpy。';
  return '未在配置目录、PATH 或芯工坊附近找到完整的 scrcpy。可手动选择目录。';
}

export function usePhoneMirror() {
  const mirror = reactive({
    state: null, busy: '', error: '', notice: '', feedbackArea: '', address: '', pairingAddress: '', code: '',
  });

  async function mirrorAction(action = 'load', input) {
    if (!isDesktop || mirror.busy) return;
    mirror.busy = action;
    mirror.error = '';
    if (action !== 'load') {
      mirror.notice = '';
      mirror.feedbackArea = ['address', 'pair', 'launch'].includes(action) ? 'mirror' : 'plugins';
    }
    const payload = action === 'import' ? input
      : action === 'pair' ? { address: mirror.pairingAddress, code: mirror.code }
      : action === 'address' ? { address: mirror.address } : {};
    if (action === 'pair') mirror.code = '';
    try {
      const savedAddress = mirror.state?.address ?? '';
      const path = action === 'pick-local' ? (await desktopCall('pick-directory', {})).path : input;
      if (action === 'pick-local' && !path) return;
      const useLocal = action === 'use-local' || action === 'pick-local';
      mirror.state = action === 'load'
        ? await desktopCall('mirror')
        : await desktopCall(useLocal ? 'mirror/use-local' : `mirror/${action}`, useLocal ? { path } : payload);
      if (action === 'address' || mirror.address === savedAddress) {
        mirror.address = mirror.state.address ?? '';
      }
      mirror.notice = {
        address: '地址已保存在本机。',
        pair: '配对成功。回到手机的无线调试主页面，填写连接地址。',
        launch: '已启动 scrcpy，请查看投屏窗口。',
        enable: '已启用安卓投屏，可从侧栏打开。',
        import: '已导入投屏依赖。',
        install: '已下载并校验投屏依赖。',
        disable: '已停用安卓投屏，手机连接设置已保留。',
        detect: detectionNotice(mirror.state),
        'pick-local': '已选用本机 scrcpy。',
        'use-local': '已选用本机 scrcpy。',
        'check-update': mirror.state.canUpdate ? `可更新至 scrcpy ${mirror.state.latestVersion}。` : '未发现更新的官方稳定版。',
        update: `已切换到 scrcpy ${mirror.state.version}。`,
      }[action] ?? mirror.notice;
    } catch (error) {
      if (action === 'load') mirror.feedbackArea = '';
      mirror.error = error.message;
    } finally {
      mirror.busy = '';
    }
  }

  function importMirrorArchive(event) {
    const file = event.target.files[0];
    event.target.value = '';
    if (!file) return;
    if (file.size > 64 * 1024 * 1024) {
      mirror.feedbackArea = 'plugins';
      mirror.error = '投屏组件 ZIP 超过 64 MB。';
      return;
    }
    mirrorAction('import', file);
  }

  return { mirror, mirrorAction, importMirrorArchive };
}
