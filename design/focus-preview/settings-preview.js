import { onMounted, onUnmounted, reactive, ref } from 'vue';
import { desktopCall, isDesktop } from './desktop-preview';

export function useDesktopSettings() {
  const paths = reactive({
    logs: { path: '', saved: '', busy: false, message: '', error: '' },
    downloads: { path: '', saved: '', busy: false, message: '', error: '' },
  });
  const loading = ref(false);
  const loadError = ref('');
  const retentionDays = ref(30);
  const cleanupPlan = ref(null);
  const cleanupBusy = ref(false);
  const cleanupMessage = ref('');
  const cleanupFailures = ref([]);
  const download = reactive({ id: '', busy: false, path: '', error: '' });
  const softwareUpdate = reactive({
    busy: false, opening: false, error: '', result: null, notice: false,
  });

  async function checkSoftwareUpdate({ automatic = false } = {}) {
    if (!isDesktop || softwareUpdate.busy || softwareUpdate.opening) return;
    softwareUpdate.busy = true;
    softwareUpdate.error = '';
    try {
      softwareUpdate.result = await desktopCall('update');
      if (automatic || !softwareUpdate.result.available) {
        softwareUpdate.notice = automatic && softwareUpdate.result.available;
      }
    } catch (error) {
      if (!automatic) softwareUpdate.error = error.message;
    } finally {
      softwareUpdate.busy = false;
    }
  }

  async function openSoftwareRelease() {
    if (!softwareUpdate.result?.available || softwareUpdate.opening || softwareUpdate.busy) return;
    softwareUpdate.opening = true;
    softwareUpdate.error = '';
    try {
      await desktopCall('update/open', { tag: softwareUpdate.result.latest });
      softwareUpdate.notice = false;
    } catch (error) {
      softwareUpdate.error = error.message;
    } finally {
      softwareUpdate.opening = false;
    }
  }
  onMounted(() => checkSoftwareUpdate({ automatic: true }));
  let noticeTimer;

  function holdDownloadNotice() {
    clearTimeout(noticeTimer);
  }

  function dismissDownloadNotice() {
    holdDownloadNotice();
    download.path = '';
    download.error = '';
  }

  function scheduleDownloadNotice() {
    holdDownloadNotice();
    if (download.path || download.error) noticeTimer = setTimeout(dismissDownloadNotice, download.error ? 9000 : 6000);
  }

  onUnmounted(holdDownloadNotice);

  async function loadSettings() {
    if (!isDesktop || loading.value) return;
    loading.value = true;
    loadError.value = '';
    try {
      const saved = await desktopCall('settings');
      for (const kind of Object.keys(paths)) {
        const row = paths[kind];
        if (row.path === row.saved) row.path = saved[kind];
        row.saved = saved[kind];
      }
    } catch (error) {
      loadError.value = error.message;
    } finally {
      loading.value = false;
    }
  }

  async function directoryAction(kind, action) {
    if (!isDesktop || paths[kind].busy) return;
    const row = paths[kind];
    row.busy = true;
    row.error = '';
    row.message = '';
    try {
      if (action === 'choose') {
        const { path } = await desktopCall('pick-directory', {});
        if (path) row.path = path;
      } else if (action === 'save') {
        const result = await desktopCall('settings', { kind, path: row.path.trim() });
        row.path = row.saved = result[kind];
        if (kind === 'logs') {
          cleanupPlan.value = null;
          cleanupMessage.value = '';
          cleanupFailures.value = [];
        }
        row.message = '已保存。';
      } else {
        await desktopCall('open-directory', { kind });
      }
    } catch (error) {
      row.error = error.message;
    } finally {
      row.busy = false;
    }
  }

  async function inspectCleanup() {
    if (!isDesktop || cleanupBusy.value) return;
    cleanupBusy.value = true;
    cleanupMessage.value = '';
    cleanupFailures.value = [];
    try {
      const days = Number(retentionDays.value);
      const plan = await desktopCall('cleanup-preview', { days });
      if (plan.entries.length) cleanupPlan.value = { ...plan, days };
      else cleanupMessage.value = '当前目录没有符合条件的历史会话。';
    } catch (error) {
      cleanupMessage.value = '无法检查待清理日志：' + error.message;
    } finally {
      cleanupBusy.value = false;
    }
  }

  async function applyCleanup() {
    if (!cleanupPlan.value || cleanupBusy.value) return;
    const plan = cleanupPlan.value;
    cleanupPlan.value = null;
    cleanupBusy.value = true;
    try {
      const result = await desktopCall('cleanup-logs', { days: plan.days, root: plan.root, entries: plan.entries });
      cleanupMessage.value = `已清理 ${result.removed} 个会话` + (result.skipped ? `，跳过 ${result.skipped} 个状态已变化的会话` : '') + (result.failed.length ? `，失败 ${result.failed.length} 个` : '') + '。';
      cleanupFailures.value = result.failed;
    } catch (error) {
      cleanupMessage.value = '未能清理日志：' + error.message;
    } finally {
      cleanupBusy.value = false;
    }
  }

  async function downloadFirmware(id) {
    if (!isDesktop || download.busy) return;
    dismissDownloadNotice();
    Object.assign(download, { id, busy: true, path: '', error: '' });
    try {
      download.path = (await desktopCall('download', { id })).path;
    } catch (error) {
      download.error = error.message;
    } finally {
      download.busy = false;
      scheduleDownloadNotice();
    }
  }

  return { settingsPaths: paths, settingsLoading: loading, settingsLoadError: loadError, loadSettings, directoryAction,
    retentionDays, cleanupPlan, cleanupBusy, cleanupMessage, cleanupFailures, inspectCleanup, applyCleanup, download, downloadFirmware,
    holdDownloadNotice, scheduleDownloadNotice, dismissDownloadNotice, softwareUpdate, checkSoftwareUpdate, openSoftwareRelease };
}
