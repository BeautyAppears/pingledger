import type { WindowStats } from './statistics';

/** 一个保存的结果组，字段与 Rust 端 RunRecord 序列化一致。 */
export interface RunInfo {
  id: number;
  name: string;
  startedAt: number;
  endedAt: number | null;
  intervalMs: number;
  timeoutMs: number;
  packets: number;
  targetCount: number;
  sampleCount: number;
}

export interface RunDetail {
  run: RunInfo;
  stats: Record<string, WindowStats>;
}

function pad(value: number): string {
  return String(value).padStart(2, '0');
}

export function formatStamp(ts: number): string {
  const date = new Date(ts);
  return date.getFullYear() + '-' + pad(date.getMonth() + 1) + '-' + pad(date.getDate())
    + ' ' + pad(date.getHours()) + ':' + pad(date.getMinutes()) + ':' + pad(date.getSeconds());
}

export function displayName(run: RunInfo): string {
  return run.name || '未命名 · 开始于 ' + formatStamp(run.startedAt);
}

export function formatDuration(startedAt: number, endedAt: number | null): string {
  if (endedAt === null) return '未知';
  const total = Math.max(0, Math.round((endedAt - startedAt) / 1000));
  const hours = Math.floor(total / 3600);
  const minutes = Math.floor((total % 3600) / 60);
  const seconds = total % 60;
  if (hours) return hours + ' 小时 ' + minutes + ' 分';
  if (minutes) return minutes + ' 分 ' + seconds + ' 秒';
  return seconds + ' 秒';
}

export function formatPackets(packets: number): string {
  return packets > 0 ? String(packets) : '持续';
}

export function runRange(run: RunInfo): string {
  return formatStamp(run.startedAt)
    + (run.endedAt === null ? ' · 未结束' : ' – ' + formatStamp(run.endedAt));
}
