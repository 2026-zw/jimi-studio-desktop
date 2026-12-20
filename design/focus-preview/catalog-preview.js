import { ref } from 'vue';
import { STUDIO_ORIGIN } from '../shared/api-data';
import { isDesktop } from './desktop-preview';

export const catalogPreviewUrl = 'http://127.0.0.1:4179/';
const storageKey = 'jimi_firmware_favorites';
const catalogDateTime = new Intl.DateTimeFormat('sv-SE', { timeZone: 'Asia/Shanghai', dateStyle: 'short', timeStyle: 'medium' });
const catalogDateMinute = new Intl.DateTimeFormat('sv-SE', { timeZone: 'Asia/Shanghai', dateStyle: 'short', timeStyle: 'short' });

export const flashHistoryOptions = {
  '': '全部',
  flashed: '已烧录',
  unflashed: '暂无记录',
};

export function matchesFlashHistory(filter, count) {
  return !filter || (count !== null && (filter === 'flashed' ? count > 0 : count === 0));
}

export function firmwareTime(value, shortTime = false) {
  if (!value) return '';
  const date = new Date(value);
  return Number.isNaN(date.valueOf()) ? '' : (shortTime ? catalogDateMinute : catalogDateTime).format(date);
}

export function firmwareSize(bytes) {
  if (!Number.isFinite(bytes) || bytes <= 0) return '';
  return bytes >= 1024 * 1024 ? `${(bytes / (1024 * 1024)).toFixed(2)} MB` : `${(bytes / 1024).toFixed(1)} KB`;
}

function loadFavorites() {
  try {
    const saved = JSON.parse(localStorage.getItem(storageKey) || '[]');
    return new Set(Array.isArray(saved) ? saved.filter((value) => typeof value === 'string') : []);
  } catch {
    return new Set();
  }
}

function toRow(item, deleted) {
  const id = typeof item?.id === 'string' ? item.id : '';
  if (!id || typeof item.name !== 'string') return null;
  const createdTime = firmwareTime(item.createdAt);
  const updatedTime = firmwareTime(item.updatedAt) || createdTime || firmwareTime(item.deletedAt);
  return {
    id, name: item.name,
    product: typeof item.product === 'string' ? item.product : '',
    mode: item.mode || '—',
    offset: item.offset || '—',
    size: item.sizeLabel || firmwareSize(item.size),
    date: updatedTime.slice(0, 10),
    updatedTime, createdTime,
    deletedAt: typeof item.deletedAt === 'string' ? item.deletedAt : '',
    sha256: typeof item.sha256 === 'string' ? item.sha256 : '',
    remark: typeof item.remark === 'string' ? item.remark : '',
    originalName: typeof item.originalName === 'string' ? item.originalName : '',
    downloadUrl: STUDIO_ORIGIN + '/studio/api/firmwares/' + encodeURIComponent(id) + '/download',
    deleted,
  };
}

export function useCatalogPreview() {
  const live = isDesktop || location.origin === new URL(catalogPreviewUrl).origin;
  const rows = ref([]);
  const loading = ref(false);
  const syncedAt = ref('');
  const syncError = ref('');
  const favorites = ref(loadFavorites());
  const onlyFavorites = ref(false);
  const favoritesError = ref('');
  let pending;
  let writing = false;

  async function readRows(deleted) {
    const root = isDesktop ? '/studio/api' : '/preview-api';
    const res = await fetch(root + '/firmwares' + (deleted ? '/trash' : ''), { cache: 'no-store' });
    if (!res.ok) throw new Error('目录暂时不可用（HTTP ' + res.status + '）');
    const result = await res.json();
    if (!Array.isArray(result)) throw new Error('目录格式有误');
    return result.map((item) => toRow(item, deleted)).filter(Boolean);
  }

  function syncCatalog() {
    if (!live || writing || pending) return pending;
    loading.value = true;
    syncError.value = '';
    pending = Promise.allSettled([readRows(false), readRows(true)]).then((results) => {
      const [active, trash] = results;
      if (active.status !== 'fulfilled') {
        syncError.value = syncedAt.value ? '暂时无法更新固件，仍显示上次读取的目录。' : '暂时无法读取固件目录。';
        return;
      }
      rows.value = [...active.value, ...(trash.status === 'fulfilled' ? trash.value : rows.value.filter((item) => item.deleted))];
      syncedAt.value = new Intl.DateTimeFormat('zh-CN', {
        timeZone: 'Asia/Shanghai', hour: '2-digit', minute: '2-digit', second: '2-digit',
      }).format(new Date());
      if (trash.status !== 'fulfilled') syncError.value = '回收站暂时无法读取。';
    }).finally(() => {
      loading.value = false;
      pending = undefined;
    });
    return pending;
  }

  async function purgeTrash(snapshot) {
    writing = true;
    const succeeded = [];
    const failures = [];
    let skipped = 0;
    try {
      await pending;
      const latest = new Map((await readRows(true)).map((item) => [item.id, item.deletedAt]));
      for (const entry of snapshot) {
        if (!latest.has(entry.id) || latest.get(entry.id) !== entry.deletedAt) {
          skipped++;
          continue;
        }
        try {
          const response = await fetch('/studio/api/firmwares/' + encodeURIComponent(entry.id) + '/permanent', { method: 'DELETE' });
          if (!response.ok) {
            const details = await response.json().catch(() => null);
            throw new Error(details?.message || details?.error || 'HTTP ' + response.status);
          }
          succeeded.push(entry.id);
        } catch (error) {
          failures.push({ id: entry.id, name: entry.name, reason: error.message });
        }
      }
      if (succeeded.length) {
        const removed = new Set(succeeded);
        rows.value = rows.value.filter((row) => !removed.has(row.id));
      }
    } finally {
      writing = false;
      await syncCatalog();
    }
    return { succeeded, skipped, failures };
  }

  async function moveCatalogItems(ids, deleted) {
    writing = true;
    const succeeded = [];
    const failures = [];
    try {
      await pending;
      for (const id of ids) {
        const name = rows.value.find((row) => row.id === id && row.deleted !== deleted)?.name ?? id;
        try {
          const suffix = deleted ? '' : '/restore';
          const response = await fetch('/studio/api/firmwares/' + encodeURIComponent(id) + suffix, {
            method: deleted ? 'DELETE' : 'POST',
          });
          if (!response.ok) {
            const details = await response.json().catch(() => null);
            throw new Error(details?.message || details?.error || 'HTTP ' + response.status);
          }
          succeeded.push(id);
        } catch (error) {
          failures.push({ id, name, reason: error.message });
        }
      }
      if (succeeded.length) {
        const changed = new Set(succeeded);
        rows.value = rows.value.map((row) => changed.has(row.id) ? { ...row, deleted } : row);
      }
    } finally {
      writing = false;
      await syncCatalog();
    }
    return { succeeded, failures };
  }

  function toggleFavorite(id) {
    const next = new Set(favorites.value);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    favorites.value = next;
    try {
      localStorage.setItem(storageKey, JSON.stringify([...next]));
      favoritesError.value = '';
    } catch {
      favoritesError.value = '当前浏览器无法保存收藏，关闭页面后可能丢失。';
    }
  }

  return { live, rows, loading, syncedAt, syncError, favorites, onlyFavorites, favoritesError, syncCatalog, moveCatalogItems, readTrash: () => readRows(true), purgeTrash, toggleFavorite };
}
