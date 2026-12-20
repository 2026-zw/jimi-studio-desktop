import { computed, onMounted, onUnmounted, reactive, ref } from 'vue';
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
  const download = reactive({ id: '', action: '下载', busy: false, path: '', error: '' });
  const softwareUpdate = reactive({
    busy: false, downloading: false, installing: false, path: '', error: '', result: null, notice: false,
  });
  const updateWorking = computed(() => softwareUpdate.busy || softwareUpdate.downloading || softwareUpdate.installing);

  async function checkSoftwareUpdate({ automatic = false } = {}) {
    if (!isDesktop || updateWorking.value) return;
    softwareUpdate.busy = true;
    softwareUpdate.error = '';
    try {
      const result = await desktopCall('update');
      if (softwareUpdate.result?.latest !== result.latest) softwareUpdate.path = '';
      softwareUpdate.result = result;
      if (automatic || !softwareUpdate.result.available) {
        softwareUpdate.notice = automatic && softwareUpdate.result.available;
      }
    } catch (error) {
      if (!automatic) softwareUpdate.error = error.message;
    } finally {
      softwareUpdate.busy = false;
    }
  }

  async function downloadSoftwareUpdate() {
    if (!softwareUpdate.result?.available || updateWorking.value) return;
    softwareUpdate.downloading = true;
    softwareUpdate.error = '';
    softwareUpdate.path = '';
    try {
      const result = await desktopCall('update/download', { tag: softwareUpdate.result.latest });
      softwareUpdate.path = result.path;
    } catch (error) {
      softwareUpdate.error = error.message;
    } finally {
      softwareUpdate.downloading = false;
    }
  }

  async function installSoftwareUpdate() {
    if (!softwareUpdate.path || updateWorking.value) return;
    softwareUpdate.installing = true;
    softwareUpdate.error = '';
    try {
      await desktopCall('update/install', {});
    } catch (error) {
      softwareUpdate.error = error.message;
      softwareUpdate.installing = false;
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

  async function inspectCleanup(reports = false) {
    if (!isDesktop || cleanupBusy.value) return;
    cleanupBusy.value = true;
    cleanupMessage.value = '';
    cleanupFailures.value = [];
    try {
      const days = Number(retentionDays.value);
      const plan = await desktopCall('cleanup-preview', { days, reports });
      if (plan.entries.length) cleanupPlan.value = { ...plan, days, reports };
      else cleanupMessage.value = reports ? '没有符合条件的旧烧录报告。' : '没有符合条件的历史日志会话。';
    } catch (error) {
      cleanupMessage.value = '无法检查待清理文件：' + error.message;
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
      const result = await desktopCall('cleanup-logs', { days: plan.days, root: plan.root, entries: plan.entries, reports: plan.reports });
      cleanupMessage.value = `已清理 ${result.removed} ${plan.reports ? '份烧录报告' : '个日志会话'}` + (result.skipped ? `，跳过 ${result.skipped} 项` : '') + (result.failed.length ? `，失败 ${result.failed.length} 项` : '') + '。';
      cleanupFailures.value = result.failed;
    } catch (error) {
      cleanupMessage.value = '清理失败：' + error.message;
    } finally {
      cleanupBusy.value = false;
    }
  }

  async function saveToDownloads(route, body, id, action) {
    if (!isDesktop || download.busy) return;
    dismissDownloadNotice();
    Object.assign(download, { id, action, busy: true, path: '', error: '' });
    try {
      download.path = (await desktopCall(route, body)).path;
    } catch (error) {
      download.error = error.message;
    } finally {
      download.busy = false;
      scheduleDownloadNotice();
    }
  }

  function downloadFirmware(id) {
    return saveToDownloads('download', { id }, id, '下载');
  }

  function exportLogText(device) {
    return saveToDownloads('export-log-text', { port: device.id, session: device.session }, device.id, '导出');
  }

  return { settingsPaths: paths, settingsLoading: loading, settingsLoadError: loadError, loadSettings, directoryAction,
    retentionDays, cleanupPlan, cleanupBusy, cleanupMessage, cleanupFailures, inspectCleanup, applyCleanup, download, downloadFirmware, exportLogText,
    holdDownloadNotice, scheduleDownloadNotice, dismissDownloadNotice, softwareUpdate, updateWorking,
    checkSoftwareUpdate, downloadSoftwareUpdate, installSoftwareUpdate };
}
