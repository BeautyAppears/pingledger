<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, shallowReactive, watch } from 'vue';
import {
  NButton, NCheckbox, NInput, NInputNumber, NPopconfirm, NPopover, NSelect,
  NSwitch, NTooltip, useMessage, type SelectOption,
} from 'naive-ui';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { getCurrentWindow, UserAttentionType } from '@tauri-apps/api/window';
import AppIcon from './AppIcon.vue';
import BatchAddModal from './BatchAddModal.vue';
import ClosePromptModal from './ClosePromptModal.vue';
import { MonitorClient } from './monitor';
import ResultsList from './ResultsList.vue';
import ResultsPage from './ResultsPage.vue';
import SettingsPage from './SettingsPage.vue';
import TrendDialog from './TrendDialog.vue';
import { themeMode } from './theme';
import {
  DEFAULT_GROUP, DEFAULT_INTERVAL, DEFAULT_TIMEOUT, MAX_INTERVAL, MAX_PACKETS,
  readSettings, validInterval, validPackets, validTarget, validTimeout,
  type CloseAction, type Host, type Settings,
} from './settings';
import {
  Series, bucketWindow, formatResultsJson, statsToSummary,
  type ProbeStatus, type Sample, type Summary, type TrendPoint, type WindowStats,
} from './statistics';
import { displayName, formatStamp, type RunDetail, type RunInfo } from './records';

const messageApi = useMessage();
const native = isTauri();
const hosts = ref<Host[]>([]);
const byId = computed(() => new Map(hosts.value.map((host) => [host.id, host])));
const series = shallowReactive<Record<string, Series>>(Object.create(null));
/** 样本在 Series 内部原地变更，用版本号驱动界面更新。 */
const seriesVersion = shallowReactive<Record<string, number>>(Object.create(null));
const emptySeries = new Series();
const errors = shallowReactive<Record<string, string>>(Object.create(null));
const ready = ref(false);
const running = ref(false);
const starting = ref(false);
const draining = ref(false);
const ending = ref(false);
const loadingHistory = ref(false);
const exporting = ref(false);
const exportNotice = ref<{ text: string; kind: 'empty' | 'info' | 'error' } | null>(null);
/** 连续失败达到阈值的告警目标：id → 最近一次异常描述。 */
const alerting = shallowReactive<Record<string, string>>(Object.create(null));
const alertingCount = computed(() => Object.keys(alerting).length);
const alertingNames = computed(() => Object.keys(alerting)
  .map((id) => byId.value.get(id)?.name || id)
  .join('、'));
const pendingSaves = ref(0);
const closing = ref(false);
const input = ref('');
const group = ref(DEFAULT_GROUP);
const addModalOpen = ref(false);
const batchFeedback = ref('');
const editingGroupId = ref<string | null>(null);
const query = ref('');
const filter = ref<string | null>(null);
const theme = themeMode;
const closeAction = ref<CloseAction>('tray');
const closeActionConfirmed = ref(false);
const closePromptOpen = ref(false);
const interval = ref<number | null>(DEFAULT_INTERVAL);
const timeout = ref<number | null>(DEFAULT_TIMEOUT);
const packets = ref<number | null>(0);
const saveResults = ref(true);
const sort = ref<'name' | 'average' | 'loss'>('name');
const sortDir = ref<'asc' | 'desc'>('asc');
const setupError = ref('');
const databaseError = ref('');
const saveError = ref('');
const page = ref<'monitor' | 'results' | 'settings'>('monitor');
const runs = ref<RunInfo[]>([]);
const runsLoading = ref(false);
const runsError = ref('');
/** 每个结果组里当前被取消勾选的目标数：run id → 个数。 */
const uncheckedCounts = ref<Record<number, number>>({});
/** 当前正在监测/暂停的结果组；关闭保存时为空，用 transient 表示内存会话。 */
const currentRun = ref<RunInfo | null>(null);
const transient = ref(false);
const transientStartedAt = ref(0);
const viewingRun = ref<RunInfo | null>(null);
const runStats = shallowReactive<Record<string, WindowStats>>(Object.create(null));
const renameId = ref<number | null>(null);
const trend = ref<{
  title: string;
  subtitle: string;
  since: number;
  until: number;
  summary: WindowStats['summary'] | null;
  points: TrendPoint[];
} | null>(null);
const trendLoading = ref(false);
const trendError = ref('');
/** 弹窗当前对应的目标与桶宽（null 表示自动）。 */
const trendHost = ref<Host | null>(null);
const trendBucket = ref<number | null>(null);
let lastInterval = DEFAULT_INTERVAL;
let lastTimeout = DEFAULT_TIMEOUT;
let lastPackets = 0;
let lastQueuedSettings = '';
let savePending: Promise<void> = Promise.resolve();
let closeListener: UnlistenFn | undefined;
let probeListener: UnlistenFn | undefined;
let trayListener: UnlistenFn | undefined;
let finishedListener: UnlistenFn | undefined;
let targetUpdateTimer: ReturnType<typeof setTimeout> | undefined;
let saveTimer: ReturnType<typeof setTimeout> | undefined;
let attentionAt = 0;
const failureStreak = new Map<string, number>();
const ALERT_STREAK = 3;
const emptySummary = new Series().summary();

const SORT_OPTIONS: SelectOption[] = [
  { label: '按名称', value: 'name' },
  { label: '按平均延迟', value: 'average' },
  { label: '按丢包率', value: 'loss' },
];

interface ProbeOutcome {
  id: string;
  sample: Sample | null;
  error: { code: string; message: string } | null;
}

const statusNames: Record<ProbeStatus, string> = {
  reply: '回包',
  timeout: '超时',
  unreachable: '不可达',
  legacy_unknown: '旧记录',
};

const groups = computed(() => {
  const counts = new Map<string, number>();
  for (const { group } of hosts.value) counts.set(group, (counts.get(group) ?? 0) + 1);
  return [...counts].map(([name, count]) => ({ name, count }));
});
const groupNames = computed(() => groups.value.map(({ name }) => name));
const hostGroupOptions = computed<SelectOption[]>(() => {
  const names = new Set<string>([DEFAULT_GROUP]);
  for (const name of groupNames.value) names.add(name);
  return [...names].map((name) => ({ label: name, value: name }));
});
/** 左侧当前激活的是分组（上半部）还是保存的结果（下半部），两者互斥。 */
const scope = ref<'group' | 'run'>('group');
/** 是否处在某个保存结果的目标范围内（查看该结果或继续该结果）。 */
const runScope = ref(false);
/** 该结果组包含的目标 id；表格与探测范围都只作用于它们。 */
const runTargets = ref<string[]>([]);
const runTargetSet = computed(() => new Set(runTargets.value));
/** 当前作用域里的目标：结果视图只看该结果的目标，其余按选中的分组。 */
const scopedHosts = computed(() => {
  const base = runScope.value
    ? hosts.value.filter(({ id }) => runTargetSet.value.has(id))
    : hosts.value;
  return base.filter((host) => filter.value === null || host.group === filter.value);
});
const scopedName = computed(() => filter.value ?? '全部目标');
/** 校验与提示里描述当前范围的说法。 */
const scopeLabel = computed(() => (runScope.value ? '该结果' : '「' + scopedName.value + '」'));
/** 行内重置的含义随场景变化：结果视图只清本次结果，实时视图清全部历史。 */
const resetHint = computed(() => (runScope.value ? '只清空该目标在本次结果里的样本' : '重置样本'));
const activeCount = computed(() => scopedHosts.value.filter(({ active }) => active).length);
/** 当前是否存在结果组/内存会话（运行或暂停）。 */
const sessionActive = computed(() => running.value || !!currentRun.value || transient.value);
const canOperate = computed(() => ready.value && native && !closing.value
  && !starting.value && !draining.value && !loadingHistory.value);
const currentTimeouts = computed(() => (viewingRun.value ? 0 : scopedHosts.value
  .filter(({ id }) => !errors[id] && lastOf(id)?.status === 'timeout').length));

const filteredHosts = computed(() => {
  const search = query.value.trim().toLowerCase();
  return scopedHosts.value
    .filter((host) => (host.name + ' ' + host.host).toLowerCase().includes(search));
});

const selectionState = computed(() => {
  const enabled = filteredHosts.value.filter(({ active }) => active).length;
  if (!enabled) return 'none';
  return enabled === filteredHosts.value.length ? 'all' : 'mixed';
});
const selectionDisabled = computed(() => !ready.value || !filteredHosts.value.length
  || closing.value || !!viewingRun.value);

/** 样本在 Series 内部原地累加，读版本号建立依赖，变化时才重新统计。 */
function statsOf(id: string): Summary {
  void seriesVersion[id];
  if (viewingRun.value) {
    const record = runStats[id];
    return record ? statsToSummary(record) : emptySummary;
  }
  return (series[id] ?? emptySeries).summary();
}

/** 记录视图里不显示实时探测错误，只展示该记录的数据。 */
function liveError(id: string): string {
  return viewingRun.value ? '' : (errors[id] ?? '');
}

function lastOf(id: string): Sample | null {
  void seriesVersion[id];
  return series[id]?.last ?? null;
}

function seriesOf(id: string): Series {
  return series[id] ?? (series[id] = new Series());
}

function entriesOf(list: readonly Host[]) {
  const factor = sortDir.value === 'asc' ? 1 : -1;
  return list
    .map((host) => ({ host, stats: statsOf(host.id) }))
    .sort((a, b) => {
      const byName = () => a.host.name.localeCompare(b.host.name, 'zh-CN') || a.host.host.localeCompare(b.host.host);
      if (sort.value === 'name') return byName() * factor;
      const first = a.stats[sort.value];
      const second = b.stats[sort.value];
      if (first === second) return byName();
      if (first === null) return 1;
      if (second === null) return -1;
      return (first - second) * factor;
    });
}

function toggleSort(column: 'name' | 'average' | 'loss'): void {
  if (sort.value === column) {
    sortDir.value = sortDir.value === 'asc' ? 'desc' : 'asc';
  } else {
    sort.value = column;
    sortDir.value = 'asc';
  }
}

function toggleSortDir(): void {
  sortDir.value = sortDir.value === 'asc' ? 'desc' : 'asc';
}

const visible = computed(() => entriesOf(filteredHosts.value));
/** 勾选「启用」的目标：批量操作与复制 JSON 只针对它们，不受当前筛选影响。 */
const checkedHosts = computed(() => hosts.value.filter(({ active }) => active));
const checkedEntries = computed(() => entriesOf(checkedHosts.value));

function probeTargets(): { id: string; host: string }[] {
  return scopedHosts.value.filter(({ active }) => active).map(({ id, host }) => ({ id, host }));
}

const monitor = new MonitorClient(
  (command, args) => invoke(command, args),
  native,
  () => running.value,
);

function errorMessage(error: unknown): string {
  if (typeof error === 'object' && error !== null && 'message' in error && typeof error.message === 'string') {
    return error.message;
  }
  return String(error);
}

function formatMs(value: number | null): string {
  return value === null ? '—' : value.toFixed(1);
}

function formatCurrent(sample: Sample | null): string {
  if (!sample) return '—';
  if (sample.status !== 'reply') return statusNames[sample.status];
  return sample.ms === 0 ? '<1' : formatMs(sample.ms);
}

function setVisibleTargets(action: 'select' | 'clear' | 'invert'): void {
  for (const host of filteredHosts.value) {
    host.active = action === 'invert' ? !host.active : action === 'select';
  }
}

function openAddModal(): void {
  if (!ready.value || closing.value || !!viewingRun.value) return;
  if (scope.value === 'group' && filter.value) {
    group.value = filter.value;
  } else if (!group.value.trim()) {
    group.value = DEFAULT_GROUP;
  }
  batchFeedback.value = '';
  addModalOpen.value = true;
}

function batchAdd(): void {
  const targetGroup = group.value.trim() || DEFAULT_GROUP;
  const existing = new Set(hosts.value.filter(({ group }) => group === targetGroup).map(({ host }) => host.toLowerCase()));
  const invalid: string[] = [];
  const invalidLines: number[] = [];
  let added = 0;
  let duplicates = 0;
  input.value.split(/\r?\n/).forEach((line, index) => {
    const [host, ...words] = line.trim().split(/\s+/);
    if (!host) return;
    if (!validTarget(host)) {
      invalid.push(line);
      invalidLines.push(index + 1);
      return;
    }
    const key = host.toLowerCase();
    if (existing.has(key)) {
      duplicates++;
      return;
    }
    existing.add(key);
    hosts.value.push({
      id: crypto.randomUUID(), host, name: words.join(' ') || host, group: targetGroup, active: true,
    });
    added++;
  });
  const details = ['已添加 ' + added + ' 个目标'];
  if (duplicates) details.push('跳过 ' + duplicates + ' 个重复目标');
  if (invalidLines.length) {
    const lines = invalidLines.slice(0, 5).join('、') + (invalidLines.length > 5 ? ' 等' : '');
    details.push('第 ' + lines + ' 行地址无效');
  }
  const summary = details.join(' · ');
  input.value = invalid.join('\n');
  if (invalidLines.length) {
    batchFeedback.value = summary;
    showToast(summary, 'warning');
  } else {
    batchFeedback.value = '';
    addModalOpen.value = false;
    showToast(summary, added ? 'success' : 'warning');
  }
  if (added && exportNotice.value?.kind === 'empty') exportNotice.value = null;
}

function openGroupPicker(host: Host): void {
  if (closing.value || !!viewingRun.value) return;
  editingGroupId.value = editingGroupId.value === host.id ? null : host.id;
}

function changeHostGroup(host: Host, nextRaw: string | null): void {
  editingGroupId.value = null;
  const targetGroup = (nextRaw ?? '').trim() || DEFAULT_GROUP;
  if (targetGroup === host.group) return;
  const duplicate = hosts.value.some((item) => (
    item.id !== host.id
    && item.group === targetGroup
    && item.host.toLowerCase() === host.host.toLowerCase()
  ));
  if (duplicate) {
    showToast('分组「' + targetGroup + '」里已存在 ' + host.host, 'warning');
    return;
  }
  const previousGroup = host.group;
  host.group = targetGroup;
  if (filter.value === previousGroup && !groups.value.some(({ name }) => name === previousGroup)) {
    filter.value = null;
  }
  showToast('已将 ' + (host.name || host.host) + ' 移至「' + targetGroup + '」', 'success');
}

function removeHost(host: Host): void {
  if (editingGroupId.value === host.id) editingGroupId.value = null;
  hosts.value = hosts.value.filter(({ id }) => id !== host.id);
  delete series[host.id];
  delete seriesVersion[host.id];
  delete errors[host.id];
  delete alerting[host.id];
  failureStreak.delete(host.id);
  syncAttention();
  if (filter.value === host.group && !groups.value.some(({ name }) => name === host.group)) filter.value = null;
  // 历史样本不会再被读到，跟着目标一起删，否则库会随增删无限增长。
  if (native) {
    void invoke('forget_host', { id: host.id }).catch((error) => {
      databaseError.value = errorMessage(error);
    });
  }
}

function confirmRemoveHost(host: Host): void {
  const label = host.name || host.host;
  removeHost(host);
  showToast('已删除目标 ' + label);
}

/** 清空这些目标的样本：内存统计归零、数据库历史删除、连续失败告警解除。 */
function clearSamples(targets: readonly Host[]): void {
  if (!targets.length) return;
  let cleared = false;
  for (const { id } of targets) {
    series[id] = new Series();
    seriesVersion[id] = (seriesVersion[id] ?? 0) + 1;
    // 连续失败告警由样本结果累积而来，样本清空后一并解除。
    failureStreak.delete(id);
    if (alerting[id]) {
      delete alerting[id];
      cleared = true;
    }
  }
  if (cleared) syncAttention();
  if (native) {
    void invoke('reset_samples', { ids: targets.map(({ id }) => id) }).catch((error) => {
      databaseError.value = errorMessage(error);
    });
  }
}

/** 行内重置：结果视图里只清该结果的数据，实时视图仍清该目标的全部历史。 */
async function resetSamples(host: Host): Promise<void> {
  if (closing.value) return;
  const label = host.name || host.host;
  const run = viewingRun.value ?? (runScope.value ? currentRun.value : null);
  if (!native || !run) {
    clearSamples([host]);
    showToast('已重置 ' + label + ' 的样本');
    return;
  }
  try {
    await invoke('reset_run_samples', { host: host.id, run: run.id });
  } catch (error) {
    databaseError.value = errorMessage(error);
    return;
  }
  delete errors[host.id];
  if (alerting[host.id]) {
    delete alerting[host.id];
    syncAttention();
  }
  failureStreak.delete(host.id);
  if (viewingRun.value) {
    try {
      applyRunDetail(await invoke<RunDetail>('load_run_stats', { id: run.id }));
    } catch (error) {
      databaseError.value = errorMessage(error);
    }
  } else {
    series[host.id] = new Series();
    seriesVersion[host.id] = (seriesVersion[host.id] ?? 0) + 1;
    try {
      const ids = await invoke<string[]>('run_targets', { id: run.id });
      // 已勾选的目标即使样本刚被清空也仍属于该结果，等后续样本重新累积。
      if (host.active && !ids.includes(host.id)) ids.push(host.id);
      runTargets.value = ids;
    } catch (error) {
      databaseError.value = errorMessage(error);
    }
  }
  await loadRuns();
  showToast('已重置 ' + label + ' 在本次结果里的样本');
}

/** 表头批量重置：清空所有勾选「启用」的目标的样本。 */
function resetCheckedSamples(): void {
  if (!ready.value || closing.value) return;
  const targets = checkedHosts.value;
  if (!targets.length) {
    showToast('请先勾选要重置样本的目标', 'error');
    return;
  }
  clearSamples(targets);
  showToast('已重置 ' + targets.length + ' 个目标的样本');
}

/** 表头批量删除：删除所有勾选「启用」的目标，历史样本随之删除。 */
function removeCheckedHosts(): void {
  if (!ready.value || closing.value) return;
  const targets = checkedHosts.value;
  if (!targets.length) {
    showToast('请先勾选要删除的目标', 'error');
    return;
  }
  for (const host of targets) removeHost(host);
  showToast('已删除 ' + targets.length + ' 个目标');
}

/** 连续失败达到阈值就告警；恢复回包后自动解除。 */
function noteOutcome(id: string, detail: string | null): void {
  if (detail === null) {
    failureStreak.delete(id);
    if (alerting[id]) {
      delete alerting[id];
      syncAttention();
    }
    return;
  }
  const count = (failureStreak.get(id) ?? 0) + 1;
  failureStreak.set(id, count);
  if (count < ALERT_STREAK || alerting[id]) return;
  alerting[id] = detail;
  const name = byId.value.get(id)?.name || id;
  showToast(name + ' 连续 ' + count + ' 次探测异常：' + detail, 'error');
  syncAttention();
}

/** 窗口标题和任务栏闪烁只表达「有目标异常」，最多每 30 秒提醒一次。 */
function syncAttention(): void {
  if (!native) return;
  const count = Object.keys(alerting).length;
  const window = getCurrentWindow();
  void window.setTitle(count ? 'PingLedger — ' + count + ' 个目标异常' : 'PingLedger').catch(() => undefined);
  void invoke('set_alert_count', { count }).catch(() => undefined);
  if (count && Date.now() - attentionAt > 30_000) {
    attentionAt = Date.now();
    void window.requestUserAttention(UserAttentionType.Critical).catch(() => undefined);
  }
}

function clearAlerts(): void {
  failureStreak.clear();
  for (const id of Object.keys(alerting)) delete alerting[id];
  syncAttention();
}

/** Rust 调度线程把每个探测结果作为事件推回来，这里只负责落内存。 */
function handleProbe({ id, sample, error }: ProbeOutcome): void {
  if (!byId.value.has(id)) {
    // 探测在途时目标被删除：把刚落库的样本也清掉，避免留下孤儿记录。
    if (native) void invoke('forget_host', { id }).catch(() => undefined);
    return;
  }
  if (sample) {
    // 结果组不再按时间窗裁剪，只由 Series 自身保留最近 10,000 条。
    seriesOf(id).push(sample, Number.NEGATIVE_INFINITY);
    seriesVersion[id] = (seriesVersion[id] ?? 0) + 1;
    delete errors[id];
    noteOutcome(id, sample.status === 'reply' ? null : (statusNames[sample.status] ?? '探测异常'));
    return;
  }
  if (!error || error.code === 'closing') return;
  if (error.code === 'database') {
    databaseError.value = error.message;
    void pause();
  } else {
    errors[id] = error.message;
    noteOutcome(id, error.message);
  }
}

function resetSeries(loaded?: Record<string, Sample[]>): void {
  for (const host of hosts.value) {
    series[host.id] = loaded ? Series.from(loaded[host.id] ?? []) : new Series();
    seriesVersion[host.id] = (seriesVersion[host.id] ?? 0) + 1;
    delete errors[host.id];
  }
}

function clearRunStats(): void {
  for (const id of Object.keys(runStats)) delete runStats[id];
}

function validateRunInput(): boolean {
  if (!validInterval(interval.value) || !validTimeout(timeout.value)) {
    showToast('请检查探测间隔和超时设置', 'error');
    return false;
  }
  if (!validPackets(packets.value)) {
    showToast('每目标包数须在 0–' + MAX_PACKETS + ' 内', 'error');
    return false;
  }
  if (!activeCount.value) {
    showToast(scopeLabel.value + '里没有启用的目标', 'error');
    return false;
  }
  // 先落库，Rust 侧的白名单校验才能通过。
  flushSettings();
  return true;
}

async function runSession(
  runId: number | null,
  persist: boolean,
  seriesMode: 'clear' | 'keep' | 'load',
): Promise<boolean> {
  if (!native || !ready.value || loadingHistory.value || starting.value || draining.value || running.value) {
    return false;
  }
  if (!validateRunInput()) return false;
  // 无论从结果页还是托盘发起，启动后都回到实时表格。
  page.value = 'monitor';
  // validateRunInput 已确认这三项是合法整数，这里是数字收窄而非重新校验。
  lastInterval = Number(interval.value);
  lastTimeout = Number(timeout.value);
  lastPackets = Number(packets.value);
  databaseError.value = '';
  clearAlerts();
  starting.value = true;
  try {
    await savePending;
    if (seriesMode === 'load' && runId !== null) {
      // 载入该结果全部目标的历史（包括当前未勾选的），表格才不会缺行。
      const ids = runScope.value && runTargets.value.length
        ? runTargets.value.filter((id) => byId.value.has(id))
        : probeTargets().map(({ id }) => id);
      const loaded = await invoke<Record<string, Sample[]>>('load_run_history', { id: runId, ids });
      resetSeries(loaded);
    } else if (seriesMode === 'clear') {
      resetSeries();
    }
    running.value = true;
    const record = await monitor.start(lastInterval, lastTimeout, probeTargets(), {
      packets: lastPackets,
      save: persist,
      run: runId,
    });
    if (record) {
      currentRun.value = record;
      transient.value = false;
      void loadRuns();
    } else {
      currentRun.value = null;
      // 继续未保存的会话时沿用最初的时间起点，趋势窗口不会因此被截断。
      if (!transient.value) transientStartedAt.value = Date.now();
      transient.value = true;
    }
    return true;
  } catch (error) {
    running.value = false;
    // 启动失败时什么都不算在跑：清掉待定状态，避免留下无法结束的空组。
    currentRun.value = null;
    transient.value = false;
    databaseError.value = errorMessage(error);
    // 启动失败时确保 Rust 侧没有残留的探测线程。
    void monitor.pause().catch(() => undefined);
    return false;
  } finally {
    starting.value = false;
  }
}

async function startNew(): Promise<void> {
  if (!native) return;
  scope.value = 'group';
  runScope.value = false;
  runTargets.value = [];
  viewingRun.value = null;
  clearRunStats();
  currentRun.value = null;
  transient.value = false;
  await runSession(null, saveResults.value, 'clear');
}

async function continueSession(): Promise<void> {
  if (!native) return;
  if (viewingRun.value) {
    const run = viewingRun.value;
    // 空结果组（还没有任何样本）没有目标可锁，退回按当前配置范围继续。
    if (!runTargets.value.length) runScope.value = false;
    viewingRun.value = null;
    currentRun.value = run;
    transient.value = false;
    const started = await runSession(run.id, true, 'load');
    if (!started) {
      // 没能续上时退回查看状态，避免留下一个挂着的结果组。
      currentRun.value = null;
      viewingRun.value = run;
      runScope.value = true;
    }
    return;
  }
  if (currentRun.value) {
    await runSession(currentRun.value.id, true, 'keep');
    return;
  }
  if (transient.value) {
    await runSession(null, false, 'keep');
  }
}

/** 左侧点分组：只切换监测范围；启动仍由用户点「开始监测」。 */
async function selectGroup(name: string | null): Promise<void> {
  if (!ready.value || closing.value || starting.value || draining.value
    || loadingHistory.value || ending.value) return;
  // 已经选中这个分组：保持当前状态，不打断正在进行的监测。
  if (scope.value === 'group' && filter.value === name) {
    page.value = 'monitor';
    return;
  }
  page.value = 'monitor';
  // 上下互斥：切到分组前先结束正在继续的结果组。
  if (sessionActive.value) await endSession();
  viewingRun.value = null;
  clearRunStats();
  scope.value = 'group';
  runScope.value = false;
  runTargets.value = [];
  filter.value = name;
}

function startOrContinue(): void {
  if (running.value) return;
  if (sessionActive.value || viewingRun.value) void continueSession();
  else void startNew();
}

async function endSession(): Promise<void> {
  if (!native || closing.value || ending.value) return;
  ending.value = true;
  try {
    await finishSession();
  } finally {
    ending.value = false;
  }
}

async function finishSession(): Promise<void> {
  if (running.value) await pause();
  const run = currentRun.value;
  currentRun.value = null;
  transient.value = false;
  viewingRun.value = null;
  // 结果组结束后没有任何保存结果处于激活态，回到分组作用域。
  scope.value = 'group';
  runScope.value = false;
  runTargets.value = [];
  clearRunStats();
  resetSeries();
  if (!run) {
    showToast('本次结果未保存');
    return;
  }
  try {
    const record = await invoke<RunInfo>('finish_run', {
      id: run.id,
      fallbackName: formatStamp(Date.now()),
    });
    if (record.sampleCount === 0) {
      await invoke('delete_run', { id: record.id });
      showToast('本次没有样本，未生成结果', 'warning');
    } else {
      showToast('已保存为「' + record.name + '」', 'success');
    }
    await loadRuns();
  } catch (error) {
    databaseError.value = errorMessage(error);
  }
}

function newTest(): void {
  viewingRun.value = null;
  clearRunStats();
  resetSeries();
  currentRun.value = null;
  transient.value = false;
  scope.value = 'group';
  runScope.value = false;
  runTargets.value = [];
  page.value = 'monitor';
}

function pause(): Promise<void> {
  running.value = false;
  clearAlerts();
  if (!native) return Promise.resolve();
  draining.value = true;
  // MonitorClient 会把并发的暂停合并成一次 IPC，并保证排在启动之后。
  return monitor.pause()
    .catch((error) => {
      databaseError.value = errorMessage(error);
    })
    .finally(() => {
      draining.value = false;
      void loadRuns();
    });
}

/** 目标、间隔或超时变化时同步给调度线程；运行中才需要。 */
function syncTargets(): void {
  if (!native || !running.value) return;
  // 新增目标要先落库，Rust 侧的白名单校验才能通过。
  flushSettings();
  void savePending
    .then(() => monitor.update(lastInterval, lastTimeout, probeTargets()))
    .catch((error) => {
      databaseError.value = errorMessage(error);
    });
}

function settingsValue(): string {
  const settings: Settings = {
    hosts: hosts.value,
    theme: theme.value,
    closeAction: closeAction.value,
    closeActionConfirmed: closeActionConfirmed.value,
    packets: lastPackets,
    saveResults: saveResults.value,
    interval: lastInterval,
    timeout: lastTimeout,
    trendBucket: trendBucket.value,
  };
  return JSON.stringify(settings);
}

function persistSettings(value: string): void {
  pendingSaves.value++;
  savePending = savePending.then(async () => {
    try {
      if (native) await invoke('save_config', { value });
      else localStorage.setItem('pingledger', value);
      saveError.value = '';
    } catch (error) {
      saveError.value = '配置保存失败：' + errorMessage(error);
    } finally {
      pendingSaves.value--;
    }
  });
}

/** 关窗或启动前把未落盘的改动（含防抖等待中与同步写入）立刻排队保存。 */
function flushSettings(): void {
  if (!ready.value) return;
  if (validInterval(interval.value)) lastInterval = interval.value;
  if (validTimeout(timeout.value)) lastTimeout = timeout.value;
  if (validPackets(packets.value)) lastPackets = packets.value;
  const hadTimer = saveTimer !== undefined;
  if (hadTimer) {
    clearTimeout(saveTimer);
    saveTimer = undefined;
  }
  const value = settingsValue();
  if (!hadTimer && value === lastQueuedSettings && !saveError.value) return;
  lastQueuedSettings = value;
  persistSettings(value);
}

watch([hosts, theme, closeAction, closeActionConfirmed, packets, saveResults, interval, timeout, trendBucket], () => {
  if (!ready.value) return;
  if (validInterval(interval.value)) lastInterval = interval.value;
  if (validTimeout(timeout.value)) lastTimeout = timeout.value;
  if (validPackets(packets.value)) lastPackets = packets.value;
  const value = settingsValue();
  if (value === lastQueuedSettings && !saveError.value) return;
  lastQueuedSettings = value;
  // 备注逐字输入时不必每次都写出整份配置。
  if (saveTimer !== undefined) clearTimeout(saveTimer);
  saveTimer = setTimeout(() => {
    saveTimer = undefined;
    persistSettings(value);
  }, 300);
}, { deep: true });

// 全部目标取消勾选后没有可探测的对象，直接停掉，避免界面显示运行中却空转。
watch(activeCount, (count) => {
  if (!running.value || count > 0 || closing.value) return;
  showToast('没有启用的目标，监测已暂停', 'warning');
  void pause();
});

async function writeClipboard(text: string): Promise<void> {
  if (navigator.clipboard?.writeText) {
    try {
      await navigator.clipboard.writeText(text);
      return;
    } catch {
      // 回退到 execCommand，兼容非安全上下文或剪贴板权限受限的环境。
    }
  }
  const textarea = document.createElement('textarea');
  textarea.value = text;
  textarea.setAttribute('readonly', '');
  textarea.style.position = 'fixed';
  textarea.style.opacity = '0';
  textarea.style.pointerEvents = 'none';
  document.body.appendChild(textarea);
  try {
    textarea.select();
    if (!document.execCommand('copy')) {
      throw new Error('无法写入剪贴板');
    }
  } finally {
    textarea.remove();
  }
}

function showToast(text: string, kind: 'info' | 'success' | 'warning' | 'error' = 'info'): void {
  messageApi[kind](text, { duration: kind === 'error' ? 3500 : 2500 });
}

async function copyJson(): Promise<void> {
  if (!hosts.value.length) {
    showToast('当前没有可复制的目标。', 'error');
    return;
  }
  if (!checkedEntries.value.length) {
    showToast('请先勾选要复制的目标。', 'error');
    return;
  }
  const items = checkedEntries.value;
  try {
    await writeClipboard(formatResultsJson(items));
    showToast('已复制 ' + items.length + ' 个目标的 JSON。', 'success');
  } catch (error) {
    showToast('复制失败：' + errorMessage(error), 'error');
  }
}

/** 单行复制：只复制这一目标的统计 JSON，且要求该目标已勾选「启用」。 */
async function copyTargetJson(host: Host): Promise<void> {
  if (!host.active) {
    showToast('请先勾选「启用」再复制该目标的 JSON。', 'error');
    return;
  }
  try {
    await writeClipboard(formatResultsJson([{ host, stats: statsOf(host.id) }]));
    showToast('已复制 ' + (host.name || host.host) + ' 的 JSON。', 'success');
  } catch (error) {
    showToast('复制失败：' + errorMessage(error), 'error');
  }
}

async function exportSamples(run: RunInfo | null): Promise<void> {
  if (exporting.value) return;
  if (!native) {
    exportNotice.value = { text: '请在桌面应用中导出 XLSX。', kind: 'info' };
    return;
  }
  if (!hosts.value.length) {
    exportNotice.value = { text: '当前没有可导出的目标。', kind: 'empty' };
    return;
  }
  if (!run) {
    exportNotice.value = { text: '没有可导出的结果组；未保存的会话不会写入数据库。', kind: 'empty' };
    showToast('没有可导出的结果组', 'error');
    return;
  }
  // 只传目标信息和结果组 id，样本由 Rust 直接查库写入，避免大 JSON 过 IPC。
  const targets = hosts.value.map(({ id, name, host, group }) => ({ id, name, host, group }));
  exporting.value = true;
  exportNotice.value = null;
  try {
    const result = await invoke<{ path: string; samples: number } | null>('export_xlsx', {
      targets, since: run.startedAt, run: run.id,
    });
    exportNotice.value = {
      text: result
        ? '已导出 ' + targets.length + ' 个目标、' + result.samples + ' 条样本到 ' + result.path
        : '已取消导出。',
      kind: 'info',
    };
  } catch (error) {
    exportNotice.value = { text: '导出失败：' + errorMessage(error), kind: 'error' };
  } finally {
    exporting.value = false;
  }
}

function exportXlsx(): void {
  void exportSamples(viewingRun.value ?? currentRun.value);
}

async function loadRuns(): Promise<void> {
  if (!native) return;
  runsLoading.value = true;
  try {
    runs.value = await invoke<RunInfo[]>('list_runs');
    runsError.value = '';
    void loadUncheckedCounts();
  } catch (error) {
    runsError.value = errorMessage(error);
  } finally {
    runsLoading.value = false;
  }
}

/** 结果列表标注：这些结果组里有多少个目标当前已被取消勾选。 */
async function loadUncheckedCounts(): Promise<void> {
  if (!native) return;
  const inactive = hosts.value.filter(({ active }) => !active).map(({ id }) => id);
  if (!inactive.length) {
    uncheckedCounts.value = {};
    return;
  }
  try {
    uncheckedCounts.value = await invoke<Record<number, number>>('count_unchecked_targets', {
      hosts: inactive,
    });
  } catch {
    // 标注只是辅助信息，失败时保持原样，不影响结果列表本身。
  }
}

/** 把一次结果详情落到表格状态：统计与目标集都只属于该结果。 */
function applyRunDetail(detail: RunDetail): void {
  clearRunStats();
  for (const [id, stats] of Object.entries(detail.stats)) runStats[id] = stats;
  viewingRun.value = detail.run;
  runTargets.value = Object.keys(detail.stats);
  runScope.value = true;
  scope.value = 'run';
  filter.value = null;
}

async function viewRun(run: RunInfo): Promise<void> {
  if (!native || starting.value || draining.value || loadingHistory.value) return;
  // 上下互斥：查看保存结果前先结束正在继续的结果组。
  if (sessionActive.value) await endSession();
  loadingHistory.value = true;
  try {
    const detail = await invoke<RunDetail>('load_run_stats', { id: run.id });
    applyRunDetail(detail);
    page.value = 'monitor';
    databaseError.value = '';
  } catch (error) {
    databaseError.value = errorMessage(error);
  } finally {
    loadingHistory.value = false;
  }
}

async function removeRun(run: RunInfo): Promise<void> {
  if (sessionActive.value) {
    showToast('请先结束当前监测，再删除结果', 'error');
    return;
  }
  const label = displayName(run);
  try {
    await invoke('delete_run', { id: run.id });
    if (viewingRun.value?.id === run.id) {
      viewingRun.value = null;
      runScope.value = false;
      runTargets.value = [];
      clearRunStats();
      resetSeries();
    }
    if (currentRun.value?.id === run.id) currentRun.value = null;
    if (renameId.value === run.id) renameId.value = null;
    await loadRuns();
    showToast('已删除结果「' + label + '」', 'success');
  } catch (error) {
    runsError.value = errorMessage(error);
  }
}

async function renameRun(run: RunInfo, name: string): Promise<void> {
  const trimmed = name.trim();
  if (!trimmed || trimmed === run.name) return;
  try {
    const record = await invoke<RunInfo>('rename_run', { id: run.id, name: trimmed });
    const index = runs.value.findIndex((item) => item.id === record.id);
    if (index >= 0) runs.value[index] = record;
    if (currentRun.value?.id === record.id) currentRun.value = record;
    if (viewingRun.value?.id === record.id) viewingRun.value = record;
  } catch (error) {
    runsError.value = errorMessage(error);
  }
}

function requestRename(run: RunInfo): void {
  renameId.value = run.id;
  page.value = 'results';
  void loadRuns();
}

function openResults(): void {
  page.value = 'results';
  void loadRuns();
}

async function continueViewed(run: RunInfo): Promise<void> {
  if (!native || starting.value || draining.value || loadingHistory.value) return;
  // 上下互斥：继续某个结果组前先结束正在继续的另一个组。
  if (sessionActive.value) await endSession();
  loadingHistory.value = true;
  try {
    // 先拿到该结果包含的目标，续测只作用于这些目标。
    runTargets.value = await invoke<string[]>('run_targets', { id: run.id });
  } catch (error) {
    databaseError.value = errorMessage(error);
    return;
  } finally {
    loadingHistory.value = false;
  }
  runScope.value = runTargets.value.length > 0;
  viewingRun.value = run;
  scope.value = 'run';
  filter.value = null;
  page.value = 'monitor';
  await continueSession();
}

let trendRequest = 0;

/** 打开或刷新一个目标的整体曲线；默认沿用上次选择的桶宽。 */
async function openTrend(host: Host, bucket: number | null = trendBucket.value, keep = false): Promise<void> {
  const title = host.name || host.host;
  trendHost.value = host;
  trendBucket.value = bucket;
  const viewing = viewingRun.value;
  const run = viewing ?? currentRun.value;
  if (run) {
    if (viewing && !runStats[host.id]) {
      showToast('这个结果没有该目标的样本', 'error');
      return;
    }
    const since = run.startedAt;
    const until = viewing ? (viewing.endedAt ?? Date.now()) : Date.now();
    const subtitle = '结果 · ' + displayName(run) + (viewing ? '' : '（进行中）');
    const request = ++trendRequest;
    if (!keep || !trend.value) {
      trend.value = { title, subtitle, since, until, summary: null, points: [] };
    } else {
      trend.value = { ...trend.value, title, subtitle, since, until };
    }
    trendLoading.value = true;
    trendError.value = '';
    try {
      const stats = await invoke<WindowStats>('load_window_stats', {
        id: host.id, since, until, run: run.id, bucket,
      });
      if (request !== trendRequest) return;
      trend.value = { ...trend.value!, summary: stats.summary, points: stats.points };
    } catch (error) {
      if (request === trendRequest) trendError.value = errorMessage(error);
    } finally {
      if (request === trendRequest) trendLoading.value = false;
    }
    return;
  }
  if (transient.value) {
    const samples = seriesOf(host.id).snapshot();
    if (!samples.length) {
      showToast('当前没有可查看的样本', 'error');
      return;
    }
    const since = transientStartedAt.value || samples[0].ts;
    const until = Date.now();
    const stats = bucketWindow(samples, since, until, bucket);
    trend.value = {
      title,
      subtitle: '本次结果 · 未保存',
      since,
      until,
      summary: stats.summary,
      points: stats.points,
    };
    trendLoading.value = false;
    trendError.value = '';
    return;
  }
  showToast('当前没有可查看的样本', 'error');
}

/** 弹窗里切换分桶粒度：保持当前目标，按新宽度重新聚合。 */
function reloadTrend(bucket: number | null): void {
  const host = trendHost.value;
  if (!host) return;
  void openTrend(host, bucket, true);
}

function closeTrend(): void {
  trendRequest++;
  trend.value = null;
  trendHost.value = null;
  // 记住分桶选择，下次打开弹窗继续沿用。
  trendError.value = '';
  trendLoading.value = false;
}

/** 托盘「退出」：落盘、停探测、回收 WAL 后真正关闭窗口。 */
async function quitApplication(): Promise<void> {
  if (closing.value) return;
  closing.value = true;
  await pause();
  flushSettings();
  try {
    if (pendingSaves.value) {
      await savePending;
    }
    if (saveError.value) {
      closing.value = false;
      return;
    }
    await invoke('begin_shutdown').catch(() => undefined);
    await getCurrentWindow().destroy();
  } catch (error) {
    saveError.value = '关闭窗口失败：' + errorMessage(error);
    closing.value = false;
  }
}

/** 收进系统托盘：先把未落盘配置保存，再隐藏窗口继续后台探测。 */
async function hideToTray(): Promise<void> {
  if (!native || closing.value) return;
  try {
    flushSettings();
    if (pendingSaves.value) {
      await savePending;
    }
    // 保存失败也不能把窗口卡住：配置还在内存里，退出前仍会再尝试保存。
    if (saveError.value) {
      showToast(saveError.value, 'error');
    }
    await getCurrentWindow().hide();
  } catch (error) {
    showToast('收进托盘失败：' + errorMessage(error), 'error');
  }
}

/** 首次点击关闭弹窗里的选择回调。 */
function onClosePromptChoose(action: CloseAction, remember: boolean): void {
  if (remember) {
    closeAction.value = action;
    closeActionConfirmed.value = true;
  }
  if (action === 'quit') {
    void quitApplication();
  } else {
    void hideToTray();
  }
}

onMounted(async () => {
  try {
    const raw = native ? await invoke<string>('load_config') : localStorage.getItem('pingledger');
    const settings = readSettings(raw);
    hosts.value = settings.hosts;
    theme.value = settings.theme;
    closeAction.value = settings.closeAction;
    closeActionConfirmed.value = settings.closeActionConfirmed;
    packets.value = lastPackets = settings.packets;
    saveResults.value = settings.saveResults;
    interval.value = lastInterval = settings.interval;
    timeout.value = lastTimeout = settings.timeout;
    trendBucket.value = settings.trendBucket;
    lastQueuedSettings = settingsValue();
    if (native) {
      // 历史遗留的孤儿样本（目标已从配置里消失）顺手清掉，界面上没有任何入口能再看到它们。
      void invoke('prune_orphan_samples', { ids: settings.hosts.map(({ id }) => id) }).catch(() => undefined);
      probeListener = await listen<ProbeOutcome>('probe-result', ({ payload }) => handleProbe(payload));
      finishedListener = await listen<{ rounds: number }>('monitor-finished', ({ payload }) => {
        if (!running.value) return;
        running.value = false;
        clearAlerts();
        showToast('已完成每目标 ' + payload.rounds + ' 个包，可继续或结束', 'success');
        void loadRuns();
      });
      trayListener = await listen<string>('tray-command', ({ payload }) => {
        if (payload === 'quit') {
          void quitApplication();
        } else if (payload === 'start') {
          startOrContinue();
        } else if (payload === 'pause') {
          void pause();
        }
      });
      const window = getCurrentWindow();
      closeListener = await window.onCloseRequested(async (event) => {
        event.preventDefault();
        if (closing.value || closePromptOpen.value) return;
        // 首次点击关闭（或在设置页设为「关闭时询问」）时，由用户决定收进托盘还是直接退出。
        if (!closeActionConfirmed.value) {
          closePromptOpen.value = true;
          return;
        }
        if (closeAction.value === 'quit') {
          void quitApplication();
          return;
        }
        await hideToTray();
      });
    }
    ready.value = true;
    void loadRuns();
  } catch (error) {
    setupError.value = errorMessage(error);
  }
});
// 目标增删、启停或改名后同步给调度线程，合并连续编辑避免频繁 IPC。
watch([hosts, interval, timeout], () => {
  if (!running.value) return;
  if (targetUpdateTimer !== undefined) clearTimeout(targetUpdateTimer);
  targetUpdateTimer = setTimeout(() => {
    targetUpdateTimer = undefined;
    syncTargets();
  }, 300);
}, { deep: true });
onUnmounted(() => {
  if (targetUpdateTimer !== undefined) clearTimeout(targetUpdateTimer);
  if (saveTimer !== undefined) clearTimeout(saveTimer);
  void pause();
  probeListener?.();
  finishedListener?.();
  trayListener?.();
  closeListener?.();
});
</script>

<template>
  <main>
    <aside>
      <div class="side-top">
        <div class="brand">
          <AppIcon name="pulse" :size="20" class="brand-mark" />
          <div class="brand-text">
            <span class="brand-name">PingLedger</span>
            <small>0.1.2</small>
          </div>
        </div>
        <nav aria-label="目标分组">
          <button
            type="button"
            class="group-button"
            :class="{ chosen: scope === 'group' && filter === null }"
            :aria-pressed="scope === 'group' && filter === null"
            title="切换到全部目标"
            @click="selectGroup(null)"
          >
            <span class="group-label">
              <AppIcon name="folder" :size="13" class="group-icon" />
              <span class="group-name">全部目标</span>
            </span>
            <span class="group-count">{{ hosts.length }}</span>
          </button>
          <button
            v-for="item in groups"
            :key="item.name"
            type="button"
            class="group-button"
            :class="{ chosen: scope === 'group' && filter === item.name }"
            :aria-pressed="scope === 'group' && filter === item.name"
            :title="item.name + ' · 切换监测范围'"
            @click="selectGroup(item.name)"
          >
            <span class="group-label">
              <AppIcon name="tag" :size="12" class="group-icon" />
              <span class="group-name">{{ item.name }}</span>
            </span>
            <span class="group-count">{{ item.count }}</span>
          </button>
        </nav>
      </div>
      <ResultsList
        :runs="runs"
        :current-id="scope === 'run' ? currentRun?.id ?? null : null"
        :viewing-id="viewingRun?.id ?? null"
        :session-active="sessionActive"
        :loading="runsLoading"
        :error="runsError"
        @open="viewRun"
        @rename="requestRename"
        @remove="removeRun"
        @show-all="openResults"
      />
    </aside>

    <section class="workspace">
      <nav class="top-tabs" aria-label="页面">
        <button
          type="button"
          class="top-tab"
          :class="{ chosen: page === 'monitor' }"
          :aria-pressed="page === 'monitor'"
          @click="page = 'monitor'"
        >
          <AppIcon name="activity" :size="14" />
          <span>监测</span>
        </button>
        <button
          type="button"
          class="top-tab"
          :class="{ chosen: page === 'results' }"
          :aria-pressed="page === 'results'"
          @click="openResults"
        >
          <AppIcon name="history" :size="14" />
          <span>保存结果列表</span>
          <span v-if="runs.length" class="tab-count">{{ runs.length }}</span>
        </button>
        <button
          type="button"
          class="top-tab"
          :class="{ chosen: page === 'settings' }"
          :aria-pressed="page === 'settings'"
          @click="page = 'settings'"
        >
          <AppIcon name="settings" :size="14" />
          <span>设置</span>
        </button>
        <span class="controls-spacer"></span>
        <span v-if="sessionActive" class="running-badge" :class="{ paused: !running }" role="status">
          <span class="status-dot" aria-hidden="true"></span>
          {{ running ? '监测中' : '已暂停' }} · {{ activeCount }} 个目标
        </span>
      </nav>

      <div v-show="page === 'monitor'" class="page monitor-page">
        <h1 class="visually-hidden">网络监测</h1>

        <div class="controls">
          <div class="control-field">
            <span class="field-label">探测间隔</span>
            <NInputNumber
              v-model:value="interval"
              size="small"
              :min="250"
              :max="MAX_INTERVAL"
              :step="100"
              :precision="0"
              :show-button="false"
              :status="validInterval(interval) ? undefined : 'error'"
              :disabled="!ready || running || closing"
              placeholder="1000"
              class="num-input"
            >
              <template #suffix><span class="input-unit">ms</span></template>
            </NInputNumber>
          </div>

          <div class="control-field">
            <span class="field-label">超时时间</span>
            <NInputNumber
              v-model:value="timeout"
              size="small"
              :min="100"
              :max="5000"
              :step="100"
              :precision="0"
              :show-button="false"
              :status="validTimeout(timeout) ? undefined : 'error'"
              :disabled="!ready || running || closing"
              placeholder="1000"
              class="num-input"
            >
              <template #suffix><span class="input-unit">ms</span></template>
            </NInputNumber>
          </div>

          <div class="control-field">
            <NTooltip :delay="250">
              <template #trigger>
                <span class="field-label">每目标包数</span>
              </template>
              填 0 表示持续监测，正整数表示每个目标发完指定包数后自动暂停
            </NTooltip>
            <NInputNumber
              v-model:value="packets"
              size="small"
              :min="0"
              :max="MAX_PACKETS"
              :step="10"
              :precision="0"
              :show-button="false"
              :status="validPackets(packets) ? undefined : 'error'"
              :disabled="!ready || running || closing"
              placeholder="0 = 持续"
              class="num-input packets-input"
            >
              <template #suffix><span class="input-unit">{{ packets === 0 ? '持续' : '包' }}</span></template>
            </NInputNumber>
          </div>

          <NTooltip :delay="250">
            <template #trigger>
              <div class="control-switch">
                <NSwitch
                  v-model:value="saveResults"
                  size="small"
                  :disabled="!ready || closing || sessionActive || !!viewingRun"
                />
                <span class="switch-label" :class="{ disabled: !ready || closing || sessionActive || !!viewingRun }">
                  保存结果
                </span>
              </div>
            </template>
            开启后写入本地数据库并可归档导出；关闭则样本仅留在内存中
          </NTooltip>

          <div class="session-actions">
            <template v-if="running">
              <NButton
                size="small"
                type="primary"
                :loading="draining"
                :disabled="closing"
                @click="pause"
              >
                <template #icon><AppIcon name="pause" :size="13" /></template>
                {{ draining ? '停止中…' : '暂停监测' }}
              </NButton>
              <NButton
                size="small"
                :loading="ending"
                :disabled="draining || closing"
                @click="endSession"
              >
                <template #icon><AppIcon name="square" :size="12" /></template>
                结束监测
              </NButton>
            </template>
            <template v-else-if="viewingRun">
              <NButton
                size="small"
                type="primary"
                :loading="starting"
                :disabled="!canOperate"
                @click="continueSession"
              >
                <template #icon><AppIcon name="play" :size="13" /></template>
                {{ starting ? '启动中…' : '继续监测' }}
              </NButton>
              <NButton size="small" :disabled="starting || closing" @click="newTest">
                开始新测试
              </NButton>
            </template>
            <template v-else-if="currentRun || transient">
              <NButton
                size="small"
                type="primary"
                :loading="starting"
                :disabled="!canOperate"
                @click="continueSession"
              >
                <template #icon><AppIcon name="play" :size="13" /></template>
                {{ starting ? '启动中…' : '继续监测' }}
              </NButton>
              <NButton
                size="small"
                :loading="ending"
                :disabled="starting || closing"
                @click="endSession"
              >
                <template #icon><AppIcon name="square" :size="12" /></template>
                结束监测
              </NButton>
            </template>
            <NButton
              v-else
              size="small"
              type="primary"
              :loading="starting"
              :disabled="!canOperate"
              @click="startNew"
            >
              <template #icon><AppIcon name="play" :size="13" /></template>
              {{ starting ? '启动中…' : '开始监测' }}
            </NButton>
          </div>

          <span class="controls-spacer"></span>

          <div class="export-actions">
            <NButton
              size="small"
              :loading="exporting"
              :disabled="!ready || loadingHistory || closing"
              @click="exportXlsx"
            >
              <template #icon><AppIcon name="download" :size="14" /></template>
              {{ exporting ? '导出中…' : '导出 XLSX' }}
            </NButton>
            <NTooltip :delay="250">
              <template #trigger>
                <NButton
                  size="small"
                  :disabled="!ready || loadingHistory || closing"
                  @click="copyJson"
                >
                  <template #icon><AppIcon name="copy" :size="14" /></template>
                  复制 JSON
                </NButton>
              </template>
              复制已勾选目标的统计 JSON
            </NTooltip>
          </div>
        </div>

        <p
          v-if="exportNotice"
          class="notice export-notice"
          :class="{ error: exportNotice.kind === 'error' }"
          :role="exportNotice.kind === 'error' ? 'alert' : 'status'"
        >
          {{ exportNotice.text }}
        </p>

        <p v-if="setupError || databaseError || saveError" class="notice error" role="alert">
          {{ setupError || databaseError || saveError }}
        </p>

        <div v-if="viewingRun" class="notice record-banner" role="status">
          <span>
            正在查看结果：<strong>{{ displayName(viewingRun) }}</strong> ·
            {{ formatStamp(viewingRun.startedAt) }}<template v-if="viewingRun.endedAt"> – {{ formatStamp(viewingRun.endedAt) }}</template>
            · {{ viewingRun.sampleCount }} 条样本
          </span>
          <NButton size="tiny" secondary type="primary" @click="newTest">返回实时</NButton>
        </div>

        <div class="panel monitor-panel">
          <div class="toolbar">
            <NInput
              v-model:value="query"
              size="small"
              clearable
              class="search-input"
              aria-label="搜索目标"
              placeholder="搜索 IP、域名或备注"
            >
              <template #prefix>
                <AppIcon name="search" :size="14" class="search-prefix-icon" />
              </template>
            </NInput>

            <div class="sort-group">
              <NSelect
                v-model:value="sort"
                size="small"
                :options="SORT_OPTIONS"
                aria-label="目标排序"
                class="sort-select"
              />
              <NTooltip :delay="250">
                <template #trigger>
                  <NButton
                    size="small"
                    secondary
                    class="sort-dir-btn"
                    :aria-label="sortDir === 'asc' ? '当前升序，点击切换降序' : '当前降序，点击切换升序'"
                    @click="toggleSortDir"
                  >
                    <template #icon>
                      <AppIcon :name="sortDir === 'asc' ? 'arrow-up' : 'arrow-down'" :size="14" />
                    </template>
                  </NButton>
                </template>
                {{ sortDir === 'asc' ? '升序（点击切换降序）' : '降序（点击切换升序）' }}
              </NTooltip>
            </div>

            <span v-if="currentTimeouts" class="timeout-badge" role="status">{{ currentTimeouts }} 个目标超时</span>
            <NTooltip v-if="alertingCount" :delay="150">
              <template #trigger>
                <span class="timeout-badge alert-badge" role="status">
                  {{ alertingCount }} 个目标连续异常
                </span>
              </template>
              异常目标：{{ alertingNames }}
            </NTooltip>
            <span v-if="pendingSaves" class="saving">保存中…</span>

            <NTooltip :delay="250">
              <template #trigger>
                <NButton
                  size="small"
                  type="primary"
                  secondary
                  :disabled="!ready || closing || !!viewingRun"
                  @click="openAddModal"
                >
                  <template #icon><AppIcon name="plus" :size="14" /></template>
                  添加目标
                </NButton>
              </template>
              {{ viewingRun ? '查看历史结果时不可添加目标' : '批量添加 IP 或域名目标' }}
            </NTooltip>
          </div>

          <div class="scroll" tabindex="0" role="region" aria-label="探测结果">
            <table class="monitor-table" aria-label="目标监测结果">
              <colgroup>
                <col class="col-enable"><col class="col-target"><col class="col-trend">
                <col class="col-current"><col class="col-value"><col class="col-pair">
                <col class="col-value"><col class="col-value"><col class="col-value">
                <col class="col-count"><col class="col-action">
              </colgroup>
              <thead>
                <tr>
                  <th scope="col">
                    <div class="enable-header">
                      <NCheckbox
                        size="small"
                        :disabled="selectionDisabled"
                        :checked="selectionState === 'all'"
                        :indeterminate="selectionState === 'mixed'"
                        @update:checked="setVisibleTargets(selectionState === 'all' ? 'clear' : 'select')"
                      />
                      <span>启用</span>
                      <button
                        type="button"
                        class="invert-btn"
                        :disabled="selectionDisabled"
                        title="反选当前筛选结果"
                        @click="setVisibleTargets('invert')"
                      >
                        反选
                      </button>
                    </div>
                  </th>
                  <th scope="col">
                    <button
                      type="button"
                      class="sort-th left"
                      :class="{ active: sort === 'name' }"
                      title="按名称排序"
                      @click="toggleSort('name')"
                    >
                      <span>目标 / 备注</span>
                      <AppIcon
                        :name="sort === 'name' ? (sortDir === 'asc' ? 'arrow-up' : 'arrow-down') : 'arrow-up-down'"
                        :size="12"
                        class="sort-th-icon"
                      />
                    </button>
                  </th>
                  <th scope="col" title="点击可查看整个时间窗的整体曲线">趋势</th>
                  <th scope="col" title="最近一次探测结果">当前</th>
                  <th scope="col" title="时间窗口内所有回包的平均延迟">
                    <button
                      type="button"
                      class="sort-th right"
                      :class="{ active: sort === 'average' }"
                      @click="toggleSort('average')"
                    >
                      <AppIcon
                        :name="sort === 'average' ? (sortDir === 'asc' ? 'arrow-up' : 'arrow-down') : 'arrow-up-down'"
                        :size="12"
                        class="sort-th-icon"
                      />
                      <span>平均</span>
                    </button>
                  </th>
                  <th scope="col" title="回包延迟的最小值与最大值">最小 / 最大</th>
                  <th scope="col" title="P95：95% 的样本延迟不超过该值，忽略最慢 5% 的尖刺">P95</th>
                  <th scope="col" title="超时 + 不可达 占总样本的比例">
                    <button
                      type="button"
                      class="sort-th right"
                      :class="{ active: sort === 'loss' }"
                      @click="toggleSort('loss')"
                    >
                      <AppIcon
                        :name="sort === 'loss' ? (sortDir === 'asc' ? 'arrow-up' : 'arrow-down') : 'arrow-up-down'"
                        :size="12"
                        class="sort-th-icon"
                      />
                      <span>丢包 %</span>
                    </button>
                  </th>
                  <th scope="col" title="相邻两次成功回包延迟差的绝对值平均，遇到超时/不可达会断开">抖动</th>
                  <th scope="col" title="实时视图最多加载 10,000 条；保存的结果显示该结果的全部样本">样本</th>
                  <th scope="col" title="批量操作只作用于勾选「启用」的目标">
                    <span class="visually-hidden">批量操作</span>
                    <div class="actions">
                      <NPopconfirm
                        :disabled="!ready || closing || !!viewingRun || !checkedHosts.length"
                        placement="bottom-end"
                        :positive-button-props="{ type: 'warning', size: 'tiny' }"
                        :negative-button-props="{ size: 'tiny' }"
                        positive-text="重置"
                        negative-text="取消"
                        @positive-click="resetCheckedSamples"
                      >
                        <template #trigger>
                          <button
                            class="row-action"
                            type="button"
                            :title="checkedHosts.length ? '批量重置已勾选的 ' + checkedHosts.length + ' 个目标样本' : '请先勾选要重置样本的目标'"
                            aria-label="批量重置已选择目标的样本"
                            :disabled="!ready || closing || !!viewingRun || !checkedHosts.length"
                          >
                            <AppIcon name="rotate-ccw" :size="14" />
                          </button>
                        </template>
                        确定清空已勾选的 {{ checkedHosts.length }} 个目标的全部样本？
                      </NPopconfirm>

                      <span class="row-action-spacer" aria-hidden="true"></span>

                      <NPopconfirm
                        :disabled="!ready || closing || !!viewingRun || !checkedHosts.length"
                        placement="bottom-end"
                        :positive-button-props="{ type: 'error', size: 'tiny' }"
                        :negative-button-props="{ size: 'tiny' }"
                        positive-text="删除"
                        negative-text="取消"
                        @positive-click="removeCheckedHosts"
                      >
                        <template #trigger>
                          <button
                            class="row-action danger-hover"
                            type="button"
                            :title="checkedHosts.length ? '批量删除已勾选的 ' + checkedHosts.length + ' 个目标' : '请先勾选要删除的目标'"
                            aria-label="批量删除已选择目标"
                            :disabled="!ready || closing || !!viewingRun || !checkedHosts.length"
                          >
                            <AppIcon name="trash" :size="14" />
                          </button>
                        </template>
                        确定删除已勾选的 {{ checkedHosts.length }} 个目标及其所有历史样本？
                      </NPopconfirm>
                    </div>
                  </th>
                </tr>
              </thead>
              <tbody>
                <tr v-for="{ host, stats } in visible" :key="host.id">
                  <td>
                    <NCheckbox
                      v-model:checked="host.active"
                      size="small"
                      :disabled="closing || !!viewingRun"
                    />
                  </td>
                  <td class="target-cell">
                    <input
                      v-model="host.name"
                      class="inline-name"
                      :placeholder="host.host"
                      :aria-label="'备注 ' + host.host"
                      :title="host.name"
                      :disabled="closing || !!viewingRun"
                      @keydown.enter="($event.target as HTMLInputElement).blur()"
                    >
                    <div class="target-meta">
                      <span class="target-host" :title="host.host">{{ host.host }}</span>
                      <span class="target-dot" aria-hidden="true">·</span>
                      <NPopover
                        v-if="editingGroupId === host.id"
                        :show="true"
                        trigger="manual"
                        placement="bottom-start"
                        :show-arrow="false"
                        @clickoutside="editingGroupId = null"
                      >
                        <template #trigger>
                          <button
                            type="button"
                            class="group-chip active"
                            :disabled="closing || !!viewingRun"
                            @click.stop="editingGroupId = null"
                          >
                            <AppIcon name="tag" :size="10" />
                            <span>{{ host.group }}</span>
                          </button>
                        </template>
                        <div class="group-picker-pop">
                          <span class="group-picker-title">移动分组（可输入新建）</span>
                          <NSelect
                            size="small"
                            filterable
                            tag
                            :value="host.group"
                            :options="hostGroupOptions"
                            placeholder="选择或输入分组"
                            style="width: 188px"
                            @update:value="(val) => changeHostGroup(host, String(val ?? ''))"
                          />
                        </div>
                      </NPopover>
                      <button
                        v-else
                        type="button"
                        class="group-chip"
                        :disabled="closing || !!viewingRun"
                        :title="viewingRun ? host.group : '点击切换所属分组'"
                        @click.stop="openGroupPicker(host)"
                      >
                        <AppIcon name="tag" :size="10" />
                        <span>{{ host.group }}</span>
                      </button>
                    </div>
                    <small v-if="liveError(host.id)" class="error target-error" :title="liveError(host.id)">
                      {{ liveError(host.id) }}
                    </small>
                  </td>
                  <td
                    class="trend-cell"
                    :title="stats.count ? stats.count + ' 条样本 · 平均 ' + formatMs(stats.average) + ' ms' : undefined"
                  >
                    <button
                      class="trend-button"
                      type="button"
                      title="查看整体曲线"
                      :aria-label="'查看 ' + host.host + ' 的整体曲线'"
                      @click="openTrend(host)"
                    >
                      <svg
                        v-if="stats.trend"
                        class="sparkline-svg"
                        viewBox="0 0 120 32"
                        preserveAspectRatio="none"
                        aria-hidden="true"
                      >
                        <path
                          :d="stats.trend"
                          fill="none"
                          stroke="currentColor"
                          stroke-width="1.7"
                          stroke-linecap="round"
                          vector-effect="non-scaling-stroke"
                        />
                      </svg>
                      <span v-else class="muted">—</span>
                    </button>
                  </td>
                  <td>
                    <span class="result" :class="liveError(host.id) ? 'failed' : stats.last?.status">
                      {{ liveError(host.id) ? '探测错误' : formatCurrent(stats.last) }}
                    </span>
                  </td>
                  <td>{{ formatMs(stats.average) }}</td>
                  <td>{{ formatMs(stats.minimum) }} / {{ formatMs(stats.maximum) }}</td>
                  <td>{{ formatMs(stats.p95) }}</td>
                  <td :class="{ error: (stats.loss ?? 0) > 0 }">{{ stats.loss?.toFixed(2) ?? '—' }}</td>
                  <td>{{ formatMs(stats.jitter) }}</td>
                  <td>{{ stats.count }}</td>
                  <td>
                    <div class="actions">
                      <NTooltip :delay="250">
                        <template #trigger>
                          <button
                            class="row-action"
                            type="button"
                            :aria-label="'重置样本 ' + host.host"
                            :disabled="!ready || loadingHistory || closing"
                            @click="resetSamples(host)"
                          >
                            <AppIcon name="rotate-ccw" :size="14" />
                          </button>
                        </template>
                        {{ resetHint }}
                      </NTooltip>

                      <NTooltip :delay="250">
                        <template #trigger>
                          <button
                            class="row-action"
                            type="button"
                            :aria-label="'复制 ' + host.host + ' 的 JSON'"
                            :disabled="!ready || loadingHistory || closing || !host.active"
                            @click="copyTargetJson(host)"
                          >
                            <AppIcon name="copy" :size="14" />
                          </button>
                        </template>
                        {{ host.active ? '复制该目标的 JSON' : '勾选「启用」后可复制该目标的 JSON' }}
                      </NTooltip>

                      <NPopconfirm
                        :disabled="closing || !!viewingRun"
                        placement="left"
                        :positive-button-props="{ type: 'error', size: 'tiny' }"
                        :negative-button-props="{ size: 'tiny' }"
                        positive-text="删除"
                        negative-text="取消"
                        @positive-click="confirmRemoveHost(host)"
                      >
                        <template #trigger>
                          <button
                            class="row-action danger-hover"
                            type="button"
                            :title="viewingRun ? '查看历史结果时不可删除目标' : '删除目标及历史样本'"
                            :aria-label="'删除 ' + host.host"
                            :disabled="closing || !!viewingRun"
                          >
                            <AppIcon name="trash" :size="14" />
                          </button>
                        </template>
                        确定删除「{{ host.name || host.host }}」及其全部历史样本？
                      </NPopconfirm>
                    </div>
                  </td>
                </tr>
              </tbody>
            </table>

            <div v-if="!visible.length && ready" class="empty-state">
              <p class="empty-text">{{ hosts.length ? '没有匹配当前筛选条件的目标。' : '还没有监测目标，点击下方按钮批量添加 IP 或域名。' }}</p>
              <NButton
                v-if="!hosts.length && !viewingRun"
                size="small"
                type="primary"
                @click="openAddModal"
              >
                <template #icon><AppIcon name="plus" :size="14" /></template>
                批量添加目标
              </NButton>
            </div>
          </div>
          <p class="table-note">延迟单位 ms · 实时表格每目标最多 10,000 条 · 点击趋势查看整体曲线 · 点击分组标签可移动目标分组</p>
        </div>
      </div>

      <ResultsPage
        v-if="page === 'results'"
        :runs="runs"
        :loading="runsLoading"
        :error="runsError"
        :viewing-id="viewingRun?.id ?? null"
        :current-id="scope === 'run' ? currentRun?.id ?? null : null"
        :session-active="sessionActive"
        :rename-id="renameId"
        :unchecked-counts="uncheckedCounts"
        @view="viewRun"
        @resume="continueViewed"
        @export-run="exportSamples"
        @remove="removeRun"
        @rename="renameRun"
        @refresh="loadRuns"
        @rename-done="renameId = null"
      />

      <SettingsPage
        v-if="page === 'settings'"
        v-model:theme="theme"
        v-model:close-action="closeAction"
        v-model:close-action-confirmed="closeActionConfirmed"
        :hosts="hosts.length"
        :runs="runs.length"
      />
    </section>

    <BatchAddModal
      v-model:show="addModalOpen"
      v-model:text="input"
      v-model:group="group"
      :groups="groupNames"
      :disabled="!ready || closing || !!viewingRun"
      :feedback="batchFeedback"
      @submit="batchAdd"
    />

    <ClosePromptModal
      v-model:show="closePromptOpen"
      @choose="onClosePromptChoose"
    />

    <TrendDialog
      :show="!!trend"
      :title="trend?.title ?? ''"
      :subtitle="trend?.subtitle ?? ''"
      :since="trend?.since ?? 0"
      :until="trend?.until ?? 0"
      :summary="trend?.summary ?? null"
      :points="trend?.points ?? []"
      :loading="trendLoading"
      :error="trendError"
      :bucket="trendBucket"
      @reload="reloadTrend"
      @close="closeTrend"
    />
  </main>
</template>
