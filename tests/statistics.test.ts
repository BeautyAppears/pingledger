import assert from 'node:assert/strict';
import test from 'node:test';
import {
  bucketWindow, Series, formatResultsJson, statsToSummary, summarize, trendPathFromPoints,
  type Sample, type WindowStats,
} from '../src/statistics.ts';

test('uses two decimal places for small losses and only counts known probe outcomes', () => {
  const samples: Sample[] = Array.from({ length: 20 }, (_, ts) => ({ ts, ms: ts + 1, status: 'reply' }));
  samples.push({ ts: 20, ms: null, status: 'unreachable' }, { ts: 21, ms: null, status: 'legacy_unknown' });
  const result = summarize(samples);
  assert.equal(result.count, 21);
  assert.equal(result.loss?.toFixed(2), '4.76');
  assert.equal(result.average, 10.5);
  assert.equal(result.minimum, 1);
  assert.equal(result.maximum, 20);
  assert.equal(result.p95, 19);
  assert.equal(summarize(samples.slice(-1)).loss, null);
});

test('does not bridge a timeout or an unclassified record when measuring jitter', () => {
  const delays = [10, 14, null, 50, null, 2, 4];
  const samples: Sample[] = delays.map((ms, ts) => ({
    ts,
    ms,
    status: ms !== null ? 'reply' : ts === 2 ? 'timeout' : 'legacy_unknown',
  }));
  assert.equal(summarize(samples).jitter, 3);
  assert.equal(summarize(samples.slice(2, 6)).jitter, null);
  assert.equal(summarize(samples.slice(2, 3)).loss, 100);
});

test('keeps the newest samples within the time window and the sample cap', () => {
  const series = new Series();
  for (let ts = 0; ts < 10_001; ts++) {
    series.push({ ts, ms: 1, status: 'reply' }, 0);
  }
  // 超过上限时丢弃最旧的样本。
  assert.equal(series.size, 10_000);
  series.trim(9_000);
  assert.equal(series.size, 1_001);

  // 事件与历史重载可能重复送达同一条样本，只保留一份。
  assert.equal(series.push({ ts: 10_000, ms: 1, status: 'reply' }, 9_000), false);
  assert.equal(series.size, 1_001);
  assert.equal(series.push({ ts: 10_001, ms: 2, status: 'reply' }, 9_000), true);
  assert.equal(series.size, 1_002);
  assert.equal(series.last?.ts, 10_001);
});

test('series statistics match the reference implementation after trims', () => {
  const samples: Sample[] = [];
  let ts = 0;
  for (let index = 0; index < 800; index++) {
    ts += 1 + (index % 3);
    const roll = (index * 7) % 11;
    if (roll === 0) samples.push({ ts, ms: null, status: 'timeout' });
    else if (roll === 1) samples.push({ ts, ms: null, status: 'unreachable' });
    else if (roll === 2) samples.push({ ts, ms: null, status: 'legacy_unknown' });
    else samples.push({ ts, ms: (index * 13) % 97, status: 'reply' });
  }

  const series = Series.from(samples);
  assert.deepEqual(series.summary(), summarize(samples));

  const cutoff = 400;
  series.trim(cutoff);
  const kept = samples.filter(({ ts }) => ts >= cutoff);
  assert.deepEqual(series.summary(), summarize(kept));
});

test('builds a table summary and trend path from window buckets', () => {
  const stats: WindowStats = {
    summary: {
      count: 10,
      replies: 9,
      lost: 1,
      average: 5,
      minimum: 1,
      maximum: 9,
      p95: 9,
      jitter: 1,
      last: { ts: 2_000, ms: 3, status: 'reply' },
    },
    points: [
      { ts: 0, average: 1, minimum: 1, maximum: 1, count: 1, lost: 0 },
      { ts: 1_000, average: null, minimum: null, maximum: null, count: 1, lost: 1 },
      { ts: 2_000, average: 3, minimum: 2, maximum: 4, count: 2, lost: 0 },
    ],
  };

  const summary = statsToSummary(stats);
  assert.equal(summary.count, 10);
  assert.equal(summary.loss, 10);
  assert.equal(summary.last?.ts, 2_000);
  // 丢包的桶没有平均值，路径只剩两个回包点。
  assert.equal(summary.trend.startsWith('M'), true);
  assert.equal(summary.trend.match(/L/g)?.length, 1);
  assert.equal(trendPathFromPoints([]), '');
  assert.equal(trendPathFromPoints(stats.points.slice(1, 2)), '');
});

test('honors a fixed bucket width in bucketWindow', () => {
  const start = 1_700_000_100_000; // 正好落在 5 分钟整点上
  const samples: Sample[] = Array.from({ length: 20 }, (_, index) => ({
    ts: start + index * 30_000,
    ms: 10,
    status: 'reply',
  }));
  // 20 条样本覆盖 10 分钟，固定 5 分钟一桶按整点对齐后得到 2 个点。
  const stats = bucketWindow(samples, start, start + 600_000, 300_000);
  assert.equal(stats.points.length, 2);
  assert.equal(stats.points[0].ts, start);
  assert.equal(stats.points[1].ts - stats.points[0].ts, 300_000);
  assert.equal(stats.points[0].ts % 300_000, 0);
  // 不传宽度时仍按自动梯子分桶。
  const auto = bucketWindow(samples, start, start + 600_000);
  assert.equal(auto.points.length > 2, true);
});

test('formats summary results as a compact JSON array with rounded metrics', () => {
  const samples: Sample[] = [
    { ts: 1, ms: 0, status: 'reply' },
    { ts: 2, ms: 0.34, status: 'reply' },
    { ts: 3, ms: 2.14, status: 'reply' },
    { ts: 4, ms: null, status: 'timeout' },
  ];
  const parsed = JSON.parse(formatResultsJson([
    { host: { name: '本机', host: '127.0.0.1' }, stats: Series.from(samples).summary() },
    { host: { name: '空目标', host: '192.0.2.1' }, stats: new Series().summary() },
  ]));
  assert.deepEqual(parsed, [
    {
      name: '本机',
      host: '127.0.0.1',
      stats: {
        count: 4,
        averageMs: 0.8,
        minMs: 0,
        maxMs: 2.1,
        p95Ms: 2.1,
        lossPercent: 25,
        jitterMs: 1.1,
      },
    },
    {
      name: '空目标',
      host: '192.0.2.1',
      stats: {
        count: 0,
        averageMs: null,
        minMs: null,
        maxMs: null,
        p95Ms: null,
        lossPercent: null,
        jitterMs: null,
      },
    },
  ]);
});
