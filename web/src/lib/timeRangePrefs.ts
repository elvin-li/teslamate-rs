import type { TimeRangeQuery } from './api';

export const VALID_RANGE_PRESETS = [
  '6h',
  '12h',
  '24h',
  '7d',
  '30d',
  '90d',
  '6M',
  '1y',
  'all',
] as const;

export type ValidRangePreset = (typeof VALID_RANGE_PRESETS)[number];

const VALID_PRESET_SET = new Set<string>(VALID_RANGE_PRESETS);

/**
 * Activity, log, and daily telemetry dashboards that default to 12 hours ('12h')
 * when no user preference has been saved yet, and share sticky last-preset fallback.
 * Long-horizon statistical dashboards (Updates, Statistics, Drive/Charging Stats,
 * Efficiency, Mileage, Projected Range, Charge Level, Tire Pressure, Locations,
 * and Drive/Charge Details 30d pickers) keep their own multi-month/year defaults
 * on first visit while still remembering any per-dashboard choice once clicked.
 */
export const DAILY_DEFAULT_12H_UIDS = new Set<string>([
  'Y8upc6ZRk', // Drives (行程记录)
  'TSmNYvRRk', // Charges (充电记录)
  'kOuP_Fggz', // Overview (车辆总览)
  'FkUpJpQZk', // Trip (单次行程汇总 / 区间统计)
  'SUBgwtigz', // Timeline (全事件时间轴)
  'xo4BNRkZz', // States (车辆状态统计)
  'zhHx2Fggk', // Vampire Drain (静置掉电)
  'RG_DxSmgk', // Visited (到访城市与地点)
  'teslamate-temperatures', // Temperatures (温度监测)
]);

export const DASH_RANGES_STORAGE_KEY = 'tm-dash-time-ranges';
export const LAST_PRESET_STORAGE_KEY = 'tm-dash-last-range';

export interface StorageLike {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
}

interface StoredRangeEntry {
  range?: string;
  from?: string;
  to?: string;
}

function defaultStorage(): StorageLike | null {
  try {
    return typeof localStorage !== 'undefined' ? localStorage : null;
  } catch {
    return null;
  }
}

export function isValidRangePreset(val?: string | null): val is ValidRangePreset {
  return Boolean(val && VALID_PRESET_SET.has(val));
}

export function mapTimeFromToPresetKey(timeFrom?: string): ValidRangePreset | undefined {
  if (!timeFrom) return undefined;
  const r = timeFrom.replace(/^now-/, '').trim();
  if (isValidRangePreset(r)) {
    return r;
  }
  if (r === '3M') return '90d';
  if (/^\d+y$/.test(r)) {
    const yrs = parseInt(r, 10);
    return yrs <= 1 ? '1y' : 'all';
  }
  return undefined;
}

export function resolveDefaultRangeKey(
  uid: string,
  dashTimeFrom?: string
): ValidRangePreset | undefined {
  if (DAILY_DEFAULT_12H_UIDS.has(uid)) {
    return '12h';
  }
  return mapTimeFromToPresetKey(dashTimeFrom);
}

function readStoredDashMap(storage: StorageLike | null): Record<string, StoredRangeEntry> {
  if (!storage) return {};
  try {
    const raw = storage.getItem(DASH_RANGES_STORAGE_KEY);
    if (!raw) return {};
    const parsed = JSON.parse(raw);
    if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) {
      return parsed as Record<string, StoredRangeEntry>;
    }
  } catch {
    // Ignore malformed localStorage data
  }
  return {};
}

export function resolveInitialTimeRange(
  uid: string,
  initialTimeRange?: TimeRangeQuery,
  storage: StorageLike | null = defaultStorage()
): TimeRangeQuery {
  if (
    initialTimeRange &&
    (Boolean(initialTimeRange.range) ||
      Boolean(initialTimeRange.from) ||
      Boolean(initialTimeRange.to))
  ) {
    return initialTimeRange;
  }

  const map = readStoredDashMap(storage);
  const saved = map[uid];
  if (saved && typeof saved === 'object') {
    const from = typeof saved.from === 'string' && saved.from.trim() ? saved.from.trim() : undefined;
    const to = typeof saved.to === 'string' && saved.to.trim() ? saved.to.trim() : undefined;
    if (from || to) {
      return { from, to };
    }
    if (isValidRangePreset(saved.range)) {
      return { range: saved.range };
    }
  }

  if (DAILY_DEFAULT_12H_UIDS.has(uid)) {
    try {
      const last = storage?.getItem(LAST_PRESET_STORAGE_KEY);
      if (isValidRangePreset(last)) {
        return { range: last };
      }
    } catch {
      // Fall through to 12h default
    }
    return { range: '12h' };
  }

  return {};
}

export function persistTimeRangeSelection(
  uid: string,
  next: TimeRangeQuery,
  storage: StorageLike | null = defaultStorage()
): void {
  if (!storage || !uid) return;
  const from = typeof next.from === 'string' && next.from.trim() ? next.from.trim() : undefined;
  const to = typeof next.to === 'string' && next.to.trim() ? next.to.trim() : undefined;

  const map = readStoredDashMap(storage);
  if (from || to) {
    map[uid] = { from, to };
  } else if (isValidRangePreset(next.range)) {
    map[uid] = { range: next.range };
    if (DAILY_DEFAULT_12H_UIDS.has(uid)) {
      try {
        storage.setItem(LAST_PRESET_STORAGE_KEY, next.range);
      } catch {
        // Ignore quota errors
      }
    }
  } else {
    return;
  }

  try {
    storage.setItem(DASH_RANGES_STORAGE_KEY, JSON.stringify(map));
  } catch {
    // Ignore quota errors
  }
}
