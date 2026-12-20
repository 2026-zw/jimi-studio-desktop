import { computed, reactive, ref, watch } from 'vue';
import { API_CATEGORIES, API_ITEMS, STUDIO_ORIGIN } from '../shared/api-data';
import { httpMethods, parseCurl } from '../shared/curl';
import { catalogPreviewUrl, matchesFlashHistory, useCatalogPreview } from './catalog-preview';
import { isDesktop, sendHttpRequest } from './desktop-preview';

const firmwarePageSizes = [10, 20, 50, 100];
const firmwarePageSizeKey = 'jimi_firmware_page_size';

function loadFirmwarePageSize() {
  try {
    const saved = Number(localStorage.getItem(firmwarePageSizeKey));
    if (firmwarePageSizes.includes(saved)) return saved;
  } catch { /* The catalog still works when local storage is unavailable. */ }
  return 20;
}

export function useToolsPreview(selectPage, catalog, copyText, flashCount) {
  const catalogState = useCatalogPreview();
  const firmwares = ref([
    ...catalog.map((image) => ({
      ...image,
      product: image.chip,
      mode: image.note.split(' · ')[0],
      offset: image.note.split(' · ')[1],
      date: '2026-12-10',
      deleted: false,
    })),
    {
      id: 'archived', name: 'ESP32-S3 · 旧版应用 v0.1.9',
      product: 'ESP32-S3', mode: 'OTA', offset: '0x20000', date: '2026-12-06', deleted: true,
    },
  ]);
  const fwView = ref('library');
  const fwSearch = ref('');
  const fwProduct = ref('');
  const fwProductSearch = ref('');
  const fwMode = ref('');
  const fwFlashHistory = ref('');
  const fwDateStart = ref('');
  const fwDateEnd = ref('');
  const fwFilterOpen = ref(false);
  let filterDismissedByScroll = false;
  const fwSelection = ref([]);
  const fwEditor = ref('');
  const fwDraft = reactive({ id: '', name: '', product: 'ESP32-S3', mode: 'OTA', offset: '0x20000', file: '' });
  const fwNotice = ref('');
  const fwError = ref('');
  const fwBusy = ref(false);
  const fwMove = ref(null);
  const fwPurge = ref(null);
  const fwFailures = ref([]);
  const fwPage = ref(1);
  const fwPageSize = ref(loadFirmwarePageSize());
  const fwPageSizeOpen = ref(false);
  const libraryRows = computed(() => catalogState.live ? catalogState.rows.value : firmwares.value);
  const fwCatalogCount = computed(() => libraryRows.value.filter((item) => !item.deleted).length);
  const fwFavoriteCount = computed(() => libraryRows.value.filter((item) =>
    item.deleted === (fwView.value === 'trash') && catalogState.favorites.value.has(item.id)).length);
  const fwProducts = computed(() => [...new Set(libraryRows.value
    .filter((item) => item.deleted === (fwView.value === 'trash'))
    .map((item) => item.product).filter(Boolean))].sort());
  const fwFilteredProducts = computed(() => fwProducts.value.filter((product) => product.toLowerCase().includes(fwProductSearch.value.trim().toLowerCase())));
  const fwFilterCount = computed(() => [fwProduct.value, fwMode.value, fwDateStart.value || fwDateEnd.value, fwFlashHistory.value].filter(Boolean).length);
  const fwTrashCount = computed(() => libraryRows.value.filter((item) => item.deleted).length);
  const fwCanManage = isDesktop || !catalogState.live;
  const fwRows = computed(() => {
    const term = fwSearch.value.trim().toLowerCase();
    return libraryRows.value.filter((item) =>
      item.deleted === (fwView.value === 'trash') &&
      (!fwProduct.value || item.product === fwProduct.value) &&
      (!fwMode.value || item.mode === fwMode.value) &&
      (!fwDateStart.value || item.date >= fwDateStart.value) &&
      (!fwDateEnd.value || Boolean(item.date) && item.date <= fwDateEnd.value) &&
      (!fwFlashHistory.value || matchesFlashHistory(fwFlashHistory.value, flashCount(item.id))) &&
      (!catalogState.onlyFavorites.value || catalogState.favorites.value.has(item.id)) &&
      (!term || [item.name, item.product, item.mode, item.remark, item.originalName].some((value) =>
        typeof value === 'string' && value.toLowerCase().includes(term))));
  });
  const fwPageCount = computed(() => Math.max(1, Math.ceil(fwRows.value.length / fwPageSize.value)));
  const fwPageRows = computed(() => fwRows.value.slice((fwPage.value - 1) * fwPageSize.value, fwPage.value * fwPageSize.value));
  const visibleSelection = computed(() => fwRows.value.filter((item) => fwSelection.value.includes(item.id)).map((item) => item.id));
  const fwPageSelected = computed(() => fwPageRows.value.filter((row) => fwSelection.value.includes(row.id)).length);

  watch([fwSearch, fwProduct, fwMode, fwDateStart, fwDateEnd, fwFlashHistory, fwView, catalogState.onlyFavorites], () => {
    fwPage.value = 1;
    fwSelection.value = [];
  });
  watch(fwFilterOpen, (open) => {
    fwProductSearch.value = '';
    if (open) filterDismissedByScroll = false;
  });
  watch(fwPageCount, (max) => { fwPage.value = Math.min(fwPage.value, max); });

  function changeFwView(view) {
    fwView.value = view;
    fwSelection.value = [];
    fwNotice.value = '';
    fwFailures.value = [];
    if (catalogState.live) catalogState.syncCatalog();
  }

  function clearFwFilters() {
    fwFlashHistory.value = '';
    fwProduct.value = '';
    fwProductSearch.value = '';
    fwMode.value = '';
    fwDateStart.value = '';
    fwDateEnd.value = '';
  }

  function dismissFirmwareFilterOnScroll() {
    if (!fwFilterOpen.value) return;
    filterDismissedByScroll = true;
    fwFilterOpen.value = false;
  }

  function restoreFirmwareFilterFocus(event) {
    if (filterDismissedByScroll) event.preventDefault();
  }

  function toggleFirmwarePage() {
    const onPage = new Set(fwPageRows.value.map((row) => row.id));
    if (fwPageSelected.value === onPage.size) {
      fwSelection.value = fwSelection.value.filter((id) => !onPage.has(id));
    } else {
      fwSelection.value = [...new Set([...fwSelection.value, ...onPage])];
    }
  }

  function selectFilteredFirmware() {
    fwSelection.value = fwRows.value.map((row) => row.id);
  }

  function changeFirmwarePageSize(size) {
    if (!firmwarePageSizes.includes(size)) return;
    const firstRow = (fwPage.value - 1) * fwPageSize.value;
    fwPageSize.value = size;
    fwPage.value = Math.floor(firstRow / size) + 1;
    fwPageSizeOpen.value = false;
    try {
      localStorage.setItem(firmwarePageSizeKey, String(size));
    } catch { /* Keep the selected value in this window. */ }
  }

  async function moveFirmwares(ids, deleted, confirmed = false) {
    if (!fwCanManage || fwBusy.value || !ids.length) return;
    if (deleted && !confirmed) {
      fwMove.value = { ids: [...ids], name: ids.length === 1 ? libraryRows.value.find((item) => item.id === ids[0])?.name : '' };
      return;
    }
    fwBusy.value = true;
    fwMove.value = null;
    const action = deleted ? '移入回收站' : '恢复';
    try {
      let succeeded = ids;
      if (isDesktop) {
        const result = await catalogState.moveCatalogItems(ids, deleted);
        succeeded = result.succeeded;
        fwFailures.value = result.failures;
        fwNotice.value = `${action}成功 ${succeeded.length} 项${result.failures.length ? `，失败 ${result.failures.length} 项` : ''}。`;
      } else {
        for (const item of firmwares.value) {
          if (ids.includes(item.id)) item.deleted = deleted;
        }
        fwFailures.value = [];
        fwNotice.value = `已模拟${action} ${ids.length} 项。`;
      }
      fwSelection.value = fwSelection.value.filter((id) => !succeeded.includes(id));
    } finally {
      fwBusy.value = false;
    }
  }

  async function requestTrashClear() {
    if (!fwCanManage || fwBusy.value || fwView.value !== 'trash') return;
    fwBusy.value = true;
    fwNotice.value = '';
    fwFailures.value = [];
    try {
      const snapshot = isDesktop ? await catalogState.readTrash() : firmwares.value.filter((row) => row.deleted);
      if (snapshot.length) fwPurge.value = snapshot;
      else fwNotice.value = '回收站已空。';
    } catch (error) {
      fwNotice.value = '无法读取回收站，未执行清空。' + error.message;
    } finally {
      fwBusy.value = false;
    }
  }

  async function clearTrash() {
    if (!fwPurge.value || fwBusy.value) return;
    const snapshot = fwPurge.value;
    fwPurge.value = null;
    fwBusy.value = true;
    try {
      if (isDesktop) {
        const result = await catalogState.purgeTrash(snapshot);
        fwFailures.value = result.failures;
        fwNotice.value = `永久删除 ${result.succeeded.length} 项${result.skipped ? `，跳过 ${result.skipped} 项状态已变化的固件` : ''}${result.failures.length ? `，失败 ${result.failures.length} 项` : ''}。`;
        fwSelection.value = fwSelection.value.filter((id) => !result.succeeded.includes(id));
      } else {
        const requested = new Set(snapshot.map((row) => row.id));
        firmwares.value = firmwares.value.filter((row) => !row.deleted || !requested.has(row.id));
        fwSelection.value = [];
        fwNotice.value = `已模拟清空 ${snapshot.length} 项。`;
      }
    } catch (error) {
      fwNotice.value = '无法清空回收站。' + error.message;
    } finally {
      fwBusy.value = false;
    }
  }

  function editFirmware(row) {
    fwError.value = '';
    Object.assign(fwDraft, { id: '', name: '', product: 'ESP32-S3', mode: 'OTA', offset: '0x20000', file: '' });
    if (row) Object.assign(fwDraft, row);
    fwEditor.value = row ? 'edit' : 'upload';
  }

  function useFirmwareFile(event) {
    fwDraft.file = event.target.files[0]?.name ?? '';
    fwError.value = '';
  }

  function saveFirmware() {
    fwError.value = '';
    if (!fwDraft.product.trim()) {
      fwError.value = '请输入适用产品。';
      return;
    }
    if (fwEditor.value === 'upload' && (
      !fwDraft.file || (fwDraft.mode === '多段' ? !/\.zip$/i.test(fwDraft.file) : !/\.(bin|fw|ufw)$/i.test(fwDraft.file))
    )) {
      fwError.value = fwDraft.mode === '多段' ? '请选择多段 ZIP 固件。' : '请选择 BIN、FW 或 UFW 固件。';
      return;
    }
    const offset = fwDraft.mode === 'Full' ? '0x0' : fwDraft.offset.trim();
    if (fwDraft.mode === 'OTA' && (!/^0x[0-9a-f]+$/i.test(offset) || Number(offset) <= 0)) {
      fwError.value = 'OTA 固件需要非零十六进制地址。';
      return;
    }
    const row = {
      ...fwDraft,
      name: fwDraft.name.trim() || fwDraft.file,
      product: fwDraft.product.trim(),
      offset: fwDraft.mode === '多段' ? 'ZIP 清单' : offset,
    };
    if (!row.name) {
      fwError.value = '请填写固件名称。';
      return;
    }
    const index = firmwares.value.findIndex((item) => item.id === row.id);
    if (index >= 0) firmwares.value[index] = row;
    else firmwares.value.unshift({ ...row, id: 'preview-' + Date.now(), date: '本次预览', deleted: false });
    changeFwView('library');
    fwNotice.value = index >= 0 ? '已更新演示固件信息。' : '固件已加入演示列表。';
    fwEditor.value = '';
  }

  const request = reactive({ method: 'GET', url: STUDIO_ORIGIN + '/studio/api/health', body: '', form: [], followRedirects: false });
  let nextFieldId = 0;
  const field = (key = '', value = '') => ({ id: ++nextFieldId, key, value });
  const requestParams = ref([field()]);
  const requestHeaders = ref([field()]);
  const curlInput = ref('');
  const httpMode = ref('curl');
  const requestTab = ref('参数');
  const editingParams = computed(() => requestTab.value === '参数');
  const requestFields = computed(() => editingParams.value ? requestParams.value : requestHeaders.value);
  const paramsCount = computed(() => requestParams.value.filter((entry) => entry.key.trim()).length);
  const headersCount = computed(() => requestHeaders.value.filter((entry) => entry.key.trim()).length);
  const requestError = ref('');
  const curlNotice = ref('');
  const sending = ref(false);
  const sentRequest = ref('');
  const responseTab = ref('响应体');
  const response = ref(null);
  const httpCopyStatus = ref('');
  const responseText = computed(() => {
    if (!response.value) return '';
    return responseTab.value === '响应体' ? response.value.body
      : response.value.headers.map(([name, value]) => `${name}: ${value}`).join('\n');
  });

  async function copyHttp(text, label) {
    httpCopyStatus.value = await copyText(text) ? `已复制${label}。` : '复制失败，可选中文本后手动复制。';
  }

  function addRequestField() {
    requestFields.value.push(field());
  }

  function removeRequestField(id) {
    const target = editingParams.value ? requestParams : requestHeaders;
    target.value = target.value.filter((entry) => entry.id !== id);
    if (!target.value.length) target.value = [field()];
  }

  async function runRequest() {
    if (sending.value) return;
    requestError.value = '';
    httpCopyStatus.value = '';
    response.value = null;
    sentRequest.value = '';
    sending.value = true;
    try {
      if (!request.url.trim()) throw new Error('请输入请求地址。');
      const url = new URL(request.url, STUDIO_ORIGIN);
      if (!['https:', 'http:'].includes(url.protocol) || url.username || url.password || request.url.includes('{')) {
        throw new Error('请输入有效的 HTTP 地址，并填写路径参数。');
      }
      for (const row of requestParams.value) {
        if (row.key.trim()) url.searchParams.append(row.key.trim(), row.value);
      }
      url.hash = '';
      const headers = new Headers();
      for (const row of requestHeaders.value) {
        if (row.key.trim()) headers.append(row.key.trim(), row.value);
      }
      let body = request.body || undefined;
      let bodySummary = request.body;
      if (request.form.length) {
        const fields = new FormData();
        const summary = [];
        for (const row of request.form) {
          if (row.kind === 'file' && !row.file) throw new Error(`请选择字段 ${row.key} 的文件，再发送请求。`);
          fields.append(row.key, row.kind === 'file' ? row.file : row.value);
          summary.push(`${row.key} = ${row.kind === 'file' ? `${row.file.name} (${row.file.size} B)` : row.value}`);
        }
        const encoded = new Response(fields);
        headers.set('content-type', encoded.headers.get('content-type'));
        body = await encoded.blob();
        bodySummary = summary.join('\n');
      } else if (body !== undefined && !headers.has('content-type')) {
        headers.set('content-type', 'text/plain; charset=utf-8');
      }
      if (body !== undefined && ['GET', 'HEAD'].includes(request.method)) throw new Error('GET 和 HEAD 不发送请求体。');
      const prepared = { method: request.method, url: url.href, headers: [...headers], followRedirects: request.followRedirects };
      const lines = [`${prepared.method} ${prepared.url}`, ...prepared.headers.map(([key, value]) => `${key}: ${value}`)];
      sentRequest.value = lines.join('\n') + (bodySummary ? '\n\n' + bodySummary : '');
      requestTab.value = '已发送';
      responseTab.value = '响应体';
      if (isDesktop) {
        const result = await sendHttpRequest(prepared, body);
        if (!result.truncated && result.body) {
          try { result.body = JSON.stringify(JSON.parse(result.body), null, 2); } catch { /* Display non-JSON responses as text. */ }
        }
        response.value = result;
      } else {
        const isHealth = url.origin === STUDIO_ORIGIN && url.pathname === '/studio/api/health' && request.method === 'GET';
        const result = isHealth ? { ok: true, service: 'jimi-studio-api', preview: true } : { preview: true, method: request.method, url: url.href };
        response.value = { status: 200, statusText: 'OK', size: new TextEncoder().encode(JSON.stringify(result)).length,
          body: JSON.stringify(result, null, 2), headers: [['Content-Type', 'application/json'], ['X-Preview', 'true']] };
      }
    } catch (error) {
      requestError.value = error.message;
    } finally {
      sending.value = false;
    }
  }

  function importCurl(send) {
    if (sending.value) return;
    try {
      const parsed = parseCurl(curlInput.value);
      requestParams.value = [field()];
      const form = parsed.form.map((row) => ({ ...row, id: ++nextFieldId, file: null }));
      Object.assign(request, { method: parsed.method, url: parsed.url, body: parsed.body, form, followRedirects: parsed.followRedirects });
      requestHeaders.value = parsed.headers.map(({ key, value }) => field(key, value));
      if (!requestHeaders.value.length) requestHeaders.value = [field()];
      requestTab.value = parsed.bodyMode === 'none' ? '参数' : '请求体';
      const needsFiles = form.some((row) => row.kind === 'file');
      curlNotice.value = [parsed.managed.length ? `连接管理的请求头未导入（${parsed.managed.join('、')}）。` : '',
        needsFiles ? '请在请求体里选择命令引用的本地文件，再发送。' : ''].filter(Boolean).join(' ');
      response.value = null;
      sentRequest.value = '';
      requestError.value = '';
      if (!send || needsFiles) httpMode.value = 'editor';
      if (send && !needsFiles) runRequest();
    } catch (error) {
      curlNotice.value = '';
      requestError.value = error.message;
    }
  }

  function fillCurlExample() {
    curlInput.value = `curl '${STUDIO_ORIGIN}/studio/api/health'`;
    requestError.value = '';
  }

  const apiSearch = ref('');
  const apiId = ref('get-firmwares-list');
  const apiCategory = ref(API_CATEGORIES[0]);
  const apiGroups = computed(() => {
    const term = apiSearch.value.trim().toLowerCase();
    const categories = term ? API_CATEGORIES : [apiCategory.value];
    return categories.map((category) => ({
      category,
      items: API_ITEMS.filter((item) => item.category === category
        && (!term || [item.name, item.method, item.path].some((text) => text.toLowerCase().includes(term)))),
    })).filter((group) => group.items.length);
  });
  const activeApi = computed(() => {
    const items = apiGroups.value.flatMap(({ items }) => items);
    return items.find(({ id }) => id === apiId.value) ?? items[0];
  });
  const apiParams = computed(() => {
    const item = activeApi.value;
    return item ? [
      ['路径', item.pathParams], ['查询', item.queryParams], ['请求头', item.headers], ['请求体', item.bodyParams],
    ].flatMap(([place, parameters]) => (parameters ?? []).map((parameter) => ({ ...parameter, place }))) : [];
  });

  function chooseApiCategory(category) {
    apiCategory.value = category;
    apiSearch.value = '';
  }

  function tryApi() {
    const item = activeApi.value;
    if (!item || sending.value) return;
    Object.assign(request, {
      method: item.method, url: (item.baseUrl || STUDIO_ORIGIN) + item.path,
      body: item.bodyExample ?? '',
      form: [], followRedirects: false,
    });
    requestParams.value = [field()];
    requestHeaders.value = [field()];
    requestTab.value = request.body ? '请求体' : '参数';
    response.value = null;
    sentRequest.value = '';
    curlNotice.value = '';
    httpCopyStatus.value = '';
    httpMode.value = 'editor';
    requestError.value = '';
    selectPage('http');
  }


  return {
    firmwares, fwView, fwSearch, fwProduct, fwSelection, fwEditor, fwDraft, fwNotice, fwError,
    fwProducts, fwFilteredProducts, fwProductSearch, fwMode, fwDateStart, fwDateEnd, fwFlashHistory, fwFilterOpen, fwFilterCount,
    fwRows, fwPage, fwPageSize, fwPageCount, fwPageRows, fwPageSizeOpen, firmwarePageSizes, changeFirmwarePageSize,
    fwCatalogCount, fwFavoriteCount, fwTrashCount, libraryRows,
    fwCanManage, fwBusy, fwMove, fwPurge, fwFailures, visibleSelection, fwPageSelected, toggleFirmwarePage, selectFilteredFirmware, requestTrashClear, clearTrash,
    changeFwView, clearFwFilters, dismissFirmwareFilterOnScroll, restoreFirmwareFilterFocus, moveFirmwares, editFirmware, useFirmwareFile, saveFirmware,
    catalogPreviewUrl, fwLive: catalogState.live, fwLoading: catalogState.loading, fwSyncedAt: catalogState.syncedAt,
    fwSyncError: catalogState.syncError, fwFavorites: catalogState.favorites, onlyFavorites: catalogState.onlyFavorites,
    fwFavoritesError: catalogState.favoritesError, syncFirmware: catalogState.syncCatalog, toggleFavorite: catalogState.toggleFavorite,
    httpMethods, request, curlInput, httpMode, requestTab, editingParams, requestFields, paramsCount, headersCount,
    requestError, curlNotice, sending, sentRequest, responseTab, response, responseText, httpCopyStatus, copyHttp, runRequest, importCurl, fillCurlExample, addRequestField, removeRequestField,
    apiSearch, apiId, apiGroups, apiCategory, apiCategories: API_CATEGORIES, activeApi, apiParams, chooseApiCategory, tryApi,
  };
}
