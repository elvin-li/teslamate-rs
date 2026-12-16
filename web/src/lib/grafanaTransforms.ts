import type { ColumnarDataFrame, GlobalSettings } from './api';

export interface TableColumn {
  name: string;
  kind: string;
  refId?: string;
}

export interface TableRowFrame {
  columns: TableColumn[];
  rows: any[][];
}

export interface DynamicPanelConfig {
  min?: number;
  max?: number;
  thresholds?: { mode: 'absolute'; steps: { color: string; value: number | null }[] };
}

export interface ResolvedFieldConfig {
  displayName?: string;
  unit?: string;
  decimals?: number;
  color?: string;
  thresholds?: any;
  min?: number;
  max?: number;
  noValue?: string;
  mappings?: any[];
  hidden: boolean;
  align?: string;
  minWidth?: number;
  cellColorText: boolean;
  links?: any[];
}

export function frameToRowTable(frame: ColumnarDataFrame): TableRowFrame {
  const rows: any[][] = [];
  for (let r = 0; r < frame.row_count; r++) {
    rows.push(frame.columns.map((_, c) => frame.cols[c]?.[r] ?? null));
  }
  return {
    columns: frame.columns.map((c) => ({ ...c, refId: frame.ref_id })),
    rows,
  };
}

export function mergeRowTables(frames: ColumnarDataFrame[]): TableRowFrame {
  if (!frames.length) return { columns: [], rows: [] };
  if (frames.length === 1) return frameToRowTable(frames[0]);
  const cols: TableColumn[] = [];
  const colIdx = new Map<string, number>();
  for (const f of frames) {
    for (const c of f.columns) {
      if (!colIdx.has(c.name)) {
        colIdx.set(c.name, cols.length);
        cols.push({ ...c, refId: f.ref_id });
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

function compileGrafanaPattern(pat?: string): RegExp | null {
  if (!pat) return null;
  const trimmed = pat.trim();
  const slashMatch = /^\/(.*)\/([a-z]*)$/i.exec(trimmed);
  try {
    if (slashMatch) {
      return new RegExp(slashMatch[1], slashMatch[2]);
    }
    return new RegExp(trimmed);
  } catch {
    return null;
  }
}

export function reduceValuesList(vals: any[], calc: string): any {
  const clean = vals.filter((v) => v !== null && v !== undefined && v !== '');
  if (!clean.length) return null;
  switch (calc) {
    case 'firstNotNull':
      return clean[0];
    case 'last':
      return vals[vals.length - 1] ?? null;
    case 'lastNotNull':
      return clean[clean.length - 1];
    case 'count':
      return clean.length;
    case 'distinctCount': {
      const s = new Set(clean.map((x) => String(x)));
      return s.size;
    }
    case 'sum': {
      let total = 0;
      let any = false;
      for (const v of clean) {
        const n = Number(v);
        if (!Number.isNaN(n)) {
          total += n;
          any = true;
        }
      }
      return any ? total : clean[clean.length - 1];
    }
    case 'mean': {
      let total = 0;
      let cnt = 0;
      for (const v of clean) {
        const n = Number(v);
        if (!Number.isNaN(n)) {
          total += n;
          cnt++;
        }
      }
      return cnt > 0 ? total / cnt : clean[clean.length - 1];
    }
    case 'min': {
      let best: any = null;
      for (const v of clean) {
        if (best == null) {
          best = v;
        } else if (typeof v === 'number' && typeof best === 'number') {
          if (v < best) best = v;
        } else if (Number(v) < Number(best)) {
          best = v;
        }
      }
      return best;
    }
    case 'max': {
      let best: any = null;
      for (const v of clean) {
        if (best == null) {
          best = v;
        } else if (typeof v === 'number' && typeof best === 'number') {
          if (v > best) best = v;
        } else if (Number(v) > Number(best)) {
          best = v;
        }
      }
      return best;
    }
    default:
      return clean[clean.length - 1];
  }
}

export function reduceColumnValues(rows: any[][], colIdx: number, calc = 'lastNotNull'): any {
  if (colIdx < 0 || rows.length === 0) return null;
  const vals = rows.map((r) => r[colIdx]);
  return reduceValuesList(vals, calc);
}

function extractDynamicConfig(
  frames: ColumnarDataFrame[],
  transformations: any[]
): { dataFrames: ColumnarDataFrame[]; dynamicConfig: DynamicPanelConfig } {
  const cfgRefIds = new Set<string>();
  const dynamicConfig: DynamicPanelConfig = {};
  const thresholdSteps: { color: string; value: number | null }[] = [];

  for (const tr of transformations || []) {
    if (tr?.id !== 'configFromData') continue;
    const opt = tr.options || {};
    const refId: string | undefined = opt.configRefId;
    const srcFrame = refId
      ? frames.find((f) => f.ref_id === refId)
      : frames[frames.length - 1];
    if (!srcFrame || srcFrame.row_count === 0) continue;
    if (refId) cfgRefIds.add(refId);

    for (const m of opt.mappings || []) {
      const fIdx = srcFrame.columns.findIndex((c) => c.name === m.fieldName);
      if (fIdx < 0) continue;
      const rawVal = srcFrame.cols[fIdx]?.[0];
      const numVal = rawVal == null ? null : Number(rawVal);
      if (numVal == null || Number.isNaN(numVal)) continue;
      if (m.handlerKey === 'min') {
        dynamicConfig.min = numVal;
      } else if (m.handlerKey === 'max') {
        dynamicConfig.max = numVal;
      } else if (m.handlerKey === 'threshold1') {
        const color = m.handlerArguments?.threshold?.color || 'green';
        thresholdSteps.push({ color, value: numVal });
      }
    }
  }

  if (thresholdSteps.length > 0) {
    thresholdSteps.sort((a, b) => (a.value ?? -Infinity) - (b.value ?? -Infinity));
    dynamicConfig.thresholds = { mode: 'absolute', steps: thresholdSteps };
  }

  const remaining = cfgRefIds.size > 0 ? frames.filter((f) => !cfgRefIds.has(f.ref_id)) : frames;
  return {
    dataFrames: remaining.length > 0 ? remaining : frames,
    dynamicConfig,
  };
}

export function applyGrafanaTransformations(
  frames: ColumnarDataFrame[],
  transformations: any[]
): { table: TableRowFrame; dynamicConfig: DynamicPanelConfig } {
  const { dataFrames, dynamicConfig } = extractDynamicConfig(frames, transformations);
  let table = mergeRowTables(dataFrames);

  for (const tr of transformations || []) {
    const id = tr?.id;
    const opt = tr?.options || {};
    if (id === 'configFromData') {
      continue;
    } else if (id === 'merge') {
      table = mergeRowTables(dataFrames);
    } else if (id === 'joinByField' || id === 'seriesToColumns') {
      table = joinFramesByField(dataFrames, opt.byField);
    } else if (id === 'filterFieldsByName') {
      const includeNames: string[] | undefined = opt.include?.names;
      const excludeNames: string[] | undefined = opt.exclude?.names;
      const includeRe = compileGrafanaPattern(opt.include?.pattern);
      const excludeRe = compileGrafanaPattern(opt.exclude?.pattern);
      const keepIdx: number[] = [];
      table.columns.forEach((c, idx) => {
        if (includeNames && !includeNames.includes(c.name)) return;
        if (excludeNames && excludeNames.includes(c.name)) return;
        if (includeRe && !includeRe.test(c.name)) return;
        if (excludeRe && excludeRe.test(c.name)) return;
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
      const re = compileGrafanaPattern(opt.regex);
      if (re) {
        const rep = opt.renamePattern ?? '';
        table = {
          ...table,
          columns: table.columns.map((c) => ({ ...c, name: c.name.replace(re, rep) })),
        };
      }
    } else if (id === 'calculateField') {
      if (opt.mode === 'binary') {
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
      } else if (opt.mode === 'reduceRow') {
        const reducer = opt.reduce?.reducer || 'sum';
        const includeFields: string[] | undefined = opt.reduce?.include;
        const alias = opt.alias || reducer;
        const targetIdxs = table.columns
          .map((c, idx) => ({ c, idx }))
          .filter(({ c }) =>
            includeFields && includeFields.length > 0
              ? includeFields.includes(c.name)
              : c.kind === 'number'
          )
          .map(({ idx }) => idx);
        const nextCols = [...table.columns, { name: alias, kind: 'number' }];
        const nextRows = table.rows.map((r) => [...r, reduceValuesList(targetIdxs.map((i) => r[i]), reducer)]);
        table = { columns: nextCols, rows: nextRows };
      }
    } else if (id === 'groupBy' && opt.fields) {
      const fieldsCfg: Record<string, { operation?: string; aggregations?: string[] }> = opt.fields;
      const groupEntries: { name: string; colIdx: number }[] = [];
      const aggEntries: { name: string; colIdx: number; agg: string; outName: string; kind: string }[] = [];

      for (const [fName, cfg] of Object.entries(fieldsCfg)) {
        const colIdx = table.columns.findIndex((c) => c.name === fName);
        if (colIdx < 0) continue;
        if (cfg.operation === 'groupby') {
          groupEntries.push({ name: fName, colIdx });
        } else if (cfg.operation === 'aggregate') {
          for (const agg of cfg.aggregations || ['lastNotNull']) {
            const kind =
              agg === 'count' || agg === 'distinctCount' || agg === 'sum' || agg === 'mean'
                ? 'number'
                : table.columns[colIdx].kind;
            aggEntries.push({
              name: fName,
              colIdx,
              agg,
              outName: `${fName} (${agg})`,
              kind,
            });
          }
        }
      }

      if (groupEntries.length > 0 || aggEntries.length > 0) {
        const groups = new Map<string, { keyVals: any[]; rows: any[][] }>();
        for (const r of table.rows) {
          const keyVals = groupEntries.map((g) => r[g.colIdx]);
          // Skip groups where primary groupby key is completely null/empty
          if (groupEntries.length > 0 && keyVals.every((v) => v == null || v === '')) continue;
          const k = keyVals.map((v) => String(v ?? '')).join('\u0000');
          let g = groups.get(k);
          if (!g) {
            g = { keyVals, rows: [] };
            groups.set(k, g);
          }
          g.rows.push(r);
        }

        const outCols: TableColumn[] = [
          ...groupEntries.map((g) => ({ ...table.columns[g.colIdx], name: g.name })),
          ...aggEntries.map((a) => ({ name: a.outName, kind: a.kind })),
        ];
        const outRows: any[][] = [];
        for (const g of groups.values()) {
          const row = [
            ...g.keyVals,
            ...aggEntries.map((a) => reduceColumnValues(g.rows, a.colIdx, a.agg)),
          ];
          outRows.push(row);
        }
        table = { columns: outCols, rows: outRows };
      }
    } else if (id === 'reduce') {
      const reducers: string[] = opt.reducers || ['lastNotNull'];
      const outCols: TableColumn[] = [
        { name: 'Field', kind: 'string' },
        ...reducers.map((r) => ({ name: r, kind: 'number' })),
      ];
      const outRows: any[][] = [];
      table.columns.forEach((c, idx) => {
        if (c.kind === 'time') return;
        outRows.push([c.name, ...reducers.map((r) => reduceColumnValues(table.rows, idx, r))]);
      });
      table = { columns: outCols, rows: outRows };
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
            const cmp =
              typeof va === 'number' && typeof vb === 'number'
                ? va - vb
                : String(va).localeCompare(String(vb));
            return desc ? -cmp : cmp;
          }),
        };
      }
    }
  }

  return { table, dynamicConfig };
}

function overrideMatchesColumn(matcher: any, col: TableColumn): boolean {
  if (!matcher) return false;
  if (matcher.id === 'byName') {
    return matcher.options === col.name;
  }
  if (matcher.id === 'byRegexp') {
    const re = compileGrafanaPattern(matcher.options);
    return re ? re.test(col.name) : false;
  }
  if (matcher.id === 'byFrameRefID') {
    return Boolean(col.refId && col.refId === matcher.options);
  }
  return false;
}

export function resolveFieldConfig(
  panel: any,
  col: TableColumn,
  vars: Record<string, string> = {},
  dynamicConfig?: DynamicPanelConfig
): ResolvedFieldConfig {
  const defs = panel.field_config?.defaults || {};
  const out: ResolvedFieldConfig = {
    displayName: defs.displayName || undefined,
    unit: defs.unit || undefined,
    decimals: defs.decimals != null ? Number(defs.decimals) : undefined,
    color: defs.color?.fixedColor ? mapGrafanaColorName(defs.color.fixedColor) : undefined,
    thresholds: dynamicConfig?.thresholds || defs.thresholds,
    min: dynamicConfig?.min ?? (defs.min != null ? Number(defs.min) : undefined),
    max: dynamicConfig?.max ?? (defs.max != null ? Number(defs.max) : undefined),
    noValue: defs.noValue || undefined,
    mappings: Array.isArray(defs.mappings) ? defs.mappings : undefined,
    hidden: false,
    align: defs.custom?.align,
    minWidth: defs.custom?.minWidth != null ? Number(defs.custom.minWidth) : undefined,
    cellColorText: defs.custom?.cellOptions?.type === 'color-text',
    links: Array.isArray(defs.links) ? defs.links : undefined,
  };

  for (const ov of panel.field_config?.overrides || []) {
    if (!overrideMatchesColumn(ov.matcher, col)) continue;
    for (const prop of ov.properties || []) {
      const val = prop.value;
      switch (prop.id) {
        case 'displayName':
          out.displayName = typeof val === 'string' ? interpolateVarString(val, vars) : val;
          break;
        case 'unit':
          out.unit = typeof val === 'string' ? interpolateVarString(val, vars) : val;
          break;
        case 'decimals':
          out.decimals = val != null ? Number(val) : undefined;
          break;
        case 'min':
          out.min = val != null ? Number(val) : undefined;
          break;
        case 'max':
          out.max = val != null ? Number(val) : undefined;
          break;
        case 'noValue':
          out.noValue = val != null ? String(val) : undefined;
          break;
        case 'thresholds':
          out.thresholds = val;
          break;
        case 'mappings':
          out.mappings = Array.isArray(val) ? val : out.mappings;
          break;
        case 'links':
          out.links = Array.isArray(val) ? val : out.links;
          break;
        case 'color':
          if (val?.fixedColor) out.color = mapGrafanaColorName(val.fixedColor);
          break;
        case 'custom.hideFrom.viz':
        case 'custom.hidden':
          if (val === true) out.hidden = true;
          break;
        case 'custom.align':
          out.align = val;
          break;
        case 'custom.minWidth':
          out.minWidth = Number(val);
          break;
        case 'custom.width':
          out.minWidth = Number(val);
          break;
        case 'custom.cellOptions':
          if (val?.type === 'color-text') out.cellColorText = true;
          break;
      }
    }
  }

  return out;
}

function interpolateVarString(s: string, vars: Record<string, string>): string {
  return s
    .replace(/\$\{([a-zA-Z0-9_]+)(?::[^}]+)?\}/g, (_, k) => vars[k] ?? `$${k}`)
    .replace(/\$([a-zA-Z0-9_]+)/g, (_, k) => vars[k] ?? `$${k}`);
}

function applyValueMappings(val: any, mappings?: any[]): { text: string; color?: string } | null {
  if (!mappings || !mappings.length) return null;
  for (const m of mappings) {
    if (m.type === 'special' && m.options) {
      if (m.options.match === 'null' && (val == null || val === '')) {
        return {
          text: m.options.result?.text ?? '—',
          color: m.options.result?.color ? mapGrafanaColorName(m.options.result.color) : undefined,
        };
      }
      if (m.options.match === 'nan' && typeof val === 'number' && Number.isNaN(val)) {
        return { text: m.options.result?.text ?? 'NaN' };
      }
    } else if (m.type === 'value' && m.options && val != null) {
      const hit = m.options[String(val)];
      if (hit) {
        return {
          text: hit.text ?? String(val),
          color: hit.color ? mapGrafanaColorName(hit.color) : undefined,
        };
      }
    }
  }
  return null;
}

function pad2(n: number): string {
  return String(n).padStart(2, '0');
}

function fmtDatePattern(ms: number, pattern: string): string {
  const d = new Date(ms);
  if (Number.isNaN(d.getTime())) return '—';
  const y = d.getFullYear();
  const mo = pad2(d.getMonth() + 1);
  const da = pad2(d.getDate());
  const h = pad2(d.getHours());
  const mi = pad2(d.getMinutes());
  const s = pad2(d.getSeconds());
  if (pattern === 'YYYY-MM-DD') return `${y}-${mo}-${da}`;
  if (pattern === 'HH:mm') return `${h}:${mi}`;
  return `${y}-${mo}-${da} ${h}:${mi}:${s}`;
}

export function formatGrafanaValue(
  val: any,
  unit?: string,
  decimals?: number,
  settings?: GlobalSettings,
  mappings?: any[]
): string {
  const mapped = applyValueMappings(val, mappings);
  if (mapped) return mapped.text;

  if (val == null || val === '') return '—';

  if (unit === 'bool_on_off') {
    const b = val === true || val === 1 || val === 'true' || val === '1' || val === 'on';
    return b ? 'On' : 'Off';
  }

  if (typeof val === 'string') {
    if (unit === 'dateTimeAsLocal' && /^\d+$/.test(val)) {
      return new Date(Number(val)).toLocaleString();
    }
    if (unit?.startsWith('time:') && /^\d+$/.test(val)) {
      return fmtDatePattern(Number(val), unit.slice(5).trim());
    }
    return val;
  }

  const num = Number(val);
  if (Number.isNaN(num)) return String(val);

  if (unit?.startsWith('time:')) {
    return fmtDatePattern(num, unit.slice(5).trim());
  }

  const dec = decimals ?? (Math.abs(num) >= 100 ? 0 : Math.abs(num) >= 10 ? 1 : 2);
  switch (unit) {
    case 'percent':
    case '%':
      return `${num.toFixed(decimals ?? 1)}%`;
    case 'percentunit':
      return `${(num * 100).toFixed(decimals ?? 1)}%`;
    case 'kwatth':
      return `${num.toFixed(decimals ?? 2)} kWh`;
    case 'kwatt':
      return `${num.toFixed(decimals ?? 1)} kW`;
    case 'watt':
      return `${num.toFixed(decimals ?? 0)} W`;
    case 'volt':
      return `${num.toFixed(decimals ?? 0)} V`;
    case 'amp':
      return `${num.toFixed(decimals ?? 0)} A`;
    case 'Wh/km':
    case 'Wh/mi':
      return `${num.toFixed(decimals ?? 0)} ${unit}`;
    case 'lengthkm':
    case 'km':
      return `${num.toFixed(decimals ?? 1)} km`;
    case 'lengthmi':
    case 'mi':
      return `${num.toFixed(decimals ?? 1)} mi`;
    case 'lengthm':
    case 'm': {
      // Grafana uses 'm' for minutes in stat panels & duration overrides, vs 'lengthm' for meters
      if (unit === 'lengthm') return `${num.toFixed(decimals ?? 0)} m`;
      const mins = Math.round(num);
      if (mins >= 60) return `${Math.floor(mins / 60)}h ${mins % 60}m`;
      return `${mins} min`;
    }
    case 'lengthft':
    case 'feet':
      return `${num.toFixed(decimals ?? 0)} ft`;
    case 'velocitykmh':
      return `${num.toFixed(decimals ?? 0)} km/h`;
    case 'velocitymph':
      return `${num.toFixed(decimals ?? 0)} mph`;
    case 'celsius':
      return `${num.toFixed(decimals ?? 1)} °C`;
    case 'fahrenheit':
      return `${num.toFixed(decimals ?? 1)} °F`;
    case 'degree':
      return `${num.toFixed(decimals ?? 1)} °${settings?.unit_of_temperature || 'C'}`;
    case 'pressurebar':
      return `${num.toFixed(decimals ?? 2)} bar`;
    case 'pressurepsi':
      return `${num.toFixed(decimals ?? 1)} psi`;
    case 'ms':
      return num >= 1000 ? `${(num / 1000).toFixed(1)} s` : `${num.toFixed(0)} ms`;
    case 's':
    case 'dtdurations': {
      const secs = Math.max(0, Math.round(num));
      const d = Math.floor(secs / 86400);
      const h = Math.floor((secs % 86400) / 3600);
      const m = Math.floor((secs % 3600) / 60);
      if (d > 0) return `${d}d ${h}h`;
      if (h > 0) return `${h}h ${m}m`;
      return `${m}m`;
    }
    case 'clocks':
      return `${num.toFixed(decimals ?? 0)} h`;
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
    case 'short':
    case 'none':
    case 'string':
    default:
      return Number.isInteger(num) && decimals == null ? num.toLocaleString() : num.toFixed(dec);
  }
}

export function resolveGrafanaThresholdColor(val: any, fieldConfigOrObj: any): string | undefined {
  const num = Number(val);
  if (val == null || Number.isNaN(num)) return undefined;
  const steps = fieldConfigOrObj?.steps || fieldConfigOrObj?.defaults?.thresholds?.steps;
  if (!Array.isArray(steps) || steps.length === 0) return undefined;
  let picked: string | undefined;
  for (const st of steps) {
    if (st.value == null || num >= Number(st.value)) {
      picked = mapGrafanaColorName(st.color);
    }
  }
  return picked;
}

export function mapGrafanaColorName(name?: string): string | undefined {
  if (!name || name === 'transparent') return undefined;
  const isLight =
    typeof document !== 'undefined' &&
    document.documentElement.getAttribute('data-theme') === 'light';

  switch (name) {
    case 'text':
    case '#c7d0d9':
    case '#d8d9da':
    case '#ccccdc':
      return 'var(--bulma-text-strong)';
    case 'green':
    case 'semi-dark-green':
    case 'light-green':
    case 'dark-green':
      return isLight ? '#2e8b57' : '#73bf69';
    case 'super-light-green':
      return isLight ? '#2e8b57' : '#96d98d';
    case 'red':
    case 'semi-dark-red':
    case 'light-red':
    case 'dark-red':
      return isLight ? '#d93648' : '#f2495c';
    case 'yellow':
    case 'semi-dark-yellow':
    case 'light-yellow':
      return isLight ? '#b87a00' : '#fade2a';
    case 'orange':
    case 'semi-dark-orange':
    case 'super-light-orange':
      return isLight ? '#cc5c00' : '#ff9830';
    case 'blue':
    case 'semi-dark-blue':
    case 'light-blue':
    case 'dark-blue':
    case 'super-light-blue':
      return isLight ? '#2463eb' : '#6e9fff';
    case 'purple':
      return '#b877d9';
    default:
      return name;
  }
}
