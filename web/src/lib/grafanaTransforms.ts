import type { ColumnarDataFrame, GlobalSettings } from './api';

export interface TableRowFrame {
  columns: { name: string; kind: string }[];
  rows: any[][];
}

export function frameToRowTable(frame: ColumnarDataFrame): TableRowFrame {
  const rows: any[][] = [];
  for (let r = 0; r < frame.row_count; r++) {
    rows.push(frame.columns.map((_, c) => frame.cols[c]?.[r] ?? null));
  }
  return { columns: frame.columns.map((c) => ({ ...c })), rows };
}

export function mergeRowTables(frames: ColumnarDataFrame[]): TableRowFrame {
  if (!frames.length) return { columns: [], rows: [] };
  if (frames.length === 1) return frameToRowTable(frames[0]);
  const cols: { name: string; kind: string }[] = [];
  const colIdx = new Map<string, number>();
  for (const f of frames) {
    for (const c of f.columns) {
      if (!colIdx.has(c.name)) {
        colIdx.set(c.name, cols.length);
        cols.push({ ...c });
      }
    }
  }
  const rows: any[][] = [];
  for (const f of frames) {
    for (let r = 0; r < f.row_count; r++) {
      const row = new Array(cols.length).fill(null);
      for (let c = 0; c < f.columns.length; c++) {
        const dst = colIdx.get(f.columns[c].name)!;
        row[dst] = f.cols[c]?.[r] ?? null;
      }
      rows.push(row);
    }
  }
  return { columns: cols, rows };
}

export function joinFramesByField(frames: ColumnarDataFrame[], byField?: string): TableRowFrame {
  if (frames.length <= 1) return mergeRowTables(frames);
  const keyName = byField || frames[0].columns[0]?.name || 'time';
  const base = frameToRowTable(frames[0]);
  const baseKeyIdx = base.columns.findIndex((c) => c.name === keyName);
  if (baseKeyIdx < 0) return mergeRowTables(frames);

  const byKey = new Map<string, any[]>();
  for (const r of base.rows) {
    byKey.set(String(r[baseKeyIdx]), [...r]);
  }

  let cols = [...base.columns];
  for (let fi = 1; fi < frames.length; fi++) {
    const cur = frameToRowTable(frames[fi]);
    const kIdx = cur.columns.findIndex((c) => c.name === keyName);
    if (kIdx < 0) continue;
    const offset = cols.length;
    const extraCols = cur.columns.filter((_, i) => i !== kIdx);
    cols = cols.concat(extraCols);
    for (const rowMap of byKey.values()) {
      while (rowMap.length < cols.length) rowMap.push(null);
    }
    for (const r of cur.rows) {
      const k = String(r[kIdx]);
      let target = byKey.get(k);
      if (!target) {
        target = new Array(cols.length).fill(null);
        target[baseKeyIdx] = r[kIdx];
        byKey.set(k, target);
      }
      let w = offset;
      for (let i = 0; i < cur.columns.length; i++) {
        if (i !== kIdx) target[w++] = r[i];
      }
    }
  }
  return { columns: cols, rows: Array.from(byKey.values()) };
}

export function applyGrafanaTransformations(
  frames: ColumnarDataFrame[],
  transformations: any[]
): { table: TableRowFrame; fieldOverrides: Record<string, Record<string, any>> } {
  let table = mergeRowTables(frames);
  const fieldOverrides: Record<string, Record<string, any>> = {};

  for (const tr of transformations || []) {
    const id = tr?.id;
    const opt = tr?.options || {};
    if (id === 'merge') {
      table = mergeRowTables(frames);
    } else if (id === 'joinByField' || id === 'seriesToColumns') {
      table = joinFramesByField(frames, opt.byField);
    } else if (id === 'filterFieldsByName') {
      const includeNames: string[] | undefined = opt.include?.names;
      const excludeNames: string[] | undefined = opt.exclude?.names;
      const keepIdx: number[] = [];
      table.columns.forEach((c, idx) => {
        if (includeNames && !includeNames.includes(c.name)) return;
        if (excludeNames && excludeNames.includes(c.name)) return;
        keepIdx.push(idx);
      });
      if (keepIdx.length) {
        table = {
          columns: keepIdx.map((i) => table.columns[i]),
          rows: table.rows.map((r) => keepIdx.map((i) => r[i])),
        };
      }
    } else if (id === 'organize') {
      const excludeByName: Record<string, boolean> = opt.excludeByName || {};
      const indexByName: Record<string, number> = opt.indexByName || {};
      const renameByName: Record<string, string> = opt.renameByName || {};
      const indices = table.columns
        .map((c, idx) => ({ idx, name: c.name, order: indexByName[c.name] ?? idx }))
        .filter((x) => !excludeByName[x.name])
        .sort((a, b) => a.order - b.order);
      table = {
        columns: indices.map((x) => ({
          ...table.columns[x.idx],
          name: renameByName[x.name] || table.columns[x.idx].name,
        })),
        rows: table.rows.map((r) => indices.map((x) => r[x.idx])),
      };
    } else if (id === 'renameByRegex' && opt.regex) {
      try {
        const re = new RegExp(opt.regex, 'g');
        const rep = opt.renamePattern ?? '';
        table = {
          ...table,
          columns: table.columns.map((c) => ({ ...c, name: c.name.replace(re, rep) })),
        };
      } catch {
        // ignore bad regex
      }
    } else if (id === 'calculateField' && opt.mode === 'binary') {
      const bin = opt.binary || {};
      const leftIdx = table.columns.findIndex((c) => c.name === bin.left);
      const rightIdx = table.columns.findIndex((c) => c.name === bin.right);
      const rightConst = Number(bin.right);
      const op = bin.operator || '+';
      const alias = opt.alias || `${bin.left || ''} ${op} ${bin.right || ''}`;
      if (leftIdx >= 0) {
        const nextCols = [...table.columns, { name: alias, kind: 'number' }];
        const nextRows = table.rows.map((r) => {
          const a = Number(r[leftIdx]);
          const b = rightIdx >= 0 ? Number(r[rightIdx]) : rightConst;
          let res: number | null = null;
          if (!Number.isNaN(a) && !Number.isNaN(b)) {
            if (op === '+') res = a + b;
            else if (op === '-') res = a - b;
            else if (op === '*') res = a * b;
            else if (op === '/') res = b !== 0 ? a / b : null;
          }
          return [...r, res];
        });
        table = { columns: nextCols, rows: nextRows };
      }
    } else if (id === 'sortBy' && Array.isArray(opt.sort) && opt.sort.length > 0) {
      const s = opt.sort[0];
      const idx = table.columns.findIndex((c) => c.name === s.field);
      if (idx >= 0) {
        const desc = !!s.desc;
        table = {
          ...table,
          rows: [...table.rows].sort((a, b) => {
            const va = a[idx];
            const vb = b[idx];
            if (va == null && vb == null) return 0;
            if (va == null) return 1;
            if (vb == null) return -1;
            const cmp = typeof va === 'number' && typeof vb === 'number'
              ? va - vb
              : String(va).localeCompare(String(vb));
            return desc ? -cmp : cmp;
          }),
        };
      }
    } else if (id === 'configFromData' && Array.isArray(opt.configRefId ? [opt] : [])) {
      // Capture row-0 thresholds / displayName config if present
      if (table.rows.length > 0 && opt.mappings) {
        for (const m of opt.mappings) {
          if (m.fieldName && m.handlerKey) {
            fieldOverrides[m.fieldName] = fieldOverrides[m.fieldName] || {};
            const colI = table.columns.findIndex((c) => c.name === m.fieldName);
            if (colI >= 0) fieldOverrides[m.fieldName][m.handlerKey] = table.rows[0][colI];
          }
        }
      }
    }
  }

  return { table, fieldOverrides };
}

export function formatGrafanaValue(
  val: any,
  unit?: string,
  decimals?: number,
  settings?: GlobalSettings
): string {
  if (val == null || val === '') return '—';
  if (typeof val === 'string') {
    if (unit === 'dateTimeAsLocal' && /^\d+$/.test(val)) {
      return new Date(Number(val)).toLocaleString();
    }
    return val;
  }
  const num = Number(val);
  if (Number.isNaN(num)) return String(val);

  const dec = decimals ?? (Math.abs(num) >= 100 ? 0 : Math.abs(num) >= 10 ? 1 : 2);
  switch (unit) {
    case 'percent':
      return `${num.toFixed(decimals ?? 1)}%`;
    case 'percentunit':
      return `${(num * 100).toFixed(decimals ?? 1)}%`;
    case 'kwatth':
      return `${num.toFixed(decimals ?? 2)} kWh`;
    case 'kwatt':
      return `${num.toFixed(decimals ?? 1)} kW`;
    case 'volt':
      return `${num.toFixed(decimals ?? 0)} V`;
    case 'm':
      return `${num.toFixed(decimals ?? 0)} m`;
    case 'degree':
      return `${num.toFixed(decimals ?? 1)} °${settings?.unit_of_temperature || 'C'}`;
    case 'ms':
      return num >= 1000 ? `${(num / 1000).toFixed(1)} s` : `${num.toFixed(0)} ms`;
    case 'dtdurations': {
      const secs = Math.max(0, Math.round(num));
      const d = Math.floor(secs / 86400);
      const h = Math.floor((secs % 86400) / 3600);
      const m = Math.floor((secs % 3600) / 60);
      if (d > 0) return `${d}d ${h}h`;
      if (h > 0) return `${h}h ${m}m`;
      return `${m}m`;
    }
    case 'bytes': {
      if (num >= 1024 * 1024 * 1024) return `${(num / (1024 * 1024 * 1024)).toFixed(2)} GiB`;
      if (num >= 1024 * 1024) return `${(num / (1024 * 1024)).toFixed(1)} MiB`;
      if (num >= 1024) return `${(num / 1024).toFixed(1)} KiB`;
      return `${num.toFixed(0)} B`;
    }
    case 'dateTimeAsLocal':
      return new Date(num).toLocaleString();
    case 'locale':
      return num.toLocaleString();
    default:
      return Number.isInteger(num) && decimals == null ? num.toLocaleString() : num.toFixed(dec);
  }
}

export function resolveGrafanaThresholdColor(val: any, fieldConfig: any): string | undefined {
  const num = Number(val);
  if (val == null || Number.isNaN(num)) return undefined;
  const steps = fieldConfig?.defaults?.thresholds?.steps;
  if (!Array.isArray(steps) || steps.length === 0) return undefined;
  let picked: string | undefined;
  for (const st of steps) {
    if (st.value == null || num >= Number(st.value)) {
      picked = mapGrafanaColorName(st.color);
    }
  }
  return picked;
}

export function mapGrafanaColorName(name?: string): string {
  switch (name) {
    case 'green':
    case 'semi-dark-green':
      return '#73bf69';
    case 'red':
    case 'semi-dark-red':
      return '#f2495c';
    case 'yellow':
    case 'semi-dark-yellow':
      return '#fade2a';
    case 'orange':
    case 'semi-dark-orange':
      return '#ff9830';
    case 'blue':
    case 'semi-dark-blue':
      return '#5794f2';
    case 'purple':
      return '#b877d9';
    case 'text':
      return 'var(--bulma-text-strong)';
    default:
      return name || '#5794f2';
  }
}
