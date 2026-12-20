import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue';
import { isDesktop } from './desktop-preview';

const preferenceKey = 'jimi_studio_hide_guide';
const steps = [
  { page: 'serial', title: '先接上设备', text: '在「监控」里选择 COM 口并连接。可以查看、导出日志，或点「给 Agent 看」分享本次会话。' },
  { page: 'flash', title: '选择设备并烧录', text: '在「烧录」里选目标设备，再从固件库或本地选择固件。写入前会核对设备身份。' },
  { page: 'http', title: '粘贴 cURL 测接口', text: '在「接口测试」里直接粘贴 cURL，发送后查看请求和响应。' },
  { page: 'plugins', title: '按需启用安卓投屏', text: '在「插件」打开安卓投屏开关。侧栏会出现「安卓投屏」。到「插件」可复用本机 scrcpy 或下载投屏依赖。' },
  { page: 'settings', title: '随时重看指引', text: '在「设置」里可以重看这份指引，也可以管理本机日志、下载位置和软件更新。' },
];

export function useFirstRunGuide() {
  const guideOpen = ref(false);
  const guideIndex = ref(0);
  const guideStep = computed(() => steps[guideIndex.value]);
  const guideTotal = steps.length;
  const guidePosition = ref({});

  function positionGuide() {
    if (!guideOpen.value) return;
    const anchor = document.querySelector(`[data-guide-page="${guideStep.value.page}"]`);
    const card = document.getElementById('first-run-guide');
    if (!anchor || !card) return;
    const { top, height, right } = anchor.getBoundingClientRect();
    const center = top + height / 2;
    const cardTop = Math.max(12, Math.min(center - 40, window.innerHeight - card.offsetHeight - 12));
    guidePosition.value = { top: cardTop + 'px', left: right + 18 + 'px', '--guide-arrow-top': center - cardTop + 'px' };
  }

  function startGuide() {
    guideIndex.value = 0;
    guideOpen.value = true;
    nextTick(positionGuide);
  }

  function closeGuide(remember = false) {
    guideOpen.value = false;
    if (remember) {
      try { localStorage.setItem(preferenceKey, '1'); } catch { /* Keep dismissed for this launch. */ }
    }
  }

  function moveGuide(direction) {
    const step = guideIndex.value + direction;
    if (step === guideTotal) closeGuide(true);
    else if (step >= 0) guideIndex.value = step;
  }

  watch(guideIndex, positionGuide, { flush: 'post' });
  onMounted(() => {
    if (!isDesktop) return;
    window.addEventListener('resize', positionGuide);
    let hidden = false;
    try { hidden = localStorage.getItem(preferenceKey) === '1'; } catch { /* Show the guide once for this launch. */ }
    if (!hidden) startGuide();
  });
  onUnmounted(() => window.removeEventListener('resize', positionGuide));

  return { guideOpen, guideIndex, guideStep, guideTotal, guidePosition, startGuide, closeGuide, moveGuide };
}
