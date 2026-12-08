export interface Host {
  id: string;
  host: string;
  name: string;
  group: string;
  active: boolean;
}

export type Theme = 'system' | 'light' | 'dark';
/** 点击窗口关闭按钮时的行为：收进托盘继续监测，或完全退出。 */
export type CloseAction = 'tray' | 'quit';

export const MAX_PACKETS = 100_000;

export interface Settings {
  hosts: Host[];
  theme: Theme;
  closeAction: CloseAction;
  /** 用户是否已确认过关闭窗口时的默认行为；未确认时首次点击关闭会弹窗询问。 */
  closeActionConfirmed: boolean;
  packets: number;
  saveResults: boolean;
  interval: number;
  timeout: number;
  /** 趋势弹窗的分桶宽度（毫秒）；null 表示自动。 */
  trendBucket: number | null;
}

/** 趋势弹窗允许固定分桶的宽度；null 由「自动」表示。 */
export const TREND_BUCKET_VALUES = [60_000, 300_000, 600_000, 1_800_000, 3_600_000] as const;

export function validTrendBucket(value: unknown): value is number {
  return typeof value === 'number'
    && (TREND_BUCKET_VALUES as readonly number[]).includes(value);
}

export const DEFAULT_INTERVAL = 1000;
export const DEFAULT_TIMEOUT = 1000;
export const MAX_INTERVAL = 2_147_483_647;
export const DEFAULT_GROUP = '默认';

export function validInterval(value: unknown): value is number {
  return typeof value === 'number' && Number.isInteger(value) && value >= 250 && value <= MAX_INTERVAL;
}

export function validTimeout(value: unknown): value is number {
  return typeof value === 'number' && Number.isInteger(value) && value >= 100 && value <= 5000;
}

export function validPackets(value: unknown): value is number {
  return typeof value === 'number' && Number.isInteger(value) && value >= 0 && value <= MAX_PACKETS;
}

function isHost(value: unknown): value is Host {
  if (typeof value !== 'object' || value === null) return false;
  const data = value as Partial<Host>;
  return typeof data.id === 'string' && Boolean(data.id)
    && typeof data.host === 'string' && typeof data.name === 'string'
    && typeof data.group === 'string' && typeof data.active === 'boolean';
}

export function readSettings(raw: string | null): Settings {
  const data: Partial<Settings> = raw ? JSON.parse(raw) : {};
  if (typeof data !== 'object' || data === null || Array.isArray(data)) throw new Error('配置结构无效');
  const hosts = data.hosts === undefined ? [] : data.hosts;
  if (!Array.isArray(hosts) || !hosts.every(isHost) || new Set(hosts.map(({ id }) => id)).size !== hosts.length) {
    throw new Error('配置中的目标列表无效');
  }
  return {
    hosts,
    theme: data.theme === 'dark' || data.theme === 'light' ? data.theme : 'system',
    closeAction: data.closeAction === 'quit' ? 'quit' : 'tray',
    closeActionConfirmed: data.closeActionConfirmed === true,
    packets: validPackets(data.packets) ? data.packets : 0,
    saveResults: data.saveResults !== false,
    interval: validInterval(data.interval) ? data.interval : DEFAULT_INTERVAL,
    timeout: validTimeout(data.timeout) ? data.timeout : DEFAULT_TIMEOUT,
    trendBucket: validTrendBucket(data.trendBucket) ? data.trendBucket : null,
  };
}

export function validTarget(host: string): boolean {
  if (!host || host.length > 253) return false;
  if (host.includes(':')) {
    const [address, scope, extra] = host.split('%');
    if (extra !== undefined || (scope !== undefined && (!/^[0-9]+$/.test(scope) || Number(scope) <= 0 || Number(scope) > 0xffffffff))) {
      return false;
    }
    if (!/^[0-9a-f:.]+$/i.test(address)) return false;
    try {
      return new URL('http://[' + address + ']/').hostname.startsWith('[');
    } catch {
      return false;
    }
  }
  if (host.includes('.') && /^[0-9.]+$/.test(host)) {
    const octets = host.split('.');
    return octets.length === 4 && octets.every((part) => /^(0|[1-9][0-9]{0,2})$/.test(part) && Number(part) <= 255);
  }
  return host.replace(/\.$/, '').split('.')
    .every((label) => /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/i.test(label));
}
