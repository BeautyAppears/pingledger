<script setup lang="ts">
import { computed, ref } from 'vue';
import { NModal, NSelect, type SelectOption } from 'naive-ui';
import { formatStamp } from './records';
import { bucketWidth } from './statistics';
import type { TrendPoint, WindowSummary } from './statistics';

const props = defineProps<{
  show: boolean;
  title: string;
  subtitle: string;
  since: number;
  until: number;
  summary: WindowSummary | null;
  points: TrendPoint[];
  loading: boolean;
  error: string;
  /** 固定的桶宽；null 表示按窗口自动挑一个。 */
  bucket: number | null;
}>();

const emit = defineEmits<{ close: []; reload: [bucket: number | null] }>();

const WIDTH = 660;
const HEIGHT = 280;
const LEFT = 52;
const RIGHT = 18;
const TOP = 16;
const BOTTOM = 40;
const INNER_WIDTH = WIDTH - LEFT - RIGHT;
const INNER_HEIGHT = HEIGHT - TOP - BOTTOM;

const BUCKET_OPTIONS: SelectOption[] = [
  { label: '自动', value: 'auto' },
  { label: '1 分钟', value: 60_000 },
  { label: '5 分钟', value: 300_000 },
  { label: '10 分钟', value: 600_000 },
  { label: '30 分钟', value: 1_800_000 },
  { label: '1 小时', value: 3_600_000 },
];

const bucketValue = computed<string | number>(() => (props.bucket === null ? 'auto' : props.bucket));

function onBucketUpdate(value: string | number): void {
  emit('reload', value === 'auto' ? null : Number(value));
}

function onModalUpdate(visible: boolean): void {
  if (!visible) emit('close');
}

const span = computed(() => Math.max(1, props.until - props.since));

const maximum = computed(() => {
  const values = props.points.flatMap((point) => [point.maximum ?? 0, point.average ?? 0]);
  return Math.max(50, ...values);
});

function xOf(ts: number): number {
  // 固定粒度的第一个桶可能早于窗口起点，画到左边界内即可。
  const x = LEFT + ((ts - props.since) / span.value) * INNER_WIDTH;
  return Math.min(WIDTH - RIGHT, Math.max(LEFT, x));
}

function yOf(ms: number): number {
  const ratio = Math.min(Math.max(ms, 0), maximum.value) / maximum.value;
  return TOP + INNER_HEIGHT - ratio * INNER_HEIGHT;
}

function formatMs(value: number | null): string {
  return value === null ? '—' : value.toFixed(1) + ' ms';
}

/** 时间轴按整点/整分等距取刻度；跨半天补日期，短窗口带秒。 */
function formatTick(ts: number): string {
  const date = new Date(ts);
  const pad = (value: number) => String(value).padStart(2, '0');
  const clock = pad(date.getHours()) + ':' + pad(date.getMinutes());
  if (span.value >= 12 * 3600_000) {
    return (date.getMonth() + 1) + '-' + pad(date.getDate()) + ' ' + clock;
  }
  if (span.value < 5 * 60_000) {
    return clock + ':' + pad(date.getSeconds());
  }
  return clock;
}

const TICK_STEPS = [
  1_000, 5_000, 10_000, 30_000, 60_000, 120_000, 300_000, 600_000, 900_000,
  1_800_000, 3_600_000, 7_200_000, 10_800_000, 21_600_000, 43_200_000, 86_400_000,
];

const tickStep = computed(() => {
  for (const step of TICK_STEPS) {
    if (Math.ceil(span.value / step) <= 8) return step;
  }
  return Math.ceil(span.value / 8);
});

const ticks = computed(() => {
  const step = tickStep.value;
  const first = Math.ceil(props.since / step) * step;
  const list: { ts: number; x: number; anchor: string }[] = [];
  for (let ts = first; ts <= props.until; ts += step) {
    const x = xOf(ts);
    list.push({
      ts,
      x,
      anchor: x < LEFT + 24 ? 'start' : x > WIDTH - RIGHT - 24 ? 'end' : 'middle',
    });
  }
  return list;
});

/**
 * 相邻两个有效桶间隔超过一个桶宽，说明那段时间没有样本（暂停或故障），
 * 曲线在这里断开，避免用一条长斜线把两段数据连成一个假趋势。
 */
const segments = computed(() => {
  const width = props.bucket && props.bucket > 0 ? props.bucket : bucketWidth(span.value);
  const gap = Math.max(width * 1.5, 1_000);
  const result: TrendPoint[][] = [];
  let current: TrendPoint[] = [];
  let previous: number | null = null;
  for (const point of props.points) {
    if (point.average === null) {
      if (current.length) result.push(current);
      current = [];
      previous = null;
      continue;
    }
    if (previous !== null && point.ts - previous > gap) {
      result.push(current);
      current = [];
    }
    current.push(point);
    previous = point.ts;
  }
  if (current.length) result.push(current);
  return result;
});

function pathOf(points: readonly TrendPoint[]): string {
  const path = points
    .map((point, index) => `${index === 0 ? 'M' : 'L'}${xOf(point.ts).toFixed(2)},${yOf(point.average ?? 0).toFixed(2)}`)
    .join('');
  // 单桶时段画一小段横线，避免孤立样本完全看不见。
  return points.length === 1 ? path + 'l0.01,0' : path;
}

const bands = computed(() => props.points
  .filter((point) => point.minimum !== null && point.maximum !== null)
  .map((point) => ({ x: xOf(point.ts), top: yOf(point.maximum ?? 0), bottom: yOf(point.minimum ?? 0) })));

const losses = computed(() => props.points
  .filter((point) => point.lost > 0)
  .map((point) => xOf(point.ts)));

const hoverIndex = ref<number | null>(null);
const hoverPoint = computed(() => (hoverIndex.value === null ? null : props.points[hoverIndex.value] ?? null));
const hoverX = computed(() => (hoverPoint.value ? xOf(hoverPoint.value.ts) : 0));

function onMove(event: PointerEvent): void {
  if (!props.points.length) return;
  const rect = (event.currentTarget as SVGSVGElement).getBoundingClientRect();
  if (!rect.width) return;
  const x = ((event.clientX - rect.left) / rect.width) * WIDTH;
  if (x < LEFT - 4 || x > WIDTH - RIGHT + 4) {
    hoverIndex.value = null;
    return;
  }
  let nearest = 0;
  let distance = Number.POSITIVE_INFINITY;
  props.points.forEach((point, index) => {
    const gap = Math.abs(xOf(point.ts) - x);
    if (gap < distance) {
      distance = gap;
      nearest = index;
    }
  });
  hoverIndex.value = nearest;
}

const hoverRows = computed<[string, string][]>(() => {
  const point = hoverPoint.value;
  if (!point) return [];
  const rows: [string, string][] = [
    ['平均', formatMs(point.average)],
    ['最小 / 最大', formatMs(point.minimum) + ' / ' + formatMs(point.maximum)],
    ['样本', String(point.count)],
  ];
  if (point.lost) rows.push(['丢包', point.lost + ' 次']);
  return rows;
});

const rows = computed<[string, string][]>(() => {
  const summary = props.summary;
  if (!summary) return [];
  return [
    ['样本', String(summary.count)],
    ['回包', String(summary.replies)],
    ['丢包', summary.count ? ((100 * summary.lost) / summary.count).toFixed(2) + '%' : '—'],
    ['平均', formatMs(summary.average)],
    ['最小 / 最大', formatMs(summary.minimum) + ' / ' + formatMs(summary.maximum)],
    ['P95', formatMs(summary.p95)],
    ['抖动', formatMs(summary.jitter)],
  ];
});
</script>

<template>
  <NModal
    :show="props.show"
    preset="card"
    size="small"
    :bordered="false"
    :mask-closable="true"
    :close-on-esc="true"
    :style="{ width: 'min(800px, 94vw)' }"
    @update:show="onModalUpdate"
  >
    <template #header>
      <div class="trend-modal-head">
        <h2>{{ props.title }}</h2>
        <p class="muted">{{ props.subtitle }}</p>
      </div>
    </template>

    <p v-if="props.error" class="notice error" role="alert">{{ props.error }}</p>
    <template v-else>
      <div class="trend-bar">
        <dl v-if="props.summary" class="trend-summary">
          <div v-for="[label, value] in rows" :key="label">
            <dt>{{ label }}</dt>
            <dd>{{ value }}</dd>
          </div>
        </dl>
        <div class="trend-bucket">
          <span>分桶</span>
          <NSelect
            size="small"
            :value="bucketValue"
            :options="BUCKET_OPTIONS"
            style="width: 108px"
            @update:value="onBucketUpdate"
          />
        </div>
      </div>

      <p v-if="!props.points.length && props.loading" class="empty">正在读取整体曲线…</p>
      <div v-else class="trend-chart-wrap">
        <svg
          class="trend-chart"
          :viewBox="'0 0 ' + WIDTH + ' ' + HEIGHT"
          role="img"
          :aria-label="props.title + ' 的整体曲线'"
          @pointermove="onMove"
          @pointerleave="hoverIndex = null"
        >
          <line
            v-for="tick in ticks"
            :key="'grid' + tick.x"
            class="grid"
            :x1="tick.x"
            :x2="tick.x"
            :y1="TOP"
            :y2="TOP + INNER_HEIGHT"
          />
          <line class="axis" :x1="LEFT" :y1="TOP + INNER_HEIGHT" :x2="WIDTH - RIGHT" :y2="TOP + INNER_HEIGHT" />
          <text class="axis-label" :x="4" :y="TOP + 8">{{ maximum.toFixed(0) }} ms</text>
          <text class="axis-label" :x="4" :y="TOP + INNER_HEIGHT">0 ms</text>

          <line
            v-for="(band, index) in bands"
            :key="'band' + index"
            class="range"
            :x1="band.x"
            :x2="band.x"
            :y1="band.top"
            :y2="band.bottom"
          />
          <path v-for="(segment, index) in segments" :key="'line' + index" :d="pathOf(segment)" class="trend-line" />
          <line
            v-for="(x, index) in losses"
            :key="'loss' + index"
            class="loss"
            :x1="x"
            :x2="x"
            :y1="TOP + INNER_HEIGHT - 5"
            :y2="TOP + INNER_HEIGHT"
          />

          <line
            v-if="hoverPoint"
            class="crosshair"
            :x1="hoverX"
            :x2="hoverX"
            :y1="TOP"
            :y2="TOP + INNER_HEIGHT"
          />
          <circle
            v-if="hoverPoint && hoverPoint.average !== null"
            class="dot"
            :cx="hoverX"
            :cy="yOf(hoverPoint.average)"
            r="3"
          />

          <text
            v-for="tick in ticks"
            :key="'tick' + tick.x"
            class="axis-label"
            :x="tick.x"
            :y="HEIGHT - 10"
            :text-anchor="tick.anchor"
          >
            {{ formatTick(tick.ts) }}
          </text>
        </svg>

        <div class="trend-readout" :class="{ hint: !hoverPoint }">
          <template v-if="hoverPoint">
            <strong>{{ formatStamp(hoverPoint.ts) }}</strong>
            <span v-for="[label, value] in hoverRows" :key="label">
              {{ label }} <b>{{ value }}</b>
            </span>
          </template>
          <template v-else>把鼠标移到曲线上查看该时间点的数值</template>
        </div>
        <span v-if="props.loading" class="trend-busy" role="status">更新中…</span>
      </div>

      <p class="table-note">曲线按时间桶聚合，每桶画平均值和最小–最大值，横轴是真实时间；底部红线表示该桶有丢包。相邻数据之间空出一个桶宽以上说明那段时间没有样本，曲线会断开。行内小趋势只画最近 60 条样本，所以形状可能不同；原始样本仍逐条保存在数据库中。</p>
    </template>
  </NModal>
</template>
