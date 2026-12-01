import type { RunInfo } from './records';

export interface MonitorTarget {
  id: string;
  host: string;
}

export interface MonitorStartOptions {
  /** 每目标探测次数；0 表示持续监测。 */
  packets: number;
  /** 是否写入本地结果组（继续已有组时始终为 true）。 */
  save: boolean;
  /** 继续某个结果组时传入它的 id；新组为 null。 */
  run: number | null;
}

const DEFAULT_START_OPTIONS: MonitorStartOptions = { packets: 0, save: true, run: null };

export type MonitorInvoke = (command: string, args: Record<string, unknown>) => Promise<unknown>;

/**
 * 启动、暂停、更新目标都通过同一条链串行发往 Rust：
 * 快速点击「暂停 → 开始」时，最终状态＝链上最后一条命令的状态。
 * 并发的暂停请求合并成一次 IPC。
 */
export class MonitorClient {
  private readonly invoke: MonitorInvoke;
  private readonly enabled: boolean;
  private readonly isRunning: () => boolean;
  private tail: Promise<unknown> = Promise.resolve();
  private stopping: Promise<void> | undefined;

  constructor(invoke: MonitorInvoke, enabled: boolean, isRunning: () => boolean) {
    this.invoke = invoke;
    this.enabled = enabled;
    this.isRunning = isRunning;
  }

  start(
    interval: number,
    timeout: number,
    targets: readonly MonitorTarget[],
    options: MonitorStartOptions = DEFAULT_START_OPTIONS,
  ): Promise<RunInfo | null> {
    if (!this.enabled) return Promise.resolve(null);
    // Rust 返回刚创建或继续的结果组；未开启保存时为 null。
    return this.enqueue(() => this.invoke('monitor_start', { interval, timeout, targets, ...options })
      .then((result) => (result as RunInfo | null) ?? null));
  }

  pause(): Promise<void> {
    if (this.stopping) return this.stopping;
    if (!this.enabled) return Promise.resolve();
    const task: Promise<void> = this.enqueue(() => this.invoke('monitor_pause', {}).then(() => undefined))
      .finally(() => {
        this.stopping = undefined;
      });
    this.stopping = task;
    return task;
  }

  /** 只有监测在跑时才同步目标；其余时候等下一次启动重新下发。 */
  update(interval: number, timeout: number, targets: readonly MonitorTarget[]): Promise<void> {
    if (!this.enabled || !this.isRunning()) return Promise.resolve();
    return this.invoke('monitor_update', { interval, timeout, targets }).then(() => undefined);
  }

  private enqueue<T>(action: () => Promise<T>): Promise<T> {
    const next = this.tail.then(action, action);
    this.tail = next.catch(() => undefined);
    return next;
  }
}
