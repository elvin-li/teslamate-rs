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
 * Simplifies a `[lat, lon][]` GPS polyline to at most `maxPoints` vertices using a
 * bounded priority-queue (max-heap) Ramer-Douglas-Peucker pass in equirectangular local meters.
 *
 * Unlike full-tree RDP recursion (which degrades to O(N^2) on collinear/stationary GPS runs and
 * can invert parent/child split weights), popping only the top `maxPoints - 2` intervals from a
 * max-heap runs in O(N log(maxPoints)), stops immediately when remaining chords have zero
 * deviation, and strictly preserves hierarchical parent-before-child vertex selection.
 */
export function simplifyTrackPolyline(
  points: [number, number][],
  maxPoints: number
): [number, number][] {
  const n = points.length;
  if (n <= 2 || maxPoints < 2 || n <= maxPoints) return points;

  const midLatRad = (points[n >> 1][0] * Math.PI) / 180;
  const cosLat = Math.max(0.05, Math.cos(midLatRad));
  const METERS_PER_DEG = 111_320;
  const xMeters = new Float64Array(n);
  const yMeters = new Float64Array(n);
  for (let i = 0; i < n; i++) {
    xMeters[i] = points[i][1] * cosLat * METERS_PER_DEG;
    yMeters[i] = points[i][0] * METERS_PER_DEG;
  }

  interface RdpSpan {
    a: number;
    b: number;
    split: number;
    distSq: number;
  }

  const measureSpan = (a: number, b: number): RdpSpan | null => {
    if (b - a <= 1) return null;
    const ax = xMeters[a];
    const ay = yMeters[a];
    const dx = xMeters[b] - ax;
    const dy = yMeters[b] - ay;
    const lenSq = dx * dx + dy * dy;
    let maxDistSq = 0;
    let split = -1;
    if (lenSq <= 1e-12) {
      for (let i = a + 1; i < b; i++) {
        const ex = xMeters[i] - ax;
        const ey = yMeters[i] - ay;
        const dSq = ex * ex + ey * ey;
        if (dSq > maxDistSq) {
          maxDistSq = dSq;
          split = i;
        }
      }
    } else {
      const invLenSq = 1 / lenSq;
      for (let i = a + 1; i < b; i++) {
        const px = xMeters[i];
        const py = yMeters[i];
        let t = ((px - ax) * dx + (py - ay) * dy) * invLenSq;
        if (t < 0) t = 0;
        else if (t > 1) t = 1;
        const projX = ax + t * dx - px;
        const projY = ay + t * dy - py;
        const dSq = projX * projX + projY * projY;
        if (dSq > maxDistSq) {
          maxDistSq = dSq;
          split = i;
        }
      }
    }
    return split > a ? { a, b, split, distSq: maxDistSq } : null;
  };

  const heap: RdpSpan[] = [];
  const higher = (x: RdpSpan, y: RdpSpan) =>
    x.distSq > y.distSq || (x.distSq === y.distSq && x.split < y.split);

  const pushHeap = (span: RdpSpan | null) => {
    if (!span) return;
    heap.push(span);
    let idx = heap.length - 1;
    while (idx > 0) {
      const parent = (idx - 1) >> 1;
      if (!higher(heap[idx], heap[parent])) break;
      const tmp = heap[parent];
      heap[parent] = heap[idx];
      heap[idx] = tmp;
      idx = parent;
    }
  };

  const popHeap = (): RdpSpan | undefined => {
    if (heap.length === 0) return undefined;
    const top = heap[0];
    const last = heap.pop()!;
    if (heap.length > 0) {
      heap[0] = last;
      let idx = 0;
      const len = heap.length;
      while (true) {
        const left = (idx << 1) + 1;
        const right = left + 1;
        let best = idx;
        if (left < len && higher(heap[left], heap[best])) best = left;
        if (right < len && higher(heap[right], heap[best])) best = right;
        if (best === idx) break;
        const tmp = heap[idx];
        heap[idx] = heap[best];
        heap[best] = tmp;
        idx = best;
      }
    }
    return top;
  };

  const keep = new Uint8Array(n);
  keep[0] = 1;
  keep[n - 1] = 1;
  let keptCount = 2;

  pushHeap(measureSpan(0, n - 1));
  while (keptCount < maxPoints && heap.length > 0) {
    const top = popHeap()!;
    keep[top.split] = 1;
    keptCount++;
    if (keptCount >= maxPoints) break;
    pushHeap(measureSpan(top.a, top.split));
    pushHeap(measureSpan(top.split, top.b));
  }

  // If collinear plateaus left room in budget, sample evenly across remaining interior gaps
  if (keptCount < maxPoints) {
    const remaining = maxPoints - keptCount;
    const stride = Math.max(1, Math.floor((n - 2) / (remaining + 1)));
    for (let i = stride; i < n - 1 && keptCount < maxPoints; i += stride) {
      if (keep[i] === 0) {
        keep[i] = 1;
        keptCount++;
      }
    }
  }

  const out: [number, number][] = new Array(keptCount);
  let w = 0;
  for (let i = 0; i < n; i++) {
    if (keep[i] === 1) out[w++] = points[i];
  }
  return out;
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
