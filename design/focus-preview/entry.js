import { computed, createApp, h, nextTick, onMounted, onUnmounted, ref, watch } from 'vue';
import { ArrowLeft, ArrowUpRight, BookOpen, Check, ChevronDown, Columns2, Copy, Cpu, Download, Ellipsis, FileBox, FolderOpen, Layers, ListFilter, Monitor, Plus, RotateCw, Search, Settings, SquareTerminal, Star, Trash2, Upload, X, Zap } from '@lucide/vue';
import { useFlashPreview } from './flash-preview';
import { useToolsPreview } from './studio-tools-preview';
import { desktopCall, displayLine, isDesktop } from './desktop-preview';
import { firmwareSize, firmwareTime } from './catalog-preview';
import { useDesktopSettings } from './settings-preview';
import {
  DialogClose, DialogContent, DialogDescription, DialogOverlay, DialogPortal, DialogRoot, DialogTitle,
  DropdownMenuContent, DropdownMenuItem, DropdownMenuLabel, DropdownMenuPortal, DropdownMenuRoot, DropdownMenuTrigger,
  PopoverContent, PopoverPortal, PopoverRoot, PopoverTrigger,
  RadioGroupItem, RadioGroupRoot,
} from 'reka-ui';

const iconSet = {
  back: ArrowLeft,
  agent: ArrowUpRight,
  chevron: ChevronDown,
  compare: Columns2,
  copy: Copy,
  brand: Cpu,
  export: Download,
  more: Ellipsis,
  folder: FolderOpen,
  reset: RotateCw,
  devices: Monitor,
  library: Layers,
  http: SquareTerminal,
  docs: BookOpen,
  settings: Settings,
  filter: ListFilter,
  flash: Zap,
  check: Check,
  firmware: FileBox,
  upload: Upload,
  star: Star,
  trash: Trash2,
  search: Search,
  close: X,
  add: Plus,
};
const StudioIcon = {
  props: { name: { type: String, required: true }, size: { type: Number, default: 14 } },
  setup: (props) => () => h(iconSet[props.name], {
    class: 'ui-icon', size: props.size, strokeWidth: 1.7, 'aria-hidden': 'true', focusable: 'false',
  }),
};

// The preview uses a fixed example session for each board.
const events = [
  ['I', 'SystemInfo', 'free sram: 64718 B; free psram: 7243692 B'],
  ['I', 'PowerManager', 'battery level: 96%'],
  ['I', 'Application', 'state: idle'],
  ['I', 'Button', 'press down'],
  ['I', 'Button', 'press up'],
  ['I', 'Application', 'state: listening'],
  ['I', 'AudioService', 'capture started · 16000 Hz'],
  ['I', 'Transport', 'audio stream opened'],
  ['I', 'Application', 'state: speaking'],
  ['W', 'AudioService', 'resampling 24000 Hz → 16000 Hz'],
  ['I', 'AudioService', 'playback started'],
  ['I', 'AudioService', 'playback stopped'],
  ['I', 'Application', 'state: idle'],
  ['I', 'SystemInfo', 'free sram: 65214 B; free psram: 7243704 B'],
  ['I', 'PowerManager', 'battery level: 96%'],
  ['I', 'Button', 'press down'],
  ['I', 'Button', 'press up'],
  ['I', 'Application', 'state: listening'],
  ['I', 'Transport', 'audio stream opened'],
  ['I', 'Application', 'state: speaking'],
  ['I', 'AudioService', 'playback started'],
  ['I', 'AudioService', 'playback stopped'],
  ['I', 'Application', 'state: idle'],
  ['I', 'SystemInfo', 'free sram: 64702 B; free psram: 7243692 B'],
  ['I', 'PowerManager', 'battery level: 96%'],
  ['W', 'Transport', 'waiting for audio packet · 350 ms'],
  ['I', 'Transport', 'audio stream ready'],
  ['I', 'Application', 'state: idle'],
];

function demoLines(first, startSecond, messages = events) {
  return messages.map(([level, tag, message], index) => ({
    seq: first + index,
    time: '09:40:' + String(startSecond + Math.floor(index / 2)).padStart(2, '0')
      + '.' + (index % 2 ? '659' : '203'),
    level, tag, message,
  }));
}

const demoDevices = [
  { id: 'COM12', name: '主板', chip: 'ESP32-S3', mac: '02:00:00:00:00:12', online: true, baud: 115200, lines: demoLines(184, 1) },
  { id: 'COM7', name: '对照板', chip: 'ESP32-S3', mac: '02:00:00:00:00:07', online: true, baud: 115200,
    lines: demoLines(268, 2, events.filter(([level]) => level === 'I')) },
  { id: 'COM18', name: '测试板', chip: 'ESP32-C3', mac: '02:00:00:00:00:18', online: false, baud: 115200,
    lines: demoLines(52, 0, [['I', 'PowerManager', 'battery level: 64%'], ['I', 'Session', 'USB disconnected']]) },
];

const pages = [
  { id: 'serial', title: '串口工作台' },
  { id: 'flash', title: '烧录固件', note: '选择固件与目标设备，写入前核对设备身份。' },
  { id: 'library', title: '固件库', note: '查找版本、上传固件和管理历史文件。' },
  { id: 'http', title: '接口测试', note: '粘贴 cURL，检查请求与响应。' },
  { id: 'docs', title: 'API 文档', note: '查看接口、请求参数和用法。' },
  { id: 'settings', title: '设置' },
];

const agentGuide = [
  '请读取下面的芯工坊桌面端 Skill，再按我接下来给出的任务协助。',
  'https://github.com/2026-zw/jimi-studio-desktop/blob/main/.agents/skills/jimi-studio-desktop/SKILL.md',
].join('\n');

function setup() {
  const devices = ref((isDesktop ? [] : demoDevices).map((device) => ({
    ...device, lines: [...device.lines], resetting: false, search: '', searchOpen: false, follow: true, flashing: false,
  })));
  const page = ref('serial');
  const selectedId = ref(isDesktop ? '' : 'COM12');
  const compareId = ref('COM7');
  const compare = ref(false);
  const focusMode = ref(false);
  const readingMode = ref('raw');
  const feedback = ref('');
  const lastFlash = ref('');
  const localImage = ref(null);
  const pickingImage = ref(false);
  const flashSearch = ref('');
  const flashPage = ref(1);
  const flashTargetOpen = ref(false);
  const desktopJob = ref(null);
  const desktopFlashing = ref(false);
  const desktopJobId = ref(null);
  const agentGrant = ref(null);
  const tx = ref({});
  const baudRates = [9600, 19200, 38400, 57600, 74880, 115200, 230400, 460800, 921600, 1500000, 2000000];
  const baudPrefs = ref({});
  try { baudPrefs.value = JSON.parse(localStorage.getItem('jimi_device_baud') || '{}') || {}; } catch { /* Use default rates. */ }
  const deviceBaud = (device) => baudPrefs.value[device.id] || device.baud || 115200;
  function changeBaud(device, value) {
    baudPrefs.value[device.id] = Number(value);
    try { localStorage.setItem('jimi_device_baud', JSON.stringify(baudPrefs.value)); } catch { /* The preference remains active for this window. */ }
  }
  watch(selectedId, id => {
    if (id && !tx.value[id]) tx.value[id] = { text: '', format: 'text', ending: 'lf', history: [], cursor: 0, busy: false };
  }, { immediate: true });
  const txDraft = computed(() => tx.value[selectedId.value]);
  const drawer = ref('');
  const question = ref('');
  const copyStatus = ref('');
  const agentRanges = ref([]);
  const logSearch = ref(null);
  const agentGuideCopy = ref('');
  const pathDevice = ref('COM12');
  const toolSearch = ref('');
  const demoNotice = ref('');
  const flashDevice = ref('COM12');
  const curl = ref("curl 'https://iot.studio.jimitu.top/studio/api/health'");

  const selected = computed(() => devices.value.find((device) => device.id === selectedId.value) ?? {
    id: '', name: '选择设备', online: false, baud: 115200, lines: [],
  });
  const compareDevice = computed(() => (
    compare.value ? devices.value.find((device) => device.id === compareId.value && device.id !== selectedId.value) : undefined
  ));
  const shownDevices = computed(() => [selected.value, compareDevice.value].filter((device) => device?.id));
  const pinnedDevices = computed(() => {
    const primary = devices.value.slice(0, 2);
    if (primary.includes(selected.value)) return primary;
    return [primary[0], selected.value];
  });
  const currentPage = computed(() => pages.find((item) => item.id === page.value));
  const onlineCount = computed(() => devices.value.filter((item) => item.online && !item.flashing).length);
  const pathFor = (id) => isDesktop ? devices.value.find((item) => item.id === id)?.file ?? ''
    : 'E:\\设备联调\\串口日志\\' + id + '\\当前会话\\serial.jsonl';
  const drawerPath = computed(() => pathFor(pathDevice.value));
  function validAgentRange(range) {
    return Number.isSafeInteger(range.from) && Number.isSafeInteger(range.to)
      && range.from >= 1 && range.from <= range.to && range.to <= range.latest;
  }
  const chosenAgentRanges = computed(() => agentRanges.value.filter((range) => range.include));
  const agentCanCopy = computed(() => chosenAgentRanges.value.length > 0
    && chosenAgentRanges.value.every((range) => !range.custom || validAgentRange(range)));
  const agentPrompt = computed(() => agentCanCopy.value
    ? [
      '请读取以下设备的串口日志。',
      ...chosenAgentRanges.value.map((range) => [
        '设备 ' + range.port + ' · 会话 ' + range.session,
        '日志文件 ' + range.path,
        range.custom
          ? '只读取 #' + range.from + ' 到 #' + range.to + '（含首尾）。使用 jimi-serial-logs：--after '
            + (range.from - 1) + ' --through ' + range.to + ' --text'
          : '读取本次会话的全部日志，从第一条读到文件末尾。使用 jimi-serial-logs：--after 0 --text',
      ].join('\n')),
      question.value,
    ].join('\n\n')
    : '');
  const drawerTitle = computed(() => ({
    devices: '全部设备', compare: '选择对照设备', agent: '给 Agent 看', path: '日志位置', 'log-search': '搜索本次会话',
  })[drawer.value]);
  const drawerDescription = computed(() => ({
    devices: '切换设备时，其他会话继续采集。', compare: '选择要在第二栏显示的设备。',
    agent: '默认读取本次会话的全部日志。需要时可以指定范围。',
    'log-search': logSearch.value ? logSearch.value.port + ' · ' + logSearch.value.session : '',
    path: isDesktop ? '当前设备的会话文件。' : '当前设备的会话文件。以下是预览路径。',
  })[drawer.value]);
  const searchedTools = computed(() => (
    page.value === 'library'
      ? ['MZ83 · v0.1.12 · OTA', 'ESP32-S3 工厂镜像 · v0.2.1 · Full']
      : ['GET /studio/api/health', 'GET /studio/api/firmwares', 'GET /studio/api/products']
  ).filter((label) => label.toLowerCase().includes(toolSearch.value.trim().toLowerCase())));
  const flashFlow = useFlashPreview(appendLine, (device) => {
    selectDevice(device.id);
    readingMode.value = 'raw';
    device.search = '';
    page.value = 'serial';
    lastFlash.value = device.id;
    feedback.value = '烧录演示完成，已恢复 ' + device.id + ' 监控。';
  });
  const tools = useToolsPreview(selectPage, flashFlow.catalog, copyText);
  const settings = useDesktopSettings();
  watch(page, (value) => { if (value === 'settings') settings.loadSettings(); });
  function refreshVisibleFirmware() {
    if (!document.hidden && (page.value === 'library' || page.value === 'flash')) tools.syncFirmware();
  }
  watch(page, refreshVisibleFirmware);

  watch(tools.libraryRows, (rows) => {
    flashFlow.cloudImages.value = rows.filter((item) => !item.deleted).map((item) => ({
      ...item, note: [item.product, item.mode, item.offset, item.size].filter(Boolean).join(' · '),
    }));
  }, { immediate: true });
  const flashItems = computed(() => {
    const all = flashFlow.cloudImages.value ?? flashFlow.catalog;
    const term = flashSearch.value.trim().toLowerCase();
    return term ? all.filter((image) => [image.name, image.originalName, image.note, image.remark].some((value) => value?.toLowerCase().includes(term))) : all;
  });
  const flashPageSize = 8;
  const flashPageCount = computed(() => Math.max(1, Math.ceil(flashItems.value.length / flashPageSize)));
  const displayedFlashItems = computed(() => flashItems.value.slice((flashPage.value - 1) * flashPageSize, flashPage.value * flashPageSize));
  watch(flashSearch, () => { flashPage.value = 1; });
  watch(flashPageCount, (count) => { flashPage.value = Math.min(flashPage.value, count); });
  const flashBusy = computed(() => flashFlow.flashBusy.value || desktopFlashing.value);

  let pollTimer;
  let firmwareTimer;
  let polling = false;
  async function refreshDesktop() {
    if (!isDesktop || polling) return;
    polling = true;
    try {
      const state = await desktopCall('state');
      const existing = new Map(devices.value.map((device) => [device.id, device]));
      devices.value = state.devices.map((item) => {
        const prior = existing.get(item.id) ?? { id: item.id, name: item.id, lines: [], follow: true, search: '', searchOpen: false };
        const changed = prior.session !== item.session;
        return Object.assign(prior, item, {
          online: item.status === 'monitoring', chip: item.mac ? 'Espressif' : '',
          lines: changed ? [] : prior.lines,
          follow: changed ? true : prior.follow,
          logScrollTop: changed ? 0 : prior.logScrollTop,
          clearedThrough: changed ? 0 : prior.clearedThrough,
          clearedAt: changed ? '' : prior.clearedAt,
        });
      });
      if (!selectedId.value) selectedId.value = state.startup ?? '';
      if (!compareId.value || !devices.value.some((item) => item.id === compareId.value && item.id !== selectedId.value)) {
        compareId.value = devices.value.find((item) => item.id !== selectedId.value && item.online)?.id ?? '';
      }
      for (const device of shownDevices.value) {
        const cursor = logCursor(device);
        if (!device.follow || !device.session || device.seq <= cursor) continue;
        const result = await desktopCall('logs', { port: device.id, session: device.session, after: cursor });
        if (!device.follow || result.session !== device.session) continue;
        const newLines = result.lines.filter((line) => line.seq > logCursor(device));
        if (newLines.length) device.lines = [...device.lines, ...newLines.map(displayLine)].slice(-400);
      }
      if (desktopFlashing.value && desktopJobId.value !== null && desktopJobId.value === state.job.id) {
        desktopJob.value = state.job;
        if (state.job.phase === 'writing' || state.job.phase === 'restore') flashFlow.flash.step = state.job.phase;
        else if (state.job.phase === 'complete') {
          desktopFlashing.value = false;
          flashFlow.flash.step = 'complete';
          selectDevice(state.job.port);
          readingMode.value = 'raw';
          page.value = 'serial';
          lastFlash.value = state.job.port;
          feedback.value = state.job.message;
        } else if (state.job.phase === 'failed') {
          desktopFlashing.value = false;
          flashFlow.flash.step = 'prepare';
          flashFlow.flash.warning = state.job.message;
        }
      }
    } catch (error) {
      feedback.value = error.message;
    } finally {
      polling = false;
    }
  }
  onMounted(() => {
    document.addEventListener('visibilitychange', refreshVisibleFirmware);
    firmwareTimer = setInterval(refreshVisibleFirmware, 30_000);
    if (!isDesktop) return;
    document.title = '芯工坊 Studio';
    refreshDesktop();
    pollTimer = setInterval(refreshDesktop, 850);
  });
  onUnmounted(() => {
    document.removeEventListener('visibilitychange', refreshVisibleFirmware);
    clearInterval(firmwareTimer);
    clearInterval(pollTimer);
  });

  function selectPage(id) {
    if (flashBusy.value) return;
    page.value = id;
    demoNotice.value = '';
    toolSearch.value = '';
  }

  function selectDevice(id) {
    const previous = selectedId.value;
    selectedId.value = id;
    feedback.value = '';
    if (compareId.value === id && previous !== id) compareId.value = previous;
  }

  function openFlash(device, firmware) {
    if (!flashFlow.prepareFlash(device)) return;
    if (firmware && (flashFlow.cloudImages.value ?? flashFlow.catalog).some((item) => item.id === firmware.id)) {
      flashFlow.flash.firmwareId = firmware.id;
    }
    localImage.value = null;
    flashSearch.value = '';
    flashPage.value = 1;
    flashTargetOpen.value = false;
    lastFlash.value = '';
    selectPage('flash');
  }

  function chooseFlashPort(id) {
    flashFlow.chooseFlashTarget(devices.value.find((device) => device.id === id));
    flashTargetOpen.value = false;
  }

  function toggleCompare() {
    if (compareId.value === selectedId.value) {
      compareId.value = devices.value.find((item) => item.id !== selectedId.value).id;
    }
    compare.value = !compare.value;
  }

  function closeDrawer(open) {
    if (!open) drawer.value = '';
  }

  async function pickFromDrawer(id) {
    if (drawer.value === 'compare') compareId.value = id;
    else selectDevice(id);
    drawer.value = '';
    if (isDesktop) {
      const device = devices.value.find((item) => item.id === id);
      if (device?.present && !device.online) await serialAction('connect', device);
    }
  }

  async function serialAction(action, device) {
    const connecting = action === 'connect' || action === 'reconnect';
    if (connecting && (device.connectSubmitting || ['connecting', 'stopping'].includes(device.status))) return;
    if (connecting) {
      feedback.value = '';
      device.connectSubmitting = true;
      device.reconnecting = action === 'reconnect';
    }
    try {
      await desktopCall(action, {
        port: device.id,
        baud: action === 'connect' ? deviceBaud(device) : undefined,
        session: action === 'reconnect' ? device.session : undefined,
      });
      await refreshDesktop();
    } catch (error) {
      feedback.value = error.message;
    } finally {
      if (connecting) {
        device.connectSubmitting = false;
        device.reconnecting = false;
      }
    }
  }

  function previousSerialCommand(event) {
    const draft = txDraft.value;
    if (!draft?.history.length) return;
    event.preventDefault();
    draft.cursor = Math.max(0, Math.min(draft.history.length, draft.cursor + (event.key === 'ArrowUp' ? -1 : 1)));
    draft.text = draft.history[draft.cursor] ?? '';
  }

  async function sendSerialCommand() {
    const device = selected.value;
    const draft = txDraft.value;
    if (!isDesktop || !device.online || device.reconnecting || !draft?.text || draft.busy) return;
    draft.busy = true;
    const text = draft.text;
    try {
      const result = await desktopCall('send', {port:device.id, session:device.session, text, format:draft.format, ending:draft.ending});
      draft.history = [...draft.history.filter(item => item !== text), text].slice(-30);
      draft.cursor = draft.history.length;
      if (draft.text === text) draft.text = '';
      feedback.value = `${device.id} 已发送 ${result.bytes} 字节。`;
      refreshDesktop();
    } catch (error) { feedback.value = error.message; }
    finally { draft.busy = false; }
  }

  async function restoreFlashMonitor() {
    const device = flashFlow.flash.target;
    if (!device || flashBusy.value) return;
    try {
      await desktopCall('restore-monitor', {port:device.id, mac:flashFlow.flash.expectedMac});
      await refreshDesktop();
      selectDevice(device.id);
      page.value = 'serial';
      feedback.value = `已恢复 ${device.id} 监控。`;
    } catch (error) { flashFlow.flash.warning = error.message; }
  }

  async function openFlashReports() {
    try { await desktopCall('flash-reports', {}); }
    catch (error) { flashFlow.flash.warning = error.message; }
  }

  function connectionState(device) {
    if (device.reconnecting) return '正在重连';
    if (device.resetting || device.resetSubmitting) return '复位中';
    if (device.connectSubmitting || device.status === 'connecting') return '正在连接';
    if (device.status === 'stopping') return '正在断开';
    if (device.online) {
      if (isDesktop && !device.present) return '设备已移除';
      if (device.awaitingResetRx) return '复位信号已发，等待数据';
      return isDesktop && !device.lastRxAt ? '串口已打开，等待数据' : '正在监听';
    }
    if (device.openIssue === 'studio_busy') return '串口已被占用';
    if (device.status === 'failed' && device.present) return '连接失败';
    return '未连接';
  }

  function connectSelected() {
    if (!selected.value.present) drawer.value = 'devices';
    else serialAction('connect', selected.value);
  }

  function connectionHelp(device) {
    if (device.openIssue === 'studio_busy') return '另一个芯工坊窗口正在监听这个串口。先在那个窗口点击「断开」，再回来重试。';
    if (!device.present) return '检查 USB 连接。插回设备后可以重试，或选择其他串口。';
    return '先检查浏览器串口监控、烧录工具和其他终端是否占用了该串口，释放后再重试。';
  }

  function clearLocalFiles() {
    localImage.value = null;
    flashFlow.flash.localFile = '';
    flashFlow.flash.segments = [];
    flashFlow.flash.warning = '';
  }

  let nextSegment = 0;
  function addLocalFiles(files) {
    const state = flashFlow.flash;
    const selected = Array.from(files);
    if (!selected.length) return;
    state.warning = '';
    if (selected.some((file) => !/\.(bin|zip)$/i.test(file.name) || !file.size || file.size > 50 * 1024 * 1024)) {
      state.warning = '请选择非空 BIN 或 ZIP，每个文件不超过 50 MiB。';
      return;
    }
    if (selected.some((file) => /\.zip$/i.test(file.name))) {
      if (selected.length > 1 || state.segments.length) {
        state.warning = 'ZIP 只能单独使用，请先移除已选的 BIN。';
        return;
      }
      localImage.value = selected[0];
      state.localFile = selected[0].name;
      return;
    }
    if (selected.length + state.segments.length > 64) {
      state.warning = '一次最多添加 64 个 BIN。';
      return;
    }
    localImage.value = null;
    state.localFile = '';
    for (const file of selected) {
      state.segments.push({ key: nextSegment++, name: file.name, size: file.size, offset: '', file });
    }
  }

  async function pickDesktopImage() {
    if (pickingImage.value) return;
    pickingImage.value = true;
    try {
      const picked = await desktopCall(flashFlow.flash.segments.length ? 'pick-image?bins=1' : 'pick-image', {});
      if (!picked.cancelled) addLocalFiles([picked]);
    } catch (error) {
      flashFlow.flash.warning = error.message;
    } finally {
      pickingImage.value = false;
    }
  }

  async function writeFirmware() {
    const state = flashFlow.flash;
    if (flashBusy.value || pickingImage.value || state.step !== 'prepare') return;
    flashFlow.checkFlash();
    if (state.step !== 'target') return;
    if (!isDesktop) {
      flashFlow.startFlash();
      return;
    }
    state.warning = '';
    if (!state.expectedMac || !state.target.present) {
      state.warning = '无法核对该设备的 USB Base MAC，已停止烧录。';
      state.step = 'prepare';
      return;
    }
    let image = '';
    let offset = '';
    const parts = [];
    desktopJobId.value = null;
    desktopJob.value = null;
    desktopFlashing.value = true;
    try {
      if (state.source === 'local' && state.segments.length) {
        for (const part of state.segments) {
          const id = part.file.image ?? (await desktopCall('stage', part.file, { 'X-Image-Suffix': 'bin' })).image;
          parts.push({ image: id, offset: part.offset });
        }
        if (parts.length === 1) ({ image, offset } = parts.pop());
      } else if (state.source === 'local') {
        const file = localImage.value;
        if (!file) throw new Error('请重新选择固件。');
        image = file.image ?? (await desktopCall('stage', file, { 'X-Image-Suffix': 'zip' })).image;
      }
      const job = await desktopCall('flash', { port: state.target.id, mac: state.expectedMac, image, offset, parts,
        firmware: state.source === 'library' ? state.firmwareId : '' });
      desktopJobId.value = job.id;
      state.step = 'writing';
      refreshDesktop();
    } catch (error) {
      desktopFlashing.value = false;
      state.step = 'prepare';
      state.warning = error.message;
    }
  }

  function toggleSearch(device) {
    device.searchOpen = !device.searchOpen;
    if (!device.searchOpen) device.search = '';
    else nextTick(() => document.getElementById('log-filter-' + device.id)?.focus());
  }

  function openLogSearch(device) {
    if (!isDesktop || !device.session) return;
    logSearch.value = {
      port: device.id, session: device.session, input: device.search, query: '', offsets: [0],
      lines: [], through: null, next: null, busy: false, error: '',
    };
    drawer.value = 'log-search';
    searchSession();
  }

  async function searchSession(direction = 0) {
    const search = logSearch.value;
    if (!search || search.busy) return;
    const offset = direction === 0 ? 0 : direction === 1 ? search.next : search.offsets.at(-2);
    if (offset == null) return;
    const query = direction === 0 ? search.input.trim() : search.query;
    if (direction === 0) Object.assign(search, { offsets: [0], lines: [], through: null, next: null });
    search.busy = true;
    search.error = '';
    try {
      const result = await desktopCall('search-logs', {
        port: search.port, session: search.session, query, offset,
        through: direction === 0 ? null : search.through,
      });
      if (result.session !== search.session) throw new Error('会话已变化，请重新打开搜索。');
      search.query = query;
      search.lines = result.lines.map(displayLine);
      search.through = result.through;
      search.next = result.next;
      if (direction === 1) search.offsets.push(offset);
      if (direction === -1) search.offsets.pop();
    } catch (error) {
      search.error = error.message;
    } finally {
      search.busy = false;
    }
  }

  function filteredLines(device) {
    const term = device.search.trim().toLowerCase();
    return term ? device.lines.filter((line) => (
      [line.seq, line.time, line.level, line.tag, line.message].some((part) => String(part).toLowerCase().includes(term))
    )) : device.lines;
  }

  function visibleReadingLines(device) {
    const lines = filteredLines(device);
    return readingMode.value === 'attention'
      ? lines.filter((line) => line.level === 'W' || line.level === 'E' || line.tag === 'Flash' || line.tag === '预览操作')
      : lines;
  }

  function onLogScroll(device, event) {
    const { scrollTop, scrollHeight, clientHeight } = event.currentTarget;
    device.logScrollTop = scrollTop;
    if (scrollHeight - clientHeight <= 4) return;
    const atEnd = scrollHeight - scrollTop - clientHeight <= 4;
    if (atEnd && device.search) return;
    if (device.follow !== atEnd) {
      device.follow = atEnd;
      if (atEnd) refreshDesktop();
    }
  }

  function toggleLogFollow(device) {
    device.follow = !device.follow;
    if (device.follow) refreshDesktop();
  }

  function logCursor(device) {
    return Math.max(device.clearedThrough ?? 0, device.lines.at(-1)?.seq ?? 0);
  }

  function unseenLogs(device) {
    return Math.max(0, (device.seq ?? 0) - logCursor(device));
  }

  async function clearDisplayLogs(device) {
    if (device.clearingLogs || !device.id) return;
    device.clearingLogs = true;
    try {
      const session = device.session;
      let seq = Math.max(logCursor(device), device.seq ?? 0);
      let time = new Date().toISOString();
      if (isDesktop) {
        const result = await desktopCall('logs', { port: device.id, session, cursorOnly: true });
        if (!session || result.session !== session || device.session !== session) throw new Error('会话已变化，请在当前设备上重试。');
        seq = result.seq;
        time = result.time;
      }
      device.clearedThrough = seq;
      device.clearedAt = firmwareTime(time);
      device.lines = device.lines.filter((line) => line.seq > seq);
      device.logScrollTop = 0;
      device.follow = true;
      refreshDesktop();
    } catch (error) {
      feedback.value = error.message;
    } finally {
      device.clearingLogs = false;
    }
  }

  watch(
    () => [page.value, ...shownDevices.value.map((device) => [device.id, device.follow, device.lines.at(-1)?.seq].join(':'))],
    (next, previous) => {
      if (next[0] !== 'serial') return;
      for (const [index, device] of shownDevices.value.entries()) {
        if (next[0] === previous[0] && next[index + 1] === previous[index + 1]) continue;
        const surface = document.querySelector('[data-port="' + device.id + '"]');
        if (surface) surface.scrollTop = device.follow ? surface.scrollHeight : device.logScrollTop ?? 0;
      }
    },
    { flush: 'post' },
  );

  function appendLine(device, level, tag, message) {
    const time = new Date().toLocaleTimeString('zh-CN', {
      hour12: false, hour: '2-digit', minute: '2-digit', second: '2-digit', fractionalSecondDigits: 3,
    });
    device.lines.push({ seq: logCursor(device) + 1, time, level, tag, message });
  }

  async function resetDevice(device) {
    if (!device.online || device.reconnecting || device.resetting || device.resetSubmitting) return;
    if (isDesktop) {
      device.resetSubmitting = true;
      feedback.value = '';
      try {
        await serialAction('reset', device);
      } finally {
        device.resetSubmitting = false;
      }
      return;
    }
    device.resetting = true;
    appendLine(device, 'I', '预览操作', '模拟复位 ' + device.id);
    setTimeout(() => {
      appendLine(device, 'I', 'Boot', '模拟设备重新启动');
      appendLine(device, 'I', 'Application', 'state: idle');
      device.resetting = false;
      feedback.value = device.name + '已完成模拟复位';
    }, 400);
  }

  function logText(lines) {
    return lines.map((line) => (
      '#' + line.seq + ' ' + line.time + ' ' + (line.raw ?? (line.level + ' ' + line.tag + ': ' + line.message))
    )).join('\r\n');
  }

  function exportLogs(device) {
    const content = '# 芯工坊预览日志 · ' + device.name + ' · ' + device.id + '\r\n' + logText(device.lines);
    const url = URL.createObjectURL(new Blob(['\uFEFF', content, '\r\n'], { type: 'text/plain; charset=utf-8' }));
    const link = document.createElement('a');
    link.href = url;
    link.download = 'JimiStudio-' + device.id + '-preview.txt';
    link.click();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
    feedback.value = '已导出 ' + device.id + ' 的 ' + device.lines.length + ' 条日志';
  }

  async function copyText(value) {
    try {
      await navigator.clipboard.writeText(value);
      return true;
    } catch {
      return false;
    }
  }

  function openAgent() {
    agentRanges.value = shownDevices.value.flatMap((device) => {
      const path = pathFor(device.id);
      if (!path) return [];
      const latest = device.seq ?? device.lines.at(-1)?.seq ?? 0;
      return [{ port: device.id, session: device.session ?? '预览会话', path, latest,
        from: 1, to: latest, include: true, custom: false }];
    });
    question.value = compareDevice.value
      ? '请对照这两台设备的日志，指出行为发生分歧的时间，并引用对应日志序号。'
      : '请帮我看刚才发生了什么。如果有异常，请引用时间和日志序号。';
    copyStatus.value = '';
    drawer.value = 'agent';
    if (isDesktop) desktopCall('agent-grant').then(result => { agentGrant.value=result.target; }).catch(error => { copyStatus.value=error.message; });
  }

  function toggleAgentRange(range) {
    if (range.custom) {
      range.custom = false;
      return;
    }
    const device = devices.value.find((item) => item.id === range.port);
    if (device?.session === range.session && device.file === range.path) {
      range.latest = Math.max(range.latest, device.seq);
    }
    Object.assign(range, { from: 1, to: range.latest, custom: true });
  }

  async function setAgentGrant(revoke = false) {
    try {
      const device = selected.value;
      agentGrant.value = (await desktopCall('agent-grant', {revoke, port:device.id, mac:device.mac})).target;
      copyStatus.value = revoke ? '已撤销 Agent 烧录授权。' : `已授权 Agent 烧录 ${device.id}，有效期为本次应用运行。`;
    } catch (error) { copyStatus.value = error.message; }
  }

  async function copyAgent() {
    if (!agentCanCopy.value) return;
    if (await copyText(agentPrompt.value)) {
      copyStatus.value = '已复制，可以粘贴到 Agent 对话。';
    } else {
      const field = document.getElementById('agent-prompt');
      field.focus();
      field.select();
      copyStatus.value = '内容已选中，可按 Ctrl+C 复制。';
    }
  }

  async function copyAgentGuide() {
    agentGuideCopy.value = await copyText(agentGuide) ? 'copied' : 'manual';
    if (agentGuideCopy.value === 'manual') {
      await nextTick();
      const field = document.getElementById('agent-guide');
      field?.focus();
      field?.select();
    }
  }

  async function copyLogs(device) {
    feedback.value = await copyText(logText(filteredLines(device)))
      ? '已复制 ' + device.id + ' 的可见日志' : '复制未完成，可直接选择日志文本复制';
  }

  function copySelectedLogs(event) {
    const text = window.getSelection()?.toString();
    if (!text || !event.clipboardData) return;
    event.clipboardData.setData('text/plain', text);
    event.preventDefault();
  }

  async function openPath(device) {
    if (isDesktop) {
      await serialAction('open-log-directory', device);
      return;
    }
    pathDevice.value = device.id;
    copyStatus.value = '';
    drawer.value = 'path';
  }

  async function copyPath() {
    copyStatus.value = await copyText(drawerPath.value) ? '已复制路径。' : '可以手动选择路径后复制。';
  }

  function demonstrate(text) {
    demoNotice.value = text;
  }

  return {
    isDesktop, devices, pages, page, selectedId, compareId, compare, focusMode, readingMode, feedback, lastFlash, drawer, question,
    copyStatus, toolSearch, demoNotice, flashDevice, curl, selected, compareDevice, shownDevices,
    pinnedDevices, currentPage, onlineCount, drawerPath, agentPrompt, agentRanges, agentCanCopy, validAgentRange, toggleAgentRange, drawerTitle, drawerDescription, searchedTools,
    logSearch, openLogSearch, searchSession,
    selectPage, selectDevice, toggleCompare, closeDrawer, pickFromDrawer, toggleSearch, filteredLines, visibleReadingLines, onLogScroll, toggleLogFollow, unseenLogs, clearDisplayLogs, openFlash, chooseFlashPort,
    openAgent, copyAgent, copyAgentGuide, agentGuide, agentGuideCopy, copyLogs, copySelectedLogs, openPath, copyPath, demonstrate, resetDevice, exportLogs, connectionState, connectSelected, connectionHelp,
    ...flashFlow,
    ...tools,
    ...settings,
    baudRates, deviceBaud, changeBaud, txDraft, previousSerialCommand, sendSerialCommand, restoreFlashMonitor, openFlashReports, agentGrant, setAgentGrant,
    flashBusy, displayedFlashItems, flashSearch, flashPage, flashPageCount, flashTargetOpen, localImage, firmwareSize, firmwareTime, desktopJob, pickDesktopImage, pickingImage, addLocalFiles, clearLocalFiles, writeFirmware, serialAction,
  };
}

createApp({ template: '#workspace', setup, components: {
  StudioIcon,
  DialogClose, DialogContent, DialogDescription, DialogOverlay, DialogPortal, DialogRoot, DialogTitle,
  DropdownMenuContent, DropdownMenuItem, DropdownMenuLabel, DropdownMenuPortal, DropdownMenuRoot, DropdownMenuTrigger,
  PopoverContent, PopoverPortal, PopoverRoot, PopoverTrigger,
  RadioGroupItem, RadioGroupRoot,
} }).mount('#app');
