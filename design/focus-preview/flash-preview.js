import { computed, reactive, ref } from 'vue';

const catalog = [
  { id: 's3-ota', name: 'ESP32-S3 · 应用更新 v0.1.12', chip: 'ESP32-S3', note: 'OTA · 0x20000' },
  { id: 's3-full', name: 'ESP32-S3 · 工厂镜像 v0.2.1', chip: 'ESP32-S3', note: 'Full · 0x0' },
  { id: 'c3-full', name: 'ESP32-C3 · 工厂镜像 v0.2.1', chip: 'ESP32-C3', note: 'Full · 0x0' },
];

export function useFlashPreview(appendLine, onDone) {
  const cloudImages = ref(null);
  const flash = reactive({
    step: 'prepare', source: 'library', firmwareId: '', localFile: '',
    target: null, expectedMac: '', warning: '', progress: 0, segments: [],
  });
  const flashImage = computed(() => (
    flash.source === 'library' ? (cloudImages.value ?? catalog).find((item) => item.id === flash.firmwareId)
      : flash.segments.length ? { name: flash.segments.length === 1 ? flash.segments[0].name : flash.segments.length + ' 个 BIN 分段' }
        : flash.localFile ? { name: flash.localFile, note: '按 jimi-manifest.json 中的地址写入' } : undefined
  ));
  const flashBusy = computed(() => ['writing', 'verify', 'restore'].includes(flash.step));

  function prepareFlash(device) {
    if (flashBusy.value) return false;
    Object.assign(flash, {
      step: 'prepare', source: 'library', firmwareId: '', localFile: '',
      target: null, expectedMac: '', warning: '', progress: 0, segments: [],
    });
    chooseFlashTarget(device);
    return true;
  }

  function chooseFlashTarget(device) {
    if (flash.step !== 'prepare' || flashBusy.value) return;
    if (!device || (device.present === false) || (!device.online && !device.present) || device.resetting) {
      flash.target = null;
      flash.expectedMac = '';
      return;
    }
    flash.target = device;
    flash.expectedMac = device.mac;
    flash.warning = '';
  }

  function checkTarget() {
    const { target, expectedMac } = flash;
    const image = flashImage.value;
    if (!image) return '请先选择固件。';
    if (!target) return '请先选择目标设备。';
    if ((!target.online && !target.present) || target.mac !== expectedMac) return '目标设备已断开或身份发生变化，请重新选择。';
    if (image.chip && target.chip && image.chip !== target.chip) return '固件芯片型号与当前设备不一致，请更换固件。';
    if (flash.source === 'local' && flash.segments.length) return checkSegments();
    return '';
  }

  function checkSegments() {
    const ordered = [];
    let total = 0;
    for (const [index, part] of flash.segments.entries()) {
      const address = Number(part.offset);
      if (!/^0x[0-9a-f]+$/i.test(part.offset) || address >= 2 ** 32 || address % 4096) {
        return `第 ${index + 1} 段需要填写 4 KiB 对齐的十六进制地址。`;
      }
      total += part.size;
      ordered.push({ address, end: address + Math.ceil(part.size / 4096) * 4096, index });
    }
    if (total > 50 * 1024 * 1024 || ordered.some((part) => part.end > 2 ** 32)) return '分段地址超出范围，或总大小超过 50 MiB。';
    ordered.sort((a, b) => a.address - b.address);
    const collision = ordered.findIndex((part, index) => index && part.address < ordered[index - 1].end);
    if (collision !== -1) return `第 ${ordered[collision - 1].index + 1} 段和第 ${ordered[collision].index + 1} 段的擦除范围重叠。`;
    return '';
  }

  function checkFlash() {
    if (flash.step !== 'prepare') return;
    flash.warning = checkTarget();
    if (!flash.warning) flash.step = 'target';
  }

  function startFlash() {
    if (flash.step !== 'target' || flashBusy.value) return;
    flash.warning = checkTarget();
    if (flash.warning) return;
    const device = flash.target;
    const stages = [
      ['writing', 28, '模拟释放原串口监控，开始写入固件'],
      ['writing', 65, '模拟写入进度：65%'],
      ['verify', 91, '模拟写入完成，正在校验 Flash'],
      ['restore', 100, '模拟校验通过，恢复同一台设备的监控'],
    ];
    device.flashing = true;
    flash.step = 'writing';
    let index = 0;
    function advance() {
      const stage = stages[index++];
      if (stage) {
        const [step, progress, message] = stage;
        flash.step = step;
        flash.progress = progress;
        appendLine(device, 'I', 'Flash', message);
        setTimeout(advance, 480);
        return;
      }
      device.flashing = false;
      flash.step = 'complete';
      appendLine(device, 'I', 'Application', '模拟固件启动，串口监控已恢复');
      onDone(device);
    }
    advance();
  }

  return { catalog, cloudImages, flash, flashImage, flashBusy, prepareFlash, chooseFlashTarget, checkFlash, startFlash };
}
