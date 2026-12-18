export const MAX_FRONTEND_SERIES_ROWS = 3000;

/**
 * Selects up to `maxPoints` row indices for time-series rendering while preserving
 * the first/last rows, per-column global and per-bucket extrema, and null-gap boundaries.
 */
export function selectSeriesIndices(
  rowCount: number,
  getNumeric: (colIdx: number, rowIdx: number) => number | null,
  numCols: number,
  maxPoints: number
): number[] {
  if (rowCount <= 0) return [];
  if (rowCount <= maxPoints || rowCount <= 2 || maxPoints < 2) {
    return Array.from({ length: rowCount }, (_, i) => i);
  }
  if (numCols <= 0) {
    return evenlySampleRange(rowCount, maxPoints);
  }

  const keep = new Uint8Array(rowCount);
  const pinned = new Uint8Array(rowCount);
  keep[0] = 1;
  keep[rowCount - 1] = 1;
  pinned[0] = 1;
  pinned[rowCount - 1] = 1;

  for (let c = 0; c < numCols; c++) {
    let gMinVal = Infinity;
    let gMaxVal = -Infinity;
    let gMinIdx = -1;
    let gMaxIdx = -1;
    for (let r = 0; r < rowCount; r++) {
      const v = getNumeric(c, r);
      if (v != null && Number.isFinite(v)) {
        if (v < gMinVal) {
          gMinVal = v;
          gMinIdx = r;
        }
        if (v > gMaxVal) {
          gMaxVal = v;
          gMaxIdx = r;
        }
      }
    }
    if (gMinIdx >= 0) {
      keep[gMinIdx] = 1;
      pinned[gMinIdx] = 1;
    }
    if (gMaxIdx >= 0) {
      keep[gMaxIdx] = 1;
      pinned[gMaxIdx] = 1;
    }
  }

  const slotsPerBucket = Math.max(2, numCols * 2 + 1);
  const bucketCount = Math.max(1, Math.floor((maxPoints - 2) / slotsPerBucket));

  for (let b = 0; b < bucketCount; b++) {
    const start = Math.floor((b * rowCount) / bucketCount);
    const end = Math.floor(((b + 1) * rowCount) / bucketCount);
    if (end <= start) continue;

    for (let c = 0; c < numCols; c++) {
      let minVal = Infinity;
      let maxVal = -Infinity;
      let minIdx = -1;
      let maxIdx = -1;
      let firstValid = -1;
      let lastValid = -1;
      let firstNull = -1;
      let lastNull = -1;

      for (let r = start; r < end; r++) {
        const v = getNumeric(c, r);
        if (v != null && Number.isFinite(v)) {
          if (firstValid < 0) firstValid = r;
          lastValid = r;
          if (v < minVal) {
            minVal = v;
            minIdx = r;
          }
          if (v > maxVal) {
            maxVal = v;
            maxIdx = r;
          }
        } else {
          if (firstNull < 0) firstNull = r;
          lastNull = r;
        }
      }

      if (minIdx >= 0) keep[minIdx] = 1;
      if (maxIdx >= 0) keep[maxIdx] = 1;
      if (firstValid >= 0 && firstNull >= 0) {
        keep[firstValid] = 1;
        keep[lastValid] = 1;
        keep[firstNull] = 1;
        keep[lastNull] = 1;
      } else if (firstValid < 0 && firstNull >= 0) {
        keep[start] = 1;
        keep[end - 1] = 1;
      }
    }
  }

  const chosen: number[] = [];
  for (let i = 0; i < rowCount; i++) {
    if (keep[i] === 1) chosen.push(i);
  }
  if (chosen.length <= maxPoints) return chosen;

  const pinnedList: number[] = [];
  const unpinnedList: number[] = [];
  for (const idx of chosen) {
    if (pinned[idx] === 1) pinnedList.push(idx);
    else unpinnedList.push(idx);
  }

  if (pinnedList.length >= maxPoints) {
    return subsampleArrayKeepingEnds(pinnedList, maxPoints);
  }

  const budget = maxPoints - pinnedList.length;
  const sampledUnpinned = subsampleArrayKeepingEnds(unpinnedList, budget);
  const merged = [...pinnedList, ...sampledUnpinned];
  merged.sort((a, b) => a - b);
  return merged;
}

function evenlySampleRange(len: number, maxPoints: number): number[] {
  if (len <= maxPoints) return Array.from({ length: len }, (_, i) => i);
  const out: number[] = [];
  const step = (len - 1) / (maxPoints - 1);
  let last = -1;
  for (let i = 0; i < maxPoints - 1; i++) {
    const idx = Math.round(i * step);
    if (idx > last && idx < len - 1) {
      out.push(idx);
      last = idx;
    }
  }
  out.push(len - 1);
  return out;
}

function subsampleArrayKeepingEnds(arr: number[], target: number): number[] {
  if (target <= 0 || arr.length === 0) return [];
  if (arr.length <= target) return arr;
  if (target === 1) return [arr[0]];
  const out: number[] = [arr[0]];
  const innerTarget = target - 2;
  if (innerTarget > 0) {
    const span = arr.length - 2;
    for (let i = 0; i < innerTarget; i++) {
      const pos = 1 + Math.floor(((i + 0.5) * span) / innerTarget);
      if (pos > 0 && pos < arr.length - 1 && out[out.length - 1] !== arr[pos]) {
        out.push(arr[pos]);
      }
    }
  }
  if (out[out.length - 1] !== arr[arr.length - 1]) {
    out.push(arr[arr.length - 1]);
  }
  return out;
}

/**
 * Binary-searches a sorted timestamp array for the index closest to `targetMs`.
 */
export function findNearestTimestampIndex(ts: ArrayLike<number>, targetMs: number): number {
  const n = ts.length;
  if (n === 0) return -1;
  if (targetMs <= ts[0]) return 0;
  if (targetMs >= ts[n - 1]) return n - 1;

  let lo = 0;
  let hi = n - 1;
  while (lo + 1 < hi) {
    const mid = (lo + hi) >> 1;
    if (ts[mid] === targetMs) return mid;
    if (ts[mid] < targetMs) lo = mid;
    else hi = mid;
  }
  return Math.abs(ts[lo] - targetMs) <= Math.abs(ts[hi] - targetMs) ? lo : hi;
}

/**
 * Shortens verbose Grafana moving-average/percentile series labels for compact chart legends
 * while leaving full details for tooltips.
 */
export function shortenLegendLabel(rawName: string, fullName: string, lang: 'zh' | 'en'): string {
  const trimmedRaw = rawName.trim();
  const maPct = /^(\d+)\s+Day Moving\s+([\d.]+)%\s+Percentile\b/i.exec(trimmedRaw);
  if (maPct) {
    return `P${maPct[2]}`;
  }
  const maAvg = /^(\d+)\s+Day Moving\s+Average\b/i.exec(trimmedRaw);
  if (maAvg) {
    return lang === 'zh' ? `${maAvg[1]}天均线` : `${maAvg[1]}d mean`;
  }
  const maMed = /^(\d+)\s+Day Moving\s+Median\b/i.exec(trimmedRaw);
  if (maMed) {
    return lang === 'zh' ? `${maMed[1]}天中位数` : `${maMed[1]}d median`;
  }
  if (/^Battery Level$/i.test(trimmedRaw)) {
    return lang === 'zh' ? '电池电量' : 'Battery';
  }
  if (/^Usable Battery Level$/i.test(trimmedRaw)) {
    return lang === 'zh' ? '可用电量' : 'Usable';
  }
  return fullName
    .replace(/\s*（每[^）]+）/g, '')
    .replace(/\s*\([^)]*buckets\)\s*$/i, '')
    .trim() || fullName;
}
