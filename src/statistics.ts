export type ProbeStatus = 'reply' | 'timeout' | 'unreachable' | 'legacy_unknown';

export interface Sample {
  ts: number;
  ms: number | null;
  status: ProbeStatus;
}

const HISTORY_LIMIT = 10_000;

/** 单目标的统计结果，字段含义与 README 的「探测与统计」一致。 */
export interface Summary {
  last: Sample | null;
  count: number;
  average: number | null;
  minimum: number | null;
  maximum: number | null;
  p95: number | null;
  loss: number | null;
  jitter: number | null;
  trend: string;
}

export function summarize(samples: readonly Sample[]): Summary {
  const delays: number[] = [];
  let total = 0;
  let lost = 0;
  let previous: number | null = null;
  let difference = 0;
  let pairs = 0;

  for (const sample of samples) {
    if (sample.status === 'reply' && sample.ms !== null) {
      delays.push(sample.ms);
      total += sample.ms;
      if (previous !== null) {
        difference += Math.abs(sample.ms - previous);
        pairs++;
      }
      previous = sample.ms;
    } else {
      previous = null;
      if (sample.status === 'timeout' || sample.status === 'unreachable') lost++;
    }
  }

  delays.sort((a, b) => a - b);
  const replies = delays.length;
  const count = replies + lost;
  return {
    last: samples.at(-1) ?? null,
    count,
    average: replies ? total / replies : null,
    minimum: delays[0] ?? null,
    maximum: delays.at(-1) ?? null,
    p95: replies ? delays[Math.ceil(replies * 0.95) - 1] : null,
    loss: count ? (100 * lost) / count : null,
    jitter: pairs ? difference / pairs : null,
    trend: drawTrend(samples),
  };
}

/**
 * 单个目标的样本集合。
 *
 * 保留原始顺序用于趋势与丢包判断，同时用有序延迟数组维护 P95、最小/最大值，
 * 这样每来一条新样本只需要一次二分插入和一次线性聚合，不必对全部样本重新排序。
 * 统计结果按版本缓存，重复渲染不会重复计算。
 */
export class Series {
  private items: Sample[] = [];
  private delays: number[] = [];
  private replies = 0;
  private lost = 0;
  private revision = 0;
  private cached: { revision: number; value: Summary } | null = null;

  static from(samples: readonly Sample[]): Series {
    const series = new Series();
    for (const sample of samples) series.push(sample, Number.NEGATIVE_INFINITY);
    return series;
  }

  get size(): number {
    return this.items.length;
  }

  get version(): number {
    return this.revision;
  }

  get last(): Sample | null {
    return this.items.at(-1) ?? null;
  }

  /** 未保存的会话需要在前端做分桶时读取原始样本。 */
  snapshot(): readonly Sample[] {
    return this.items;
  }

  /** 追加一条样本；与最近几条完全相同时视为重复投递，返回 false。 */
  push(sample: Sample, since: number): boolean {
    const last = this.items.at(-1);
    if (this.isRecentDuplicate(sample)) return false;
    this.items.push(sample);
    if (sample.status === 'reply' && sample.ms !== null) {
      this.replies++;
      insertSorted(this.delays, sample.ms);
    } else if (sample.status === 'timeout' || sample.status === 'unreachable') {
      this.lost++;
    }
    if (last && last.ts > sample.ts) {
      // 系统时间可能向后调整。同一时间戳仍按插入顺序展示。
      this.items.sort((a, b) => a.ts - b.ts);
    }
    this.trim(since);
    this.revision++;
    return true;
  }

  /** 事件与历史重载可能先后送达同一条样本，只保留一份。 */
  private isRecentDuplicate(sample: Sample): boolean {
    const start = Math.max(0, this.items.length - 4);
    for (let index = this.items.length - 1; index >= start; index--) {
      const existing = this.items[index];
      if (existing.ts === sample.ts && existing.status === sample.status && existing.ms === sample.ms) {
        return true;
      }
    }
    return false;
  }

  /** 丢弃时间窗之外和超出上限的旧样本，保持有序延迟数组同步。 */
  trim(since: number): void {
    let first = Math.max(0, this.items.length - HISTORY_LIMIT);
    while (first < this.items.length && this.items[first].ts < since) first++;
    if (!first) return;
    for (const sample of this.items.splice(0, first)) {
      if (sample.status === 'reply' && sample.ms !== null) {
        this.replies--;
        removeSorted(this.delays, sample.ms);
      } else if (sample.status === 'timeout' || sample.status === 'unreachable') {
        this.lost--;
      }
    }
    this.revision++;
  }

  summary(): Summary {
    if (this.cached?.revision === this.revision) return this.cached.value;
    let total = 0;
    let previous: number | null = null;
    let difference = 0;
    let pairs = 0;
    for (const sample of this.items) {
      if (sample.status === 'reply' && sample.ms !== null) {
        total += sample.ms;
        if (previous !== null) {
          difference += Math.abs(sample.ms - previous);
          pairs++;
        }
        previous = sample.ms;
      } else {
        previous = null;
      }
    }
    const count = this.replies + this.lost;
    const value: Summary = {
      last: this.last,
      count,
      average: this.replies ? total / this.replies : null,
      minimum: this.delays[0] ?? null,
      maximum: this.delays.at(-1) ?? null,
      p95: this.replies ? this.delays[Math.ceil(this.replies * 0.95) - 1] : null,
      loss: count ? (100 * this.lost) / count : null,
      jitter: pairs ? difference / pairs : null,
      trend: drawTrend(this.items),
    };
    this.cached = { revision: this.revision, value };
    return value;
  }
}

function insertSorted(values: number[], value: number): void {
  let low = 0;
  let high = values.length;
  while (low < high) {
    const middle = (low + high) >>> 1;
    if (values[middle] < value) low = middle + 1;
    else high = middle;
  }
  values.splice(low, 0, value);
}

function removeSorted(values: number[], value: number): void {
  let low = 0;
  let high = values.length;
  while (low < high) {
    const middle = (low + high) >>> 1;
    if (values[middle] < value) low = middle + 1;
    else high = middle;
  }
  if (low < values.length && values[low] === value) values.splice(low, 1);
}

export interface JsonResultItem {
  name: string;
  host: string;
  stats: {
    count: number;
    averageMs: number | null;
    minMs: number | null;
    maxMs: number | null;
    p95Ms: number | null;
    lossPercent: number | null;
    jitterMs: number | null;
  };
}

function round(value: number | null, digits: number): number | null {
  return value === null ? null : Number(value.toFixed(digits));
}

export function formatResultsJson(
  items: readonly { host: { name: string; host: string }; stats: Summary }[],
): string {
  const payload: JsonResultItem[] = items.map(({ host, stats }) => ({
    name: host.name,
    host: host.host,
    stats: {
      count: stats.count,
      averageMs: round(stats.average, 1),
      minMs: round(stats.minimum, 1),
      maxMs: round(stats.maximum, 1),
      p95Ms: round(stats.p95, 1),
      lossPercent: round(stats.loss, 2),
      jitterMs: round(stats.jitter, 1),
    },
  }));
  return JSON.stringify(payload, null, 2);
}

function drawTrend(samples: readonly Sample[]): string {
  const tail = samples.slice(-60);
  const maximum = Math.max(50, ...tail.map((sample) => sample.ms ?? 0));
  let path = '';
  let connected = false;
  tail.forEach(({ ms }, index) => {
    if (ms === null) {
      connected = false;
      return;
    }
    const x = 2 + (index * 116) / Math.max(1, tail.length - 1);
    const y = 29 - (ms / maximum) * 25;
    // 短横线使孤立的成功回包也显示在趋势上。
    path += connected
      ? 'L' + x.toFixed(2) + ',' + y.toFixed(2)
      : 'M' + x.toFixed(2) + ',' + y.toFixed(2) + 'h0.01';
    connected = true;
  });
  return path;
}

/** Rust 端按时间桶聚合后的整段统计，字段与 WindowStats 序列化一致。 */
export interface WindowSummary {
  count: number;
  replies: number;
  lost: number;
  average: number | null;
  minimum: number | null;
  maximum: number | null;
  p95: number | null;
  jitter: number | null;
  last: Sample | null;
}

export interface TrendPoint {
  ts: number;
  average: number | null;
  minimum: number | null;
  maximum: number | null;
  count: number;
  lost: number;
}

export interface WindowStats {
  summary: WindowSummary;
  points: TrendPoint[];
}

/** 把整窗聚合结果转成表格使用的 Summary；行内曲线由桶点生成。 */
export function statsToSummary(stats: WindowStats): Summary {
  const { summary } = stats;
  return {
    last: summary.last,
    count: summary.count,
    average: summary.average,
    minimum: summary.minimum,
    maximum: summary.maximum,
    p95: summary.p95,
    loss: summary.count ? (100 * summary.lost) / summary.count : null,
    jitter: summary.jitter,
    trend: trendPathFromPoints(stats.points),
  };
}

/** 桶点等距映射到 120×32 的行内趋势格，跳过没有回包的桶造成的断点。 */
export function trendPathFromPoints(points: readonly TrendPoint[]): string {
  const values = points.filter(
    (point): point is TrendPoint & { average: number } => point.average !== null,
  );
  if (!values.length) return '';
  const maximum = Math.max(50, ...values.map((point) => point.average));
  return values.map((point, index) => {
    const x = 2 + (index * 116) / Math.max(1, values.length - 1);
    const y = 29 - (point.average / maximum) * 25;
    return (index === 0 ? 'M' : 'L') + x.toFixed(2) + ',' + y.toFixed(2);
  }).join('');
}

const NICE_BUCKETS = [
  1_000, 5_000, 10_000, 30_000, 60_000, 300_000, 900_000, 3_600_000, 21_600_000, 86_400_000,
];
const MAX_BUCKETS = 160;

export function bucketWidth(window: number): number {
  for (const width of NICE_BUCKETS) {
    if (Math.ceil(window / width) <= MAX_BUCKETS) return width;
  }
  return Math.max(1, Math.ceil(window / MAX_BUCKETS));
}

interface BucketAccum {
  replies: number;
  lost: number;
  total: number;
  minimum: number | null;
  maximum: number | null;
}

/** 未保存会话的前端分桶，口径与 Rust 端 WindowStats 保持一致。 */
export function bucketWindow(
  samples: readonly Sample[],
  since: number,
  until: number,
  fixedWidth: number | null = null,
): WindowStats {
  const width = fixedWidth && fixedWidth > 0
    ? fixedWidth
    : bucketWidth(Math.max(1, until - since));
  // 固定粒度按整点对齐（以 epoch 为原点），自动模式仍从窗口起点开始。
  const origin = fixedWidth && fixedWidth > 0 ? 0 : since;
  const buckets = new Map<number, BucketAccum>();
  const delays: number[] = [];
  let replies = 0;
  let lost = 0;
  let total = 0;
  let minimum: number | null = null;
  let maximum: number | null = null;
  let previous: number | null = null;
  let difference = 0;
  let pairs = 0;

  for (const sample of samples) {
    const index = Math.floor((sample.ts - origin) / width);
    let bucket = buckets.get(index);
    if (!bucket) {
      bucket = { replies: 0, lost: 0, total: 0, minimum: null, maximum: null };
      buckets.set(index, bucket);
    }
    if (sample.status === 'reply' && sample.ms !== null) {
      const ms = sample.ms;
      replies++;
      total += ms;
      minimum = minimum === null ? ms : Math.min(minimum, ms);
      maximum = maximum === null ? ms : Math.max(maximum, ms);
      if (previous !== null) {
        difference += Math.abs(ms - previous);
        pairs++;
      }
      previous = ms;
      delays.push(ms);
      bucket.replies++;
      bucket.total += ms;
      bucket.minimum = bucket.minimum === null ? ms : Math.min(bucket.minimum, ms);
      bucket.maximum = bucket.maximum === null ? ms : Math.max(bucket.maximum, ms);
    } else {
      previous = null;
      if (sample.status === 'timeout' || sample.status === 'unreachable') {
        lost++;
        bucket.lost++;
      }
    }
  }

  delays.sort((left, right) => left - right);
  const summary: WindowSummary = {
    count: replies + lost,
    replies,
    lost,
    average: replies ? total / replies : null,
    minimum,
    maximum,
    p95: replies ? delays[Math.ceil(replies * 0.95) - 1] : null,
    jitter: pairs ? difference / pairs : null,
    last: samples.at(-1) ?? null,
  };
  const points = [...buckets.entries()]
    .sort((left, right) => left[0] - right[0])
    .map(([index, bucket]): TrendPoint => ({
      ts: origin + index * width,
      average: bucket.replies ? bucket.total / bucket.replies : null,
      minimum: bucket.minimum,
      maximum: bucket.maximum,
      count: bucket.replies + bucket.lost,
      lost: bucket.lost,
    }));
  return { summary, points };
}
