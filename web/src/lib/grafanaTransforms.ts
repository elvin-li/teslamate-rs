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
  cellGaugeMode?: 'basic' | 'gradient' | 'lcd';
  axisPlacement?: 'auto' | 'left' | 'right' | 'hidden';
  axisLabel?: string;
  axisSoftMin?: number;
  axisSoftMax?: number;
  axisCenteredZero?: boolean;
  drawStyle?: 'line' | 'bars' | 'points';
  xyShow?: 'points' | 'lines' | 'points+lines';
  pointSize?: number;
  colorMode?: string;
  lineInterpolation?: 'linear' | 'smooth' | 'stepBefore' | 'stepAfter';
  fillBelowTo?: string;
  gradientMode?: string;
  spanNulls?: boolean | number;
  thresholdsStyleMode?: string;
  fillOpacity?: number;
  lineWidth?: number;
  showPoints?: 'auto' | 'always' | 'never';
  lineStyle?: string;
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

export function compareGrafanaCellValues(va: any, vb: any): number {
  if (va == null && vb == null) return 0;
  if (va == null) return 1;
  if (vb == null) return -1;
  if (typeof va === 'number' && typeof vb === 'number') {
    if (Number.isNaN(va) && Number.isNaN(vb)) return 0;
    if (Number.isNaN(va)) return 1;
    if (Number.isNaN(vb)) return -1;
    return va - vb;
  }
  const sa = typeof va === 'string' ? va.trim() : '';
  const sb = typeof vb === 'string' ? vb.trim() : '';
  const na = typeof va === 'number' ? va : sa !== '' ? Number(sa) : NaN;
  const nb = typeof vb === 'number' ? vb : sb !== '' ? Number(sb) : NaN;
  if (Number.isFinite(na) && Number.isFinite(nb)) {
    return na - nb;
  }
  return String(va).localeCompare(String(vb), undefined, { numeric: true });
}

export function joinFramesByField(frames: ColumnarDataFrame[], byField?: string): TableRowFrame {
  if (frames.length <= 1) return mergeRowTables(frames);
  const keyName = byField || frames[0].columns[0]?.name || 'time';
  const baseKeyIdx = frames[0].columns.findIndex((c) => c.name === keyName);
  if (baseKeyIdx < 0) return mergeRowTables(frames);

  // Pass 1: Pre-compute full union column schema across all participating frames
  // so every joined row array is allocated once at exact final width.
  const cols: TableColumn[] = frames[0].columns.map((c) => ({ ...c, refId: frames[0].ref_id }));
  const colIndexByName = new Map<string, number>();
  cols.forEach((c, idx) => colIndexByName.set(c.name, idx));

  const framePlans: { f: ColumnarDataFrame; kIdx: number; dstIdxForCol: number[] }[] = [];
  for (let fi = 1; fi < frames.length; fi++) {
    const f = frames[fi];
    const kIdx = f.columns.findIndex((c) => c.name === keyName);
    if (kIdx < 0) continue;
    const dstIdxForCol = f.columns.map((c, ci) => {
      if (ci === kIdx) return baseKeyIdx;
      const existing = colIndexByName.get(c.name);
      if (existing != null) return existing;
      const nextIdx = cols.length;
      cols.push({ ...c, refId: f.ref_id });
      colIndexByName.set(c.name, nextIdx);
      return nextIdx;
    });
    framePlans.push({ f, kIdx, dstIdxForCol });
  }

  let nullSeq = 0;
  const makeJoinKey = (v: any): string => {
    if (v === null || v === undefined) return `\u0000null_${nullSeq++}`;
    if (typeof v === 'number') return `n:${v}`;
    const s = String(v);
    if (s !== '' && /^[-+]?\d+(?:\.\d+)?$/.test(s)) {
      const n = Number(s);
      if (Number.isFinite(n)) return `n:${n}`;
    }
    return `s:${s}`;
  };

  const totalWidth = cols.length;
  const byKey = new Map<string, any[]>();
  const baseFrame = frames[0];
  for (let r = 0; r < baseFrame.row_count; r++) {
    const row = new Array(totalWidth).fill(null);
    for (let c = 0; c < baseFrame.columns.length; c++) {
      row[c] = baseFrame.cols[c]?.[r] ?? null;
    }
    byKey.set(makeJoinKey(row[baseKeyIdx]), row);
  }

  for (const { f, kIdx, dstIdxForCol } of framePlans) {
    for (let r = 0; r < f.row_count; r++) {
      const rawKey = f.cols[kIdx]?.[r] ?? null;
      const k = makeJoinKey(rawKey);
      let target = byKey.get(k);
      if (!target) {
        target = new Array(totalWidth).fill(null);
        target[baseKeyIdx] = rawKey;
        byKey.set(k, target);
      }
      for (let i = 0; i < f.columns.length; i++) {
        if (i === kIdx) continue;
        const dst = dstIdxForCol[i];
        const val = f.cols[i]?.[r] ?? null;
        if (target[dst] == null || target[dst] === '') {
          target[dst] = val;
        } else if (val != null && val !== '' && cols[dst]?.name !== 'display') {
          target[dst] = val;
        }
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
      // Strip stateful 'g' / 'y' flags so repeated `.test()` calls never alternate on `lastIndex`.
      const safeFlags = slashMatch[2].replace(/[gy]/gi, '');
      return new RegExp(slashMatch[1], safeFlags);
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
    if (!thresholdSteps.some((s) => s.value == null)) {
      thresholdSteps.unshift({ color: 'red', value: null });
    }
    dynamicConfig.thresholds = { mode: 'absolute', steps: thresholdSteps };
  }

  const remaining = cfgRefIds.size > 0 ? frames.filter((f) => !cfgRefIds.has(f.ref_id)) : frames;
  return {
    dataFrames: remaining.length > 0 ? remaining : frames,
    dynamicConfig,
  };
}

function resolveBinaryOperand(
  operand: any,
  columns: TableColumn[]
): { kind: 'col'; idx: number } | { kind: 'fixed'; value: number } | null {
  if (operand == null) return null;
  if (typeof operand === 'string' || typeof operand === 'number') {
    const s = String(operand);
    const colIdx = columns.findIndex((c) => c.name === s);
    if (colIdx >= 0) return { kind: 'col', idx: colIdx };
    const n = Number(s);
    if (!Number.isNaN(n) && s.trim() !== '') return { kind: 'fixed', value: n };
    return null;
  }
  if (typeof operand === 'object') {
    if (operand.fixed != null) {
      const n = Number(operand.fixed);
      if (!Number.isNaN(n)) return { kind: 'fixed', value: n };
    }
    const matcher = operand.matcher;
    if (matcher) {
      if (matcher.id === 'byName') {
        const idx = columns.findIndex((c) => c.name === matcher.options);
        if (idx >= 0) return { kind: 'col', idx };
      } else if (matcher.id === 'byRegexp') {
        const re = compileGrafanaPattern(matcher.options);
        const idx = re ? columns.findIndex((c) => re.test(c.name)) : -1;
        if (idx >= 0) return { kind: 'col', idx };
      }
    }
  }
  return null;
}

export function applyGrafanaTransformations(
  frames: ColumnarDataFrame[],
  transformations: any[],
  vars: Record<string, string> = {},
  varTexts: Record<string, string> = {}
): { table: TableRowFrame; dynamicConfig: DynamicPanelConfig; dataFrames: ColumnarDataFrame[] } {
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
      const hasMultiFrames = dataFrames.length > 1;
      if (hasMultiFrames) {
        table = joinFramesByField(dataFrames, opt.byField);
      } else if (opt.byField && table.columns.some((c) => c.name === opt.byField)) {
        // Already merged table with repeated timestamps? Group & coalesce rows by opt.byField
        const kIdx = table.columns.findIndex((c) => c.name === opt.byField);
        const byK = new Map<string, any[]>();
        for (const r of table.rows) {
          const k = String(r[kIdx]);
          let target = byK.get(k);
          if (!target) {
            target = [...r];
            byK.set(k, target);
          } else {
            for (let i = 0; i < r.length; i++) {
              if (target[i] == null || target[i] === '') target[i] = r[i];
            }
          }
        }
        table = { columns: table.columns, rows: Array.from(byK.values()) };
      }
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
      table = {
        columns: keepIdx.map((i) => table.columns[i]),
        rows: keepIdx.length > 0 ? table.rows.map((r) => keepIdx.map((i) => r[i])) : [],
      };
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
        const leftRef = resolveBinaryOperand(bin.left, table.columns);
        const rightRef = resolveBinaryOperand(bin.right, table.columns);
        const op = bin.operator || '+';
        const rawAlias = opt.alias || `${typeof bin.left === 'string' ? bin.left : bin.left?.matcher?.options || ''} ${op} ${typeof bin.right === 'string' ? bin.right : bin.right?.fixed ?? bin.right?.matcher?.options ?? ''}`;
        const alias = interpolateVarString(rawAlias, vars, varTexts);
        if (leftRef && rightRef) {
          const newCol: TableColumn = { name: alias, kind: 'number' };
          const computedCol = table.rows.map((r) => {
            const rawA = leftRef.kind === 'fixed' ? leftRef.value : r[leftRef.idx];
            const rawB = rightRef.kind === 'fixed' ? rightRef.value : r[rightRef.idx];
            const a = rawA == null || rawA === '' ? NaN : Number(rawA);
            const b = rawB == null || rawB === '' ? NaN : Number(rawB);
            let res: number | null = null;
            if (!Number.isNaN(a) && !Number.isNaN(b)) {
              if (op === '+') res = a + b;
              else if (op === '-') res = a - b;
              else if (op === '*') res = a * b;
              else if (op === '/') res = b !== 0 ? a / b : null;
            }
            return res;
          });
          if (opt.replaceFields) {
            table = {
              columns: [newCol],
              rows: computedCol.map((v) => [v]),
            };
          } else {
            table = {
              columns: [...table.columns, newCol],
              rows: table.rows.map((r, i) => [...r, computedCol[i]]),
            };
          }
        }
      } else if (opt.mode === 'reduceRow') {
        const reducer = opt.reduce?.reducer || 'sum';
        const includeFields: string[] | undefined = opt.reduce?.include;
        const alias = interpolateVarString(opt.alias || reducer, vars, varTexts);
        const targetIdxs = table.columns
          .map((c, idx) => ({ c, idx }))
          .filter(({ c }) =>
            includeFields && includeFields.length > 0
              ? includeFields.includes(c.name)
              : c.kind === 'number'
          )
          .map(({ idx }) => idx);
        const newCol: TableColumn = { name: alias, kind: 'number' };
        const vals = table.rows.map((r) => reduceValuesList(targetIdxs.map((i) => r[i]), reducer));
        if (opt.replaceFields) {
          table = { columns: [newCol], rows: vals.map((v) => [v]) };
        } else {
          table = {
            columns: [...table.columns, newCol],
            rows: table.rows.map((r, i) => [...r, vals[i]]),
          };
        }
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
      if (opt.mode === 'reduceFields') {
        const includeTime = Boolean(opt.includeTimeField);
        const keptCols = table.columns
          .map((c, idx) => ({ c, idx }))
          .filter(({ c }) => includeTime || c.kind !== 'time');
        const reducer = reducers[0] || 'lastNotNull';
        const singleRow = keptCols.map(({ idx }) => reduceColumnValues(table.rows, idx, reducer));
        table = {
          columns: keptCols.map(({ c }) => c),
          rows: [singleRow],
        };
      } else {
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
      }
    } else if (id === 'sortBy' && Array.isArray(opt.sort) && opt.sort.length > 0) {
      const specs = opt.sort
        .map((s: any) => ({
          idx: table.columns.findIndex((c) => c.name === s?.field),
          desc: Boolean(s?.desc),
        }))
        .filter((s: { idx: number; desc: boolean }) => s.idx >= 0);
      if (specs.length > 0) {
        table = {
          ...table,
          rows: [...table.rows].sort((a, b) => {
            for (const { idx, desc } of specs) {
              const va = a[idx];
              const vb = b[idx];
              if (va == null && vb == null) continue;
              if (va == null) return 1;
              if (vb == null) return -1;
              const cmp = compareGrafanaCellValues(va, vb);
              if (cmp !== 0) return desc ? -cmp : cmp;
            }
            return 0;
          }),
        };
      }
    }
  }

  return { table, dynamicConfig, dataFrames };
}

function overrideMatchesColumn(matcher: any, col: TableColumn, currentDisplayName?: string): boolean {
  if (!matcher) return false;
  if (matcher.id === 'byName') {
    return matcher.options === col.name || (currentDisplayName !== undefined && matcher.options === currentDisplayName);
  }
  if (matcher.id === 'byRegexp') {
    const re = compileGrafanaPattern(matcher.options);
    return re ? re.test(col.name) || (currentDisplayName !== undefined && re.test(currentDisplayName)) : false;
  }
  if (matcher.id === 'byFrameRefID') {
    return Boolean(col.refId && col.refId === matcher.options);
  }
  if (matcher.id === 'byType') {
    return matcher.options === col.kind;
  }
  return false;
}

export function resolveFieldConfig(
  panel: any,
  col: TableColumn,
  vars: Record<string, string> = {},
  dynamicConfig?: DynamicPanelConfig,
  varTexts: Record<string, string> = {},
  isLight?: boolean
): ResolvedFieldConfig {
  const defs = panel.field_config?.defaults || {};
  const defDisplayName = defs.displayName ? interpolateVarString(defs.displayName, vars, varTexts) : undefined;
  const defColorMode = defs.color?.mode;
  const out: ResolvedFieldConfig = {
    displayName:
      defDisplayName && !defDisplayName.includes('__cell_') ? defDisplayName : undefined,
    unit: defs.unit ? interpolateVarString(defs.unit, vars, varTexts) : undefined,
    decimals: defs.decimals != null ? Number(defs.decimals) : undefined,
    color: defs.color?.fixedColor ? mapGrafanaColorName(defs.color.fixedColor, isLight) : undefined,
    colorMode: defColorMode,
    thresholds: dynamicConfig?.thresholds || defs.thresholds,
    min: dynamicConfig?.min ?? (defs.min != null ? Number(defs.min) : undefined),
    max: dynamicConfig?.max ?? (defs.max != null ? Number(defs.max) : undefined),
    noValue: defs.noValue || undefined,
    mappings: Array.isArray(defs.mappings) ? defs.mappings : undefined,
    hidden: Boolean(defs.custom?.hideFrom?.viz || defs.custom?.hidden),
    align: defs.custom?.align,
    minWidth: defs.custom?.minWidth != null ? Number(defs.custom.minWidth) : undefined,
    cellColorText: defs.custom?.cellOptions?.type === 'color-text',
    cellGaugeMode:
      defs.custom?.cellOptions?.type === 'gauge'
        ? defs.custom?.cellOptions?.mode || 'gradient'
        : undefined,
    axisPlacement: defs.custom?.axisPlacement,
    axisLabel: defs.custom?.axisLabel,
    axisSoftMin: defs.custom?.axisSoftMin != null ? Number(defs.custom.axisSoftMin) : undefined,
    axisSoftMax: defs.custom?.axisSoftMax != null ? Number(defs.custom.axisSoftMax) : undefined,
    axisCenteredZero: defs.custom?.axisCenteredZero != null ? Boolean(defs.custom.axisCenteredZero) : undefined,
    drawStyle: defs.custom?.drawStyle,
    xyShow: defs.custom?.show,
    pointSize:
      defs.custom?.pointSize?.fixed != null
        ? Number(defs.custom.pointSize.fixed)
        : defs.custom?.pointSize != null && typeof defs.custom.pointSize === 'number'
        ? Number(defs.custom.pointSize)
        : undefined,
    lineInterpolation: defs.custom?.lineInterpolation,
    fillBelowTo: defs.custom?.fillBelowTo,
    gradientMode: defs.custom?.gradientMode,
    spanNulls: defs.custom?.spanNulls,
    thresholdsStyleMode: defs.custom?.thresholdsStyle?.mode,
    fillOpacity: defs.custom?.fillOpacity != null ? Number(defs.custom.fillOpacity) : undefined,
    lineWidth: defs.custom?.lineWidth != null ? Number(defs.custom.lineWidth) : undefined,
    showPoints: defs.custom?.showPoints,
    lineStyle: defs.custom?.lineStyle?.fill || (typeof defs.custom?.lineStyle === 'string' ? defs.custom.lineStyle : undefined),
    links: Array.isArray(defs.links) ? defs.links : undefined,
  };

  for (const ov of panel.field_config?.overrides || []) {
    if (!overrideMatchesColumn(ov.matcher, col, out.displayName)) continue;
    for (const prop of ov.properties || []) {
      const val = prop.value;
      switch (prop.id) {
        case 'displayName':
          out.displayName = typeof val === 'string' ? interpolateVarString(val, vars, varTexts) : val;
          break;
        case 'unit':
          out.unit = typeof val === 'string' ? interpolateVarString(val, vars, varTexts) : val;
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
          if (val?.mode) out.colorMode = val.mode;
          if (val?.fixedColor) out.color = mapGrafanaColorName(val.fixedColor, isLight);
          break;
        case 'custom.hideFrom.viz':
        case 'custom.hidden':
          if (val === true) out.hidden = true;
          break;
        case 'custom.align':
          out.align = val;
          break;
        case 'custom.minWidth':
        case 'custom.width':
          out.minWidth = val != null ? Number(val) : out.minWidth;
          break;
        case 'custom.cellOptions':
          if (val?.type === 'color-text') out.cellColorText = true;
          if (val?.type === 'gauge') out.cellGaugeMode = val.mode || 'gradient';
          break;
        case 'custom.axisPlacement':
          out.axisPlacement = val;
          break;
        case 'custom.axisLabel':
          out.axisLabel = val;
          break;
        case 'custom.axisSoftMin':
          out.axisSoftMin = val != null ? Number(val) : undefined;
          break;
        case 'custom.axisSoftMax':
          out.axisSoftMax = val != null ? Number(val) : undefined;
          break;
        case 'custom.axisCenteredZero':
          out.axisCenteredZero = val != null ? Boolean(val) : undefined;
          break;
        case 'custom.drawStyle':
          out.drawStyle = val;
          break;
        case 'custom.show':
          out.xyShow = val;
          break;
        case 'custom.pointSize':
        case 'custom.pointSize.fixed':
          if (typeof val === 'number') out.pointSize = val;
          else if (val?.fixed != null) out.pointSize = Number(val.fixed);
          break;
        case 'custom.lineInterpolation':
          out.lineInterpolation = val;
          break;
        case 'custom.fillBelowTo':
          out.fillBelowTo = val;
          break;
        case 'custom.gradientMode':
          out.gradientMode = val;
          break;
        case 'custom.spanNulls':
          out.spanNulls = val;
          break;
        case 'custom.thresholdsStyle':
        case 'custom.thresholdsStyle.mode':
          out.thresholdsStyleMode = typeof val === 'string' ? val : val?.mode;
          break;
        case 'custom.fillOpacity':
          out.fillOpacity = val != null ? Number(val) : undefined;
          break;
        case 'custom.lineWidth':
          out.lineWidth = val != null ? Number(val) : undefined;
          break;
        case 'custom.showPoints':
          out.showPoints = val;
          break;
        case 'custom.lineStyle':
          out.lineStyle = val?.fill || (typeof val === 'string' ? val : undefined);
          break;
      }
    }
  }

  return out;
}

function interpolateVarString(s: string, vars: Record<string, string>, varTexts?: Record<string, string>): string {
  return s
    .replace(/\$\{([a-zA-Z0-9_]+)(?::([^}]+))?\}/g, (_, k, fmt) =>
      fmt === 'text' ? (varTexts?.[k] ?? vars[k] ?? `$${k}`) : (vars[k] ?? `$${k}`)
    )
    .replace(/\$([a-zA-Z0-9_]+)/g, (_, k) => vars[k] ?? `$${k}`);
}

export function applyValueMappings(
  val: any,
  mappings?: any[],
  isLight?: boolean
): { text: string; color?: string } | null {
  if (!mappings || !mappings.length) return null;
  const resolveResult = (res: any, fallbackText: string): { text: string; color?: string } => {
    const isTransparent = res?.color === 'transparent';
    const rawText = res?.text;
    return {
      text: isTransparent && rawText === '.' ? '' : (rawText ?? fallbackText),
      color: isTransparent ? 'transparent' : (res?.color ? mapGrafanaColorName(res.color, isLight) : undefined),
    };
  };
  for (const m of mappings) {
    if (m.type === 'special' && m.options) {
      const match = m.options.match;
      const isNull = val == null;
      const isNan = typeof val === 'number' && Number.isNaN(val);
      if (match === 'null' && (isNull || val === '')) {
        return resolveResult(m.options.result, '—');
      }
      if (match === 'nan' && isNan) {
        return resolveResult(m.options.result, 'NaN');
      }
      if (match === 'null+nan' && (isNull || isNan || val === '')) {
        return resolveResult(m.options.result, '—');
      }
      if (match === 'empty' && val === '') {
        return resolveResult(m.options.result, '');
      }
      if (match === 'true' && (val === true || val === 'true')) {
        return resolveResult(m.options.result, 'true');
      }
      if (match === 'false' && (val === false || val === 'false')) {
        return resolveResult(m.options.result, 'false');
      }
    } else if (m.type === 'value' && m.options && val != null) {
      const hit = m.options[String(val)];
      if (hit) {
        return resolveResult(hit, String(val));
      }
    } else if (m.type === 'range' && m.options && val != null && val !== '') {
      const num = typeof val === 'number' ? val : Number(val);
      if (!Number.isNaN(num)) {
        const from = m.options.from != null ? Number(m.options.from) : -Infinity;
        const to = m.options.to != null ? Number(m.options.to) : Infinity;
        if (num >= from && num <= to) {
          return resolveResult(m.options.result, String(val));
        }
      }
    } else if (m.type === 'regex' && m.options?.pattern && val != null) {
      const re = compileGrafanaPattern(String(m.options.pattern));
      if (re) {
        const str = String(val);
        if (re.test(str)) {
          const rawText = m.options.result?.text;
          const replaced = typeof rawText === 'string' ? str.replace(re, rawText) : str;
          return resolveResult({ ...m.options.result, text: replaced }, str);
        }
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
  mappings?: any[],
  lang?: 'en' | 'zh'
): string {
  const mapped = applyValueMappings(val, mappings);
  if (mapped) return mapped.text;

  if (val == null || val === '') return '—';

  if (unit === 'bool_on_off') {
    const b =
      val === true ||
      val === 'true' ||
      val === 'on' ||
      (typeof val === 'number' ? val !== 0 : Number(val) > 0);
    return lang === 'zh' ? (b ? '开' : '关') : b ? 'On' : 'Off';
  }

  if (typeof val === 'string') {
    if (unit === 'dateTimeAsLocal' && /^\d+$/.test(val)) {
      return new Date(Number(val)).toLocaleString();
    }
    if (unit?.startsWith('time:') && /^\d+$/.test(val)) {
      return fmtDatePattern(Number(val), unit.slice(5).trim());
    }
    const strUnitMatch =
      /^(-?\d{4,})(\.\d+)?(\s+(?:km|mi|kWh|MWh|Wh\/km|Wh\/mi|m|ft|km\/h|mph|kW|W|V|A))$/.exec(
        val.trim()
      );
    if (strUnitMatch) {
      return `${Number(strUnitMatch[1]).toLocaleString('en-US')}${strUnitMatch[2] || ''}${strUnitMatch[3]}`;
    }
    return val;
  }

  const num = Number(val);
  if (!Number.isFinite(num)) return typeof val === 'number' ? '—' : String(val);

  if (unit?.startsWith('time:')) {
    return fmtDatePattern(num, unit.slice(5).trim());
  }

  const dec = decimals ?? (Math.abs(num) >= 100 ? 0 : Math.abs(num) >= 10 ? 1 : 2);
  const fmtNum = (n: number, d: number) =>
    n.toLocaleString('en-US', { minimumFractionDigits: d, maximumFractionDigits: d });
  switch (unit) {
    case 'percent':
    case '%':
      return `${num.toFixed(decimals ?? 1)}%`;
    case 'percentunit':
      return `${(num * 100).toFixed(decimals ?? 1)}%`;
    case 'kwatth':
      return `${fmtNum(num, decimals ?? 2)} kWh`;
    case 'kwatt':
      return `${fmtNum(num, decimals ?? 1)} kW`;
    case 'watt':
      return `${fmtNum(num, decimals ?? 0)} W`;
    case 'volt':
      return `${fmtNum(num, decimals ?? 0)} V`;
    case 'amp':
      return `${fmtNum(num, decimals ?? 0)} A`;
    case 'Wh/km':
    case 'Wh/mi':
      return `${fmtNum(num, decimals ?? 0)} ${unit}`;
    case 'lengthkm':
    case 'km':
      return `${fmtNum(num, decimals ?? 1)} km`;
    case 'lengthmi':
    case 'mi':
      return `${fmtNum(num, decimals ?? 1)} mi`;
    case 'lengthm':
    case 'm': {
      // Grafana uses 'm' for minutes in stat panels & duration overrides, vs 'lengthm' for meters
      if (unit === 'lengthm') return `${fmtNum(num, decimals ?? 0)} m`;
      const sign = num < 0 ? '-' : '';
      const abs = Math.abs(num);
      if (abs > 0 && abs < 1) {
        const subSecs = Math.max(1, Math.round(abs * 60));
        return lang === 'zh' ? `${sign}${subSecs} 秒` : `${sign}${subSecs} s`;
      }
      const mins = Math.round(abs);
      if (lang === 'zh') {
        if (mins >= 60) return `${sign}${Math.floor(mins / 60)}时 ${mins % 60}分`;
        return `${sign}${mins} 分`;
      }
      if (mins >= 60) return `${sign}${Math.floor(mins / 60)}h ${mins % 60}m`;
      return `${sign}${mins} min`;
    }
    case 'lengthft':
    case 'feet':
      return `${fmtNum(num, decimals ?? 0)} ft`;
    case 'velocitykmh':
      return `${fmtNum(num, decimals ?? 0)} km/h`;
    case 'velocitymph':
      return `${fmtNum(num, decimals ?? 0)} mph`;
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
      return Math.abs(num) >= 1000 ? `${(num / 1000).toFixed(1)} s` : `${num.toFixed(0)} ms`;
    case 's':
    case 'dtdurations': {
      const rounded = Math.round(num);
      const sign = rounded < 0 ? '-' : '';
      const secs = Math.abs(rounded);
      const d = Math.floor(secs / 86400);
      const h = Math.floor((secs % 86400) / 3600);
      const m = Math.floor((secs % 3600) / 60);
      if (lang === 'zh') {
        if (d > 0) return `${sign}${d}天 ${h}时`;
        if (h > 0) return `${sign}${h}时 ${m}分`;
        if (secs < 60) return `${sign}${secs}秒`;
        return `${sign}${m}分`;
      }
      if (d > 0) return `${sign}${d}d ${h}h`;
      if (h > 0) return `${sign}${h}h ${m}m`;
      if (secs < 60) return `${sign}${secs}s`;
      return `${sign}${m}m`;
    }
    case 'clocks': {
      const rounded = Math.round(num);
      const sign = rounded < 0 ? '-' : '';
      const totalSec = Math.abs(rounded);
      const h = Math.floor(totalSec / 3600);
      const m = Math.floor((totalSec % 3600) / 60);
      const s = totalSec % 60;
      return `${sign}${pad2(h)}:${pad2(m)}:${pad2(s)}`;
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
    case 'short':
    case 'none':
    case 'string':
    default:
      return Number.isInteger(num) && decimals == null ? num.toLocaleString('en-US') : fmtNum(num, dec);
  }
}

function normalizeThresholdSteps(steps: any[]): any[] {
  let ordered = true;
  let prev = -Infinity;
  for (let i = 0; i < steps.length; i++) {
    const rawV = steps[i]?.value;
    const cur = rawV == null ? -Infinity : Number(rawV);
    if (cur < prev) {
      ordered = false;
      break;
    }
    prev = cur;
  }
  if (ordered) return steps;
  return [...steps].sort((a, b) => {
    const av = a?.value == null ? -Infinity : Number(a.value);
    const bv = b?.value == null ? -Infinity : Number(b.value);
    return av - bv;
  });
}

export function resolveSemanticThresholdColor(
  val: any,
  fieldConfigOrObj: any,
  isLight?: boolean
): string | undefined {
  const num = Number(val);
  if (val == null || Number.isNaN(num)) return undefined;
  const rawSteps = fieldConfigOrObj?.steps || fieldConfigOrObj?.defaults?.thresholds?.steps;
  if (!Array.isArray(rawSteps) || rawSteps.length <= 1) return undefined;
  const steps = normalizeThresholdSteps(rawSteps);
  let matchedRawColor: string | undefined;
  for (const st of steps) {
    if (st?.value == null || num >= Number(st.value)) {
      matchedRawColor = st?.color;
    }
  }
  if (!matchedRawColor || /^(text|white|(?:(?:super|semi|dark|light)-)*blue)$/i.test(String(matchedRawColor))) {
    return undefined;
  }
  return mapGrafanaColorName(matchedRawColor, isLight);
}

export function resolveGrafanaThresholdColor(
  val: any,
  fieldConfigOrObj: any,
  isLight?: boolean
): string | undefined {
  const num = Number(val);
  if (val == null || Number.isNaN(num)) return undefined;
  const rawSteps = fieldConfigOrObj?.steps || fieldConfigOrObj?.defaults?.thresholds?.steps;
  if (!Array.isArray(rawSteps) || rawSteps.length === 0) return undefined;
  const steps = normalizeThresholdSteps(rawSteps);
  let picked: string | undefined;
  for (const st of steps) {
    if (st?.value == null || num >= Number(st.value)) {
      picked = mapGrafanaColorName(st?.color, isLight);
    }
  }
  return picked;
}

export function mapGrafanaColorName(name?: string, explicitIsLight?: boolean): string | undefined {
  if (!name || name === 'transparent') return undefined;
  const isLight =
    explicitIsLight ??
    (typeof document !== 'undefined' &&
      document.documentElement.getAttribute('data-theme') === 'light');

  switch (name) {
    case 'text':
    case '#c7d0d9':
    case '#d8d9da':
    case '#ccccdc':
      return isLight ? '#1e293b' : '#e2e8f0';
    case 'green':
    case 'semi-dark-green':
    case 'light-green':
    case 'dark-green':
      return isLight ? '#0d9488' : '#34d399';
    case 'super-light-green':
      return isLight ? '#10b981' : '#6ee7b7';
    case 'red':
    case 'semi-dark-red':
    case 'light-red':
    case 'dark-red':
      return isLight ? '#dc2626' : '#f87171';
    case 'super-light-red':
      return isLight ? '#e11d48' : '#fca5a5';
    case 'yellow':
    case 'semi-dark-yellow':
    case 'light-yellow':
      return isLight ? '#ca8a04' : '#eab308';
    case 'orange':
    case 'semi-dark-orange':
    case 'light-orange':
    case 'super-light-orange':
      return isLight ? '#d97706' : '#f59e0b';
    case 'blue':
    case 'semi-dark-blue':
    case 'light-blue':
    case 'dark-blue':
    case 'super-light-blue':
      return isLight ? '#2563eb' : '#60a5fa';
    case 'purple':
    case 'light-purple':
    case 'semi-dark-purple':
    case 'dark-purple':
    case 'super-light-purple':
      return isLight ? '#6366f1' : '#818cf8';
    default:
      return name;
  }
}
