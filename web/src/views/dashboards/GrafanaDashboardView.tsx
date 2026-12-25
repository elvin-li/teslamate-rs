import { useCallback, useEffect, useMemo, useRef, useState } from 'preact/hooks';
import {
  api,
  apiUrl,
  GlobalSettings,
  grafanaApi,
  GrafanaQueryResponse,
  isAbortError,
  NormalizedDashboard,
  NormalizedPanel,
  PanelQueryResult,
  TimeRangeQuery,
} from '../../lib/api';
import {
  applyGrafanaTransformations,
  reduceColumnValues,
  resolveFieldConfig,
} from '../../lib/grafanaTransforms';
import { Lang, t, translateGrafanaLabel, translateGrafanaOption } from '../../lib/i18n';
import { mapTimeFromToPresetKey } from '../../lib/timeRangePrefs';
import { GrafanaPanelRenderer } from '../../components/GrafanaPanelRenderer';
import { preloadEChart } from '../../components/LazyEChart';
import {
  MobileSpan,
  PrecomputedPanelTransform,
  resolvePanelFrames,
  selectTargetColumns,
} from '../../components/grafana/utils';

const EMPTY_VAR_TEXTS: Record<string, string> = {};

function stripCarId(obj?: Record<string, string>): Record<string, string> {
  if (!obj) return {};
  const out: Record<string, string> = {};
  for (const [k, v] of Object.entries(obj)) {
    if (k !== 'car_id' && v != null) out[k] = v;
  }
  return out;
}

function stableVarsKey(obj: Record<string, string>): string {
  const keys = Object.keys(obj).sort();
  const ordered: Record<string, string> = {};
  for (const k of keys) ordered[k] = obj[k];
  return JSON.stringify(ordered);
}

interface Props {
  uid: string;
  carId: number;
  carName: string;
  settings: GlobalSettings;
  timeRange: TimeRangeQuery;
  initialVars?: Record<string, string>;
  lang: Lang;
  onDashLoaded?: (defaultTimeFrom: string) => void;
  onOpenDrive: (id: number) => void;
  onOpenCharge: (id: number) => void;
  onOpenDashboard: (
    uid: string,
    opts?: { vars?: Record<string, string>; timeRange?: TimeRangeQuery }
  ) => void;
  onOpenGeofenceLink?: (href: string) => void;
}

function parseLocalBoundDate(raw: string, endOfDay: boolean): Date | null {
  const s = raw.trim();
  if (!s) return null;
  if (/^\d{10,13}$/.test(s)) {
    const n = Number(s);
    const d = new Date(s.length <= 10 ? n * 1000 : n);
    return Number.isFinite(d.getTime()) ? d : null;
  }
  const dateOnly = /^(\d{4})-(\d{2})-(\d{2})$/.exec(s);
  if (dateOnly) {
    const d = new Date(
      Number(dateOnly[1]),
      Number(dateOnly[2]) - 1,
      Number(dateOnly[3]),
      endOfDay ? 23 : 0,
      endOfDay ? 59 : 0,
      endOfDay ? 59 : 0,
      endOfDay ? 999 : 0
    );
    return Number.isFinite(d.getTime()) ? d : null;
  }
  const naiveDt = /^(\d{4})-(\d{2})-(\d{2})[T ](\d{2}):(\d{2})(?::(\d{2}))?$/.exec(s);
  if (naiveDt) {
    const hasSec = naiveDt[6] != null;
    const d = new Date(
      Number(naiveDt[1]),
      Number(naiveDt[2]) - 1,
      Number(naiveDt[3]),
      Number(naiveDt[4]),
      Number(naiveDt[5]),
      hasSec ? Number(naiveDt[6]) : endOfDay ? 59 : 0,
      !hasSec && endOfDay ? 999 : 0
    );
    return Number.isFinite(d.getTime()) ? d : null;
  }
  const dt = new Date(s);
  return Number.isFinite(dt.getTime()) ? dt : null;
}

function parseRangeBoundMs(raw: string, endOfDay: boolean): number | undefined {
  const dt = parseLocalBoundDate(raw, endOfDay);
  return dt ? dt.getTime() : undefined;
}

function resolveRangeMs(tr: TimeRangeQuery, defaultFrom: string): { from_ms?: number; to_ms?: number } {
  const now = Date.now();
  if (tr.from || tr.to) {
    const fMs = tr.from ? parseRangeBoundMs(tr.from, false) : undefined;
    const tMs = tr.to ? parseRangeBoundMs(tr.to, true) : now;
    return {
      from_ms: fMs,
      to_ms: tMs ?? now,
    };
  }
  const r = (tr.range || defaultFrom.replace(/^now-/, '')).trim();
  if (r === 'all') {
    return { from_ms: Date.UTC(2012, 0, 1), to_ms: now };
  }
  const m = /^(\d+)([smhdwMy])$/.exec(r);
  if (m) {
    const n = Number(m[1]);
    const u = m[2];
    const mult =
      u === 's'
        ? 1000
        : u === 'm'
        ? 60_000
        : u === 'h'
        ? 3600_000
        : u === 'd'
        ? 86400_000
        : u === 'w'
        ? 7 * 86400_000
        : u === 'M'
        ? 30 * 86400_000
        : 365 * 86400_000;
    return { from_ms: now - n * mult, to_ms: now };
  }
  return {};
}

function fmtUtcIsoBound(raw: string | undefined, endOfDay: boolean): string | undefined {
  if (!raw) return undefined;
  const trimmed = raw.trim();
  if (!trimmed) return undefined;
  const d = parseLocalBoundDate(trimmed, endOfDay);
  return d ? d.toISOString() : trimmed;
}

function fmtLocalPickerDate(raw?: string | null): string {
  if (!raw) return '';
  const trimmed = raw.trim();
  const normalized =
    trimmed.length >= 10 && !trimmed.endsWith('Z') && !/[+-]\d\d:?\d\d$/.test(trimmed)
      ? `${trimmed.replace(' ', 'T')}Z`
      : trimmed;
  const d = new Date(normalized);
  if (Number.isNaN(d.getTime())) return trimmed.slice(0, 16).replace('T', ' ');
  const yyyy = d.getFullYear();
  const mm = String(d.getMonth() + 1).padStart(2, '0');
  const dd = String(d.getDate()).padStart(2, '0');
  const hh = String(d.getHours()).padStart(2, '0');
  const mi = String(d.getMinutes()).padStart(2, '0');
  return `${yyyy}-${mm}-${dd} ${hh}:${mi}`;
}

interface PositionedPanel {
  panel: NormalizedPanel;
  gridStyle: Record<string, string>;
  heightPx: number;
}

interface VisualSection {
  key: string;
  rowPanel?: NormalizedPanel;
  collapsed: boolean;
  hideHeader: boolean;
  panels: PositionedPanel[];
}

function computeNormalizedPositions(panels: NormalizedPanel[]): PositionedPanel[] {
  if (!panels.length) return [];
  const raw = panels.map((p) => {
    const x = Math.max(0, Math.min(23, p.grid_pos?.x ?? 0));
    const w = Math.min(24 - x, Math.max(1, p.grid_pos?.w ?? 12));
    const y = Math.max(0, p.grid_pos?.y ?? 0);
    const h = Math.max(2, p.grid_pos?.h ?? 6);
    return { p, x, w, y, h };
  });

  const CHART_TYPES = new Set(['timeseries', 'xychart', 'barchart', 'candlestick', 'heatmap']);
  const normalized = raw.map((r) => {
    if (CHART_TYPES.has(r.p.panel_type) && r.w >= 18 && r.h > 13) {
      const hasSideSibling = raw.some(
        (other) => other !== r && other.y < r.y + r.h && other.y + other.h > r.y
      );
      if (!hasSideSibling) {
        return { ...r, h: 12 };
      }
    }
    return r;
  });

  const bounds = Array.from(new Set(normalized.flatMap((r) => [r.y, r.y + r.h]))).sort((a, b) => a - b);
  const yMap = new Map<number, number>();
  let cur = 0;
  yMap.set(bounds[0], 0);
  for (let i = 0; i < bounds.length - 1; i++) {
    const a = bounds[i];
    const b = bounds[i + 1];
    const occupied = normalized.some((r) => r.y < b && r.y + r.h > a);
    cur += occupied ? b - a : 0;
    yMap.set(b, cur);
  }

  return normalized.map((r) => {
    const startRow = (yMap.get(r.y) ?? 0) + 1;
    const endRow = (yMap.get(r.y + r.h) ?? startRow + r.h) + 1;
    const span = Math.max(2, endRow - startRow);
    const heightPx = span * 22 + Math.max(0, span - 1) * 8;
    return {
      panel: r.p,
      gridStyle: {
        '--gf-col': `${r.x + 1} / span ${r.w}`,
        '--gf-row': `${startRow} / span ${span}`,
      } as Record<string, string>,
      heightPx,
    };
  });
}

type MobileTier = 'full' | 'half' | 'third-eligible';

function classifyMobilePanel(
  panel: NormalizedPanel,
  allResults: Record<string, PanelQueryResult> | undefined,
  precomputedMap: Map<number, PrecomputedPanelTransform>,
  vars: Record<string, string>,
  varTexts: Record<string, string>
): { tier: MobileTier; hasSpark: boolean } {
  const w = panel.grid_pos?.w ?? 12;
  const h = panel.grid_pos?.h ?? 6;
  if (panel.panel_type === 'gauge') {
    return { tier: w <= 4 ? 'third-eligible' : 'half', hasSpark: false };
  }
  if (panel.panel_type === 'bargauge') {
    const disp = String(panel.field_config?.defaults?.displayName || '');
    const pre = precomputedMap.get(panel.id);
    if (pre && (pre.table.columns.length > 0 || pre.dataFrames.length > 0)) {
      const { table } = pre;
      const hasLabelRows = table.columns.some((c) => c.kind === 'string') && table.rows.length > 1;
      const numCols = table.columns.filter((c) => c.kind === 'number').length;
      return { tier: !hasLabelRows && numCols <= 1 && h <= 3 ? 'half' : 'full', hasSpark: false };
    }
    const multiHint =
      h > 3 ||
      disp.includes('__cell') ||
      (panel.transformations || []).some(
        (tr: any) => tr?.id === 'filterFieldsByName' && tr?.options?.include?.pattern
      );
    return { tier: multiHint ? 'full' : 'half', hasSpark: false };
  }
  if (panel.panel_type !== 'stat') {
    return { tier: 'full', hasSpark: false };
  }

  const unit = String(panel.field_config?.defaults?.unit || '');
  const ori = panel.options?.orientation || 'auto';
  const gm = panel.options?.graphMode || 'none';
  const pre = precomputedMap.get(panel.id);
  const res = allResults?.[String(panel.id)];
  const frames = resolvePanelFrames(res, allResults);

  if (frames.length > 0 && pre) {
    const { table, dynamicConfig } = pre;
    const colConfigs = table.columns.map((c) => resolveFieldConfig(panel, c, vars, dynamicConfig, varTexts));
    const colIndices = selectTargetColumns(table.columns, colConfigs, panel.options?.reduceOptions?.fields).filter(
      (idx) => {
        const col = table.columns[idx];
        const fc = colConfigs[idx];
        return (
          col?.kind !== 'time' ||
          table.columns.length === 1 ||
          fc?.unit === 'dateTimeAsLocal' ||
          Boolean(fc?.unit && fc.unit.startsWith('time:'))
        );
      }
    );
    const timeIdx = table.columns.findIndex((c) => c.kind === 'time');
    const hasSpark = gm === 'area' && timeIdx >= 0 && table.rows.length > 1;
    const itemCount = colIndices.length;
    const useHoriz = itemCount >= 2 && (ori === 'horizontal' || (w >= 5 && h >= 5)) && !hasSpark;
    let wideSingle = unit === 'dateTimeAsLocal' || unit.startsWith('time:');
    if (!wideSingle && itemCount === 1) {
      const idx = colIndices[0];
      const fc = colConfigs[idx];
      const colUnit = fc?.unit || unit;
      if (colUnit === 'dateTimeAsLocal' || colUnit.startsWith('time:') || table.columns[idx]?.kind === 'time') {
        wideSingle = true;
      }
      const calc = panel.options?.reduceOptions?.calcs?.[0] || 'lastNotNull';
      const rawVal = reduceColumnValues(table.rows, idx, calc);
      if (typeof rawVal === 'string' && rawVal.trim().length > 14) wideSingle = true;
    }
    if (itemCount >= 3 || useHoriz || wideSingle) return { tier: 'full', hasSpark: false };
    return { tier: 'half', hasSpark };
  }

  const targets = panel.targets || [];
  const trfs = panel.transformations || [];
  const trfIds = new Set(trfs.map((x: any) => x?.id));
  const filterNames: string[] | undefined = trfs.find((x: any) => x?.id === 'filterFieldsByName')
    ?.options?.include?.names;
  const roFields = String(panel.options?.reduceOptions?.fields || '');
  let estItems = 1;
  if (filterNames?.length) {
    estItems =
      filterNames.length === 2 &&
      filterNames.includes('distance_km') &&
      filterNames.includes('distance_mi')
        ? 1
        : filterNames.length;
  } else if (targets.length >= 2 && !trfIds.has('joinByField')) {
    estItems = targets.length;
  } else if (/outside|inside/i.test(roFields)) {
    estItems = 4;
  }
  const useHoriz = estItems >= 2 && (ori === 'horizontal' || (w >= 5 && h >= 5));
  const hasSpark =
    gm === 'area' && targets.some((t) => /\bas\s+time\b|\$__timeGroupAlias/i.test(t.raw_sql || ''));
  const wideStatic =
    unit === 'dateTimeAsLocal' ||
    unit.startsWith('time:') ||
    panel.title === 'Odometer (From - To)' ||
    (!panel.title && w >= 6 && h >= 4 && targets.some((t) => /CONCAT_WS/i.test(t.raw_sql || ''))) ||
    targets.some((t) => /pg_stat_statements_info_last_reset/i.test(t.raw_sql || ''));
  if (estItems >= 3 || useHoriz || wideStatic) return { tier: 'full', hasSpark: false };
  return { tier: 'half', hasSpark };
}

function packMobileSpans(
  panels: NormalizedPanel[],
  allResults: Record<string, PanelQueryResult> | undefined,
  precomputedMap: Map<number, PrecomputedPanelTransform>,
  vars: Record<string, string>,
  varTexts: Record<string, string>
): Map<number, MobileSpan> {
  const out = new Map<number, MobileSpan>();
  const cls = panels.map((p) => ({
    p,
    ...classifyMobilePanel(p, allResults, precomputedMap, vars, varTexts),
  }));

  let i = 0;
  while (i < cls.length) {
    if (cls[i].tier === 'full') {
      out.set(cls[i].p.id, 'full');
      i++;
      continue;
    }
    const runSpark = cls[i].hasSpark;
    let j = i + 1;
    while (j < cls.length && cls[j].tier !== 'full' && cls[j].hasSpark === runSpark) {
      j++;
    }
    const len = j - i;
    const allThirdEligible = cls.slice(i, j).every((x) => x.tier === 'third-eligible');
    if (allThirdEligible && len % 3 === 0) {
      for (let k = i; k < j; k++) out.set(cls[k].p.id, 'third');
    } else if (len === 1) {
      out.set(cls[i].p.id, 'full');
    } else if (len % 2 === 0) {
      for (let k = i; k < j; k++) out.set(cls[k].p.id, 'half');
    } else {
      for (let k = i; k < j; k++) out.set(cls[k].p.id, 'half');
      const w0 = cls[i].p.grid_pos?.w ?? 12;
      const w1 = cls[i + 1].p.grid_pos?.w ?? 12;
      const heroIdx = runSpark || w0 > w1 ? i : j - 1;
      out.set(cls[heroIdx].p.id, 'full');
    }
    i = j;
  }
  return out;
}

export function GrafanaDashboardView({
  uid,
  carId,
  carName,
  settings,
  timeRange,
  initialVars,
  lang,
  onDashLoaded,
  onOpenDrive,
  onOpenCharge,
  onOpenDashboard,
  onOpenGeofenceLink,
}: Props) {
  const [dash, setDash] = useState<NormalizedDashboard | null>(null);
  const [vars, setVars] = useState<Record<string, string>>(() => stripCarId(initialVars));
  const [draftVars, setDraftVars] = useState<Record<string, string>>({});
  const [qState, setQState] = useState<{ key: string; res: GrafanaQueryResponse; clientMs: number } | null>(null);
  const [collapsedRows, setCollapsedRows] = useState<Record<number, boolean>>({});
  const [loading, setLoading] = useState(true);
  const [querying, setQuerying] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const [queryNonce, setQueryNonce] = useState(0);
  const isDriveDetail = uid === 'zm7wN6Zgz';
  const isChargeDetail = uid === 'BHhxFeZRz';
  const isDetailDash = isDriveDetail || isChargeDetail;
  const curDetailKey = isDetailDash
    ? `${uid}|${dash?.uid ?? ''}|${dash?.time_from ?? ''}|${carId}|${timeRange.range ?? ''}|${timeRange.from ?? ''}|${timeRange.to ?? ''}|${timeRange.nonce ?? ''}|${settings.unit_of_length}`
    : '';
  const [detailOptions, setDetailOptions] = useState<{ id: string; label: string }[]>([]);
  const [detailLoading, setDetailLoading] = useState(false);
  const [detailErr, setDetailErr] = useState<string | null>(null);
  const [detailNonce, setDetailNonce] = useState(0);
  const [loadedDetailKey, setLoadedDetailKey] = useState<string>('');
  const lastSingleDriveIdRef = useRef<string>('');
  const initialVarsRef = useRef(initialVars);
  initialVarsRef.current = initialVars;
  const handleRetryQuery = useCallback(() => setQueryNonce((n) => n + 1), []);
  const detailLoaded = !isDetailDash || loadedDetailKey === curDetailKey;

  useEffect(() => {
    preloadEChart();
  }, []);

  useEffect(() => {
    if (isDriveDetail && vars.drive_id && vars.drive_id !== 'all') {
      lastSingleDriveIdRef.current = vars.drive_id;
    }
  }, [isDriveDetail, vars.drive_id]);

  useEffect(() => {
    const ac = new AbortController();
    setLoading(true);
    setErr(null);
    setQState(null);
    setDraftVars({});
    setDetailOptions([]);
    setDetailErr(null);
    setLoadedDetailKey('');
    grafanaApi
      .get(uid, ac.signal)
      .then((d) => {
        if (ac.signal.aborted) return;
        setDash(d);
        const effDefaultFrom = isDetailDash ? 'now-30d' : d.time_from;
        onDashLoaded?.(effDefaultFrom);
        const initCollapsed: Record<number, boolean> = {};
        const initVars: Record<string, string> = {};
        for (const p of d.panels) {
          if (p.panel_type === 'row') {
            initCollapsed[p.id] = p.collapsed;
          }
        }
        for (const tv of d.templating) {
          if (tv.hide !== 2 && tv.name !== 'car_id' && tv.current != null) {
            initVars[tv.name] = tv.current;
          }
        }
        const curInit = initialVarsRef.current;
        if (curInit) {
          for (const [k, v] of Object.entries(curInit)) {
            if (k !== 'car_id' && v != null && v !== '') initVars[k] = v;
          }
        }
        setCollapsedRows(initCollapsed);
        setVars(initVars);
      })
      .catch((e) => {
        if (ac.signal.aborted || isAbortError(e)) return;
        setErr(String(e));
      })
      .finally(() => {
        if (!ac.signal.aborted) setLoading(false);
      });
    return () => {
      ac.abort();
    };
  }, [uid]);

  const initialVarsKey = useMemo(() => stableVarsKey(stripCarId(initialVars)), [initialVars]);
  const prevInitialVarsKeyRef = useRef(initialVarsKey);

  useEffect(() => {
    if (prevInitialVarsKeyRef.current === initialVarsKey) return;
    prevInitialVarsKeyRef.current = initialVarsKey;
    const curInit = initialVarsRef.current;
    if (!curInit) return;
    const cleaned = stripCarId(curInit);
    setVars((prev) => ({ ...prev, ...cleaned }));
  }, [initialVarsKey]);

  useEffect(() => {
    if (!isDetailDash) {
      setDetailOptions([]);
      setDetailErr(null);
      setLoadedDetailKey('');
      return;
    }
    if (!dash || dash.uid !== uid) {
      return;
    }
    const ac = new AbortController();
    const reqKey = curDetailKey;
    setDetailLoading(true);
    setDetailErr(null);
    const varKey = isDriveDetail ? 'drive_id' : 'charging_process_id';
    const defaultRange = isDetailDash
      ? '30d'
      : (dash.time_from || '').replace(/^now-/, '').trim() || '30d';
    const rangeArg = timeRange.from || timeRange.to ? undefined : (timeRange.range || defaultRange);
    const fromArg = fmtUtcIsoBound(timeRange.from, false);
    const toArg = fmtUtcIsoBound(timeRange.to, true);

    const loader = isDriveDetail
      ? api
          .drivesPicker(
            carId,
            {
              from: fromArg,
              to: toArg,
              range: rangeArg,
            },
            ac.signal
          )
          .then((rows) =>
            rows.map((d) => {
              const dt = fmtLocalPickerDate(d.start_date);
              const distNum = d.distance != null ? Number(d.distance) : NaN;
              const dist = Number.isFinite(distNum)
                ? `${distNum.toFixed(1)} ${settings.unit_of_length}`
                : '—';
              const route =
                d.start_address || d.end_address
                  ? ` · ${(d.start_address || '').slice(0, 14)} → ${(d.end_address || '').slice(0, 14)}`
                  : '';
              return { id: String(d.drive_id), label: `#${d.drive_id} · ${dt} · ${dist}${route}` };
            })
          )
      : api
          .charges(carId, fromArg, toArg, rangeArg, ac.signal)
          .then((res) =>
            (res.items || []).map((c) => {
              const dt = fmtLocalPickerDate(c.start_date);
              const kwhNum = c.charge_energy_added != null ? Number(c.charge_energy_added) : NaN;
              const kwh = Number.isFinite(kwhNum) ? `+${kwhNum.toFixed(1)} kWh` : '—';
              const loc = c.location ? ` · ${c.location.slice(0, 18)}` : '';
              return { id: String(c.id), label: `#${c.id} · ${dt} · ${kwh}${loc}` };
            })
          );

    loader
      .then((items) => {
        if (ac.signal.aborted) return;
        setDetailErr(null);
        setDetailOptions(items);
        setVars((prev) => {
          const next = { ...prev };
          const wanted = next[varKey] || initialVarsRef.current?.[varKey];
          if (isDriveDetail && wanted === 'all') {
            next[varKey] = 'all';
          } else if (items.length > 0) {
            if (!wanted || !items.some((it) => it.id === wanted)) {
              next[varKey] = items[0].id;
            } else {
              next[varKey] = wanted;
            }
          } else {
            delete next[varKey];
          }
          return next;
        });
        setLoadedDetailKey(reqKey);
      })
      .catch((e) => {
        if (ac.signal.aborted || isAbortError(e)) return;
        setDetailOptions([]);
        setDetailErr(e?.message || String(e));
        setLoadedDetailKey(reqKey);
      })
      .finally(() => {
        if (!ac.signal.aborted) setDetailLoading(false);
      });

    return () => {
      ac.abort();
    };
  }, [uid, dash?.uid, dash?.time_from, carId, timeRange.range, timeRange.from, timeRange.to, timeRange.nonce, settings.unit_of_length, curDetailKey, detailNonce]);

  const currentRangeMs = useMemo(
    () => (dash ? resolveRangeMs(timeRange, isDetailDash ? 'now-30d' : dash.time_from) : {}),
    [dash, isDetailDash, timeRange.range, timeRange.from, timeRange.to, timeRange.nonce]
  );

  const varsKey = useMemo(() => stableVarsKey(vars), [vars]);
  const mergedVars = useMemo(() => {
    const out: Record<string, string> = { ...vars, car_id: String(carId) };
    if (isDetailDash) {
      const varKey = isDriveDetail ? 'drive_id' : 'charging_process_id';
      if (!out[varKey] && detailOptions[0]) {
        out[varKey] = detailOptions[0].id;
      }
    }
    return out;
  }, [varsKey, carId, isDetailDash, isDriveDetail, detailOptions]);
  const mergedVarsKey = useMemo(() => stableVarsKey(mergedVars), [mergedVars]);
  const queryKey = `${uid}|${carId}|${currentRangeMs.from_ms ?? ''}|${currentRangeMs.to_ms ?? ''}|${mergedVarsKey}`;

  useEffect(() => {
    if (!dash || dash.uid !== uid) return;
    if (isDetailDash && (loadedDetailKey !== curDetailKey || Boolean(detailErr) || detailOptions.length === 0)) {
      setQuerying(false);
      return;
    }
    const ac = new AbortController();
    const { from_ms, to_ms } = currentRangeMs;
    const reqQueryKey = queryKey;
    const t0 = performance.now();
    setQuerying(true);
    setErr(null);
    grafanaApi
      .query(uid, { from_ms, to_ms, vars: mergedVars }, ac.signal)
      .then((r) => {
        if (ac.signal.aborted) return;
        setErr(null);
        setQState({
          key: reqQueryKey,
          res: r,
          clientMs: Math.max(0, Math.round(performance.now() - t0)),
        });
      })
      .catch((e) => {
        if (ac.signal.aborted || isAbortError(e)) return;
        setErr(e?.message || String(e));
      })
      .finally(() => {
        if (!ac.signal.aborted) setQuerying(false);
      });
    return () => {
      ac.abort();
    };
  }, [
    dash,
    uid,
    carId,
    currentRangeMs.from_ms,
    currentRangeMs.to_ms,
    loadedDetailKey,
    curDetailKey,
    detailOptions.length,
    detailErr,
    mergedVarsKey,
    queryNonce,
  ]);

  const activeQState = qState && qState.key === queryKey ? qState : null;
  const activeQres = activeQState?.res ?? null;

  const sections = useMemo<VisualSection[]>(() => {
    if (!dash) return [];
    const out: {
      key: string;
      rowPanel?: NormalizedPanel;
      collapsed: boolean;
      hideHeader: boolean;
      rawPanels: NormalizedPanel[];
    }[] = [];

    let curSection: (typeof out)[number] = {
      key: 'sec-top',
      collapsed: false,
      hideHeader: true,
      rawPanels: [],
    };
    let currentRowCollapsed = false;

    for (const p of dash.panels) {
      if (p.panel_type === 'row') {
        if (curSection.rawPanels.length > 0 || !curSection.hideHeader) {
          out.push(curSection);
        }
        const isCollapsed = collapsedRows[p.id] ?? p.collapsed;
        currentRowCollapsed = isCollapsed;
        const rawRow = (p.title || '').trim();
        const hideHeader = !isCollapsed && (rawRow === '' || rawRow === '$car_id' || rawRow === '${car_id}');
        curSection = {
          key: `row-${p.id}`,
          rowPanel: p,
          collapsed: isCollapsed,
          hideHeader,
          rawPanels: [],
        };
      } else {
        const hiddenByParent =
          p.parent_row_id != null && (collapsedRows[p.parent_row_id] ?? currentRowCollapsed);
        if (!hiddenByParent) {
          curSection.rawPanels.push(p);
        }
      }
    }
    if (curSection.rawPanels.length > 0 || !curSection.hideHeader) {
      out.push(curSection);
    }

    return out.map((s) => ({
      key: s.key,
      rowPanel: s.rowPanel,
      collapsed: s.collapsed,
      hideHeader: s.hideHeader,
      panels: s.collapsed ? [] : computeNormalizedPositions(s.rawPanels),
    }));
  }, [dash, collapsedRows]);

  const precomputedByPanelId = useMemo(() => {
    const map = new Map<number, PrecomputedPanelTransform>();
    const panelResults = activeQres?.panels;
    if (!panelResults) return map;
    const activeVars = activeQres?.resolved_vars || mergedVars;
    const activeVarTexts = activeQres?.resolved_var_texts || EMPTY_VAR_TEXTS;
    for (const sec of sections) {
      if (sec.collapsed || !sec.panels.length) continue;
      for (const { panel } of sec.panels) {
        if (panel.panel_type === 'text' || panel.panel_type === 'dashlist') continue;
        const res = panelResults[String(panel.id)];
        const rawFrames = resolvePanelFrames(res, panelResults);
        if (!rawFrames.length) continue;
        const okFrames = rawFrames.filter((f) => !f.error);
        map.set(
          panel.id,
          applyGrafanaTransformations(okFrames, panel.transformations, activeVars, activeVarTexts)
        );
      }
    }
    return map;
  }, [sections, activeQres?.panels, activeQres?.resolved_vars, activeQres?.resolved_var_texts, mergedVars]);

  const mobSpanById = useMemo(() => {
    const m = new Map<number, MobileSpan>();
    const activeVars = activeQres?.resolved_vars || mergedVars;
    const activeVarTexts = activeQres?.resolved_var_texts || EMPTY_VAR_TEXTS;
    for (const sec of sections) {
      if (sec.collapsed || !sec.panels.length) continue;
      const packed = packMobileSpans(
        sec.panels.map((x) => x.panel),
        activeQres?.panels,
        precomputedByPanelId,
        activeVars,
        activeVarTexts
      );
      packed.forEach((v, k) => m.set(k, v));
    }
    return m;
  }, [sections, activeQres?.panels, precomputedByPanelId, activeQres?.resolved_vars, activeQres?.resolved_var_texts, mergedVars]);

  const isCsvDash = uid === 'Y8upc6ZRk' || uid === 'TSmNYvRRk';
  const { csvHref, csvRangeLabel } = useMemo(() => {
    if (!isCsvDash || carId == null) return { csvHref: null, csvRangeLabel: '' };
    const sp = new URLSearchParams({ car_id: String(carId) });
    const utcFrom = fmtUtcIsoBound(timeRange.from, false);
    const utcTo = fmtUtcIsoBound(timeRange.to, true);
    let label = '';
    if (utcFrom || utcTo) {
      if (utcFrom) sp.set('from', utcFrom);
      if (utcTo) sp.set('to', utcTo);
      label = `${timeRange.from || '...'} ~ ${timeRange.to || '...'}`;
    } else if (currentRangeMs.from_ms != null && currentRangeMs.to_ms != null) {
      sp.set('from', new Date(currentRangeMs.from_ms).toISOString());
      sp.set('to', new Date(currentRangeMs.to_ms).toISOString());
      const rawKey =
        timeRange.range ||
        (dash?.time_from || '').replace(/^now-/, '').trim() ||
        '12h';
      const presetKey = mapTimeFromToPresetKey(rawKey);
      label = presetKey ? t(lang, `range.${presetKey}`) : rawKey;
    } else {
      const r =
        timeRange.range ||
        (dash?.time_from || '').replace(/^now-/, '').trim() ||
        '12h';
      sp.set('range', r);
      const presetKey = mapTimeFromToPresetKey(r);
      label = presetKey ? t(lang, `range.${presetKey}`) : r;
    }

    const activeVars = activeQres?.resolved_vars || mergedVars;
    const tvByName = new Map((dash?.templating || []).map((tv) => [tv.name, tv]));
    const parseTokens = (name: string): string[] => {
      const raw = (activeVars[name] ?? '').trim();
      if (!raw || raw === '$__all') return [];
      const tv = tvByName.get(name);
      if (tv?.include_all) {
        if (raw === tv.all_value) return [];
        const joinedAll = tv.options.map((o) => o.value).join(',');
        if (joinedAll && raw === joinedAll) return [];
      }
      return raw
        .split(',')
        .map((s) => s.trim().replace(/^['"]|['"]$/g, ''))
        .filter((s) => s && s !== '$__all' && s.toLowerCase() !== 'all' && s.toLowerCase() !== 'none');
    };

    const gfIds = parseTokens('geofence').filter((v) => /^\d+$/.test(v) && Number(v) > 0);
    if (gfIds.length > 0) sp.set('geofence_ids', gfIds.join(','));
    const loc = (activeVars.location ?? '').trim();
    if (loc) sp.set('q', loc);

    if (uid === 'Y8upc6ZRk') {
      const minDist = Number((activeVars.min_dist ?? '').trim());
      if (Number.isFinite(minDist) && minDist > 0) sp.set('min_dist', String(minDist));
      const minSpd = Number((activeVars.min_speed ?? '').trim());
      if (Number.isFinite(minSpd) && minSpd > 0) sp.set('min_speed', String(minSpd));
      const eff = (activeVars.efficiency ?? '').trim();
      if (eff === 'slope-adjusted' || eff === 'by distance') sp.set('efficiency', eff);
    } else {
      const ct = parseTokens('charge_type')
        .map((s) => s.toUpperCase())
        .filter((s) => s === 'AC' || s === 'DC');
      if (ct.length === 1) sp.set('charge_type', ct[0]);
      const rawCost = (activeVars.cost ?? '').trim();
      const minCost = rawCost !== '' ? Number(rawCost) : NaN;
      if (Number.isFinite(minCost) && minCost >= 0) sp.set('min_cost', String(minCost));
      const minDur = Number((activeVars.min_duration_min ?? '').trim());
      if (Number.isFinite(minDur) && minDur > 0) sp.set('min_duration_min', String(Math.floor(minDur)));
    }

    const base = uid === 'Y8upc6ZRk' ? '/api/drives/export.csv' : '/api/charges/export.csv';
    return { csvHref: apiUrl(`${base}?${sp.toString()}`), csvRangeLabel: label };
  }, [
    isCsvDash,
    uid,
    carId,
    lang,
    dash?.time_from,
    dash?.templating,
    timeRange.from,
    timeRange.to,
    timeRange.range,
    currentRangeMs.from_ms,
    currentRangeMs.to_ms,
    activeQres?.resolved_vars,
    mergedVars,
  ]);

  if (loading && !dash) {
    return <div class="box has-text-centered py-6 is-size-7 has-text-grey">{t(lang, 'common.loading')}</div>;
  }
  if (err && !dash) {
    return <div class="notification is-danger is-light">{err}</div>;
  }
  if (!dash) return null;

  const visibleTemplateVars = dash.templating.filter(
    (v) => v.hide !== 2 && v.name !== 'car_id'
  );
  const visiblePanelCount = sections.reduce((acc, s) => acc + s.panels.length, 0);
  const detailVarKey = isDriveDetail ? 'drive_id' : 'charging_process_id';
  const isAggregateDriveMode = isDriveDetail && vars.drive_id === 'all';
  const curDetailIdx = detailOptions.findIndex((o) => o.id === vars[detailVarKey]);
  const isPendingQuery =
    querying ||
    (isDetailDash && (!detailLoaded || detailLoading)) ||
    (!activeQres && !err && !detailErr && !(isDetailDash && detailOptions.length === 0));

  const renderStatus = () => {
    if (querying || (isDetailDash && (!detailLoaded || detailLoading))) {
      return <span>{t(lang, 'common.querying')}</span>;
    }
    if (err || detailErr) {
      return <span class="has-text-danger">{t(lang, 'common.query_failed')}</span>;
    }
    if (activeQres && activeQState) {
      return (
        <span>
          {visiblePanelCount} {t(lang, 'common.panels')} ·{' '}
          {activeQres.cached
            ? `${activeQState.clientMs} ms · ${t(lang, 'common.cached')} (${lang === 'zh' ? '原' : 'orig'} ${activeQres.elapsed_ms} ms)`
            : `${activeQres.elapsed_ms} ms`}
        </span>
      );
    }
    if (isDetailDash && detailLoaded && detailOptions.length === 0) {
      return <span>0 {t(lang, 'common.rows')}</span>;
    }
    return <span>—</span>;
  };

  return (
    <div style={{ display: 'flex', flexDirection: 'column', gap: '0.75rem' }}>
      {(visibleTemplateVars.length > 0 || isDetailDash || csvHref != null) ? (
        <div
          class="box py-2 px-3 is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center gf-toolbar"
          style={{ gap: '0.5rem', marginBottom: 0 }}
        >
          <div
            class={`is-flex is-flex-wrap-wrap is-align-items-center gf-toolbar-controls ${
              isDetailDash
                ? 'is-detail-toolbar'
                : visibleTemplateVars.length === 1
                ? 'is-single-var'
                : ''
            }`}
            style={{ gap: '0.65rem' }}
          >
            {isDriveDetail && (
              <div class="gf-mode-switch" role="tablist" aria-label={lang === 'zh' ? '行程分析模式' : 'Drive mode'}>
                <button
                  type="button"
                  role="tab"
                  aria-selected={!isAggregateDriveMode}
                  class={`gf-mode-tab ${!isAggregateDriveMode ? 'is-active' : ''}`}
                  onClick={() => {
                    const fallbackId =
                      (lastSingleDriveIdRef.current &&
                      detailOptions.some((o) => o.id === lastSingleDriveIdRef.current)
                        ? lastSingleDriveIdRef.current
                        : detailOptions[0]?.id) || '';
                    if (fallbackId) {
                      setVars((prev) => ({ ...prev, drive_id: fallbackId }));
                    }
                  }}
                >
                  {lang === 'zh' ? '单次行程' : 'Single Drive'}
                </button>
                <button
                  type="button"
                  role="tab"
                  aria-selected={isAggregateDriveMode}
                  class={`gf-mode-tab ${isAggregateDriveMode ? 'is-active' : ''}`}
                  onClick={() => setVars((prev) => ({ ...prev, drive_id: 'all' }))}
                >
                  {lang === 'zh' ? '时段合并合计' : 'Period Aggregate'}
                </button>
              </div>
            )}
            {isDetailDash && (
              <div class="field is-grouped is-align-items-center mb-0 gf-detail-field">
                <label class="label is-small mb-0">
                  {lang === 'zh'
                    ? isDriveDetail
                      ? `选择行程 (${detailOptions.length}):`
                      : `选择充电 (${detailOptions.length}):`
                    : isDriveDetail
                    ? `Drive (${detailOptions.length}):`
                    : `Charge (${detailOptions.length}):`}
                </label>
                {isAggregateDriveMode ? (
                  <span class="tag is-link is-light is-size-7 is-tabular">
                    {lang === 'zh'
                      ? `已合并所选时间段全部 ${detailOptions.length} 次行程`
                      : `Aggregating ${detailOptions.length} drives in range`}
                  </span>
                ) : (
                <div class="is-flex is-align-items-center gf-detail-row" style={{ gap: '0.3rem', maxWidth: '100%', minWidth: 0 }}>
                  <button
                    type="button"
                    class="button is-small mb-0"
                    disabled={detailLoading || curDetailIdx <= 0}
                    onClick={() => {
                      if (curDetailIdx > 0) {
                        setVars((prev) => ({ ...prev, [detailVarKey]: detailOptions[curDetailIdx - 1].id }));
                      }
                    }}
                  >
                    ‹
                  </button>
                  <div class={`gf-detail-picker ${detailLoading || detailOptions.length === 0 ? 'is-disabled' : ''}`}>
                    <select
                      disabled={detailLoading || detailOptions.length === 0}
                      value={vars[detailVarKey] || detailOptions[0]?.id || ''}
                      onChange={(e) =>
                        setVars((prev) => ({
                          ...prev,
                          [detailVarKey]: (e.target as HTMLSelectElement).value,
                        }))
                      }
                    >
                      {detailOptions.length === 0 ? (
                        <option value="">
                          {detailLoading
                            ? t(lang, 'common.loading')
                            : lang === 'zh'
                            ? '该时间段无记录'
                            : 'No records'}
                        </option>
                      ) : (
                        detailOptions.map((o) => (
                          <option key={o.id} value={o.id}>
                            {o.label}
                          </option>
                        ))
                      )}
                    </select>
                    <svg
                      class="gf-detail-chevron"
                      viewBox="0 0 16 16"
                      fill="none"
                      stroke="currentColor"
                      stroke-width="1.8"
                      stroke-linecap="round"
                      stroke-linejoin="round"
                      aria-hidden="true"
                    >
                      <path d="M4 6l4 4 4-4" />
                    </svg>
                  </div>
                  <button
                    type="button"
                    class="button is-small mb-0"
                    disabled={detailLoading || curDetailIdx < 0 || curDetailIdx >= detailOptions.length - 1}
                    onClick={() => {
                      if (curDetailIdx >= 0 && curDetailIdx < detailOptions.length - 1) {
                        setVars((prev) => ({ ...prev, [detailVarKey]: detailOptions[curDetailIdx + 1].id }));
                      }
                    }}
                  >
                    ›
                  </button>
                  {isDriveDetail && (vars.drive_id || detailOptions[0]?.id) && (vars.drive_id || detailOptions[0]?.id) !== 'all' && (() => {
                    const activeDriveId = vars.drive_id || detailOptions[0]!.id;
                    return (
                      <a
                        class="button is-small mb-0"
                        href={apiUrl(`/api/drives/${encodeURIComponent(activeDriveId)}/gpx`)}
                        download={`teslamate-drive-${activeDriveId}.gpx`}
                        title={lang === 'zh' ? '导出本次行程 GPX 轨迹 (WGS-84)' : 'Export this drive as GPX track (WGS-84)'}
                        style={{ gap: '0.25rem' }}
                      >
                        <svg width="12" height="12" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                          <path d="M8 2v8M4.5 7.5 8 11l3.5-3.5M3 13.5h10" />
                        </svg>
                        <span>GPX</span>
                      </a>
                    );
                  })()}
                </div>
                )}
              </div>
            )}
            {visibleTemplateVars.map((tv) => {
              const lbl = translateGrafanaLabel(lang, tv.label || tv.name);
              const needsColon = !/[><=]$/.test(lbl.trim());
              const useSelect = tv.kind !== 'textbox' && tv.options.length > 0;
              const allOptVal = tv.all_value ?? '$__all';
              const joinedAll = tv.options.map((o) => o.value).join(',');
              const rawCur =
                vars[tv.name] ??
                tv.current ??
                (tv.include_all ? allOptVal : tv.options[0]?.value ?? '');
              const curVal =
                tv.include_all &&
                !tv.options.some((o) => o.value === rawCur) &&
                (rawCur === '$__all' || rawCur === tv.all_value || (joinedAll && rawCur === joinedAll))
                  ? allOptVal
                  : rawCur;
              return (
                <div key={tv.name} class="field is-grouped is-align-items-center mb-0 gf-var-field">
                  <label class="label is-small mb-0">
                    {lbl}
                    {needsColon ? ':' : ''}
                  </label>
                  {useSelect ? (
                    <div class="select is-small">
                      <select
                        value={curVal}
                        onChange={(e) =>
                          setVars((prev) => ({
                            ...prev,
                            [tv.name]: (e.target as HTMLSelectElement).value,
                          }))
                        }
                      >
                        {tv.include_all && (
                          <option value={allOptVal}>{t(lang, 'common.all')}</option>
                        )}
                        {tv.options.map((o) => (
                          <option key={o.value} value={o.value}>
                            {translateGrafanaOption(lang, o.text)}
                          </option>
                        ))}
                      </select>
                    </div>
                  ) : (
                    <input
                      type="text"
                      class="input is-small gf-var-input"
                      value={draftVars[tv.name] ?? vars[tv.name] ?? tv.current ?? ''}
                      onInput={(e) => {
                        const val = (e.target as HTMLInputElement).value;
                        setDraftVars((prev) => ({ ...prev, [tv.name]: val }));
                      }}
                      onBlur={(e) => {
                        const val = (e.target as HTMLInputElement).value;
                        setDraftVars((prev) => {
                          const next = { ...prev };
                          delete next[tv.name];
                          return next;
                        });
                        setVars((prev) => ({ ...prev, [tv.name]: val }));
                      }}
                      onKeyDown={(e) => {
                        if (e.key === 'Enter') {
                          const val = (e.target as HTMLInputElement).value;
                          setDraftVars((prev) => {
                            const next = { ...prev };
                            delete next[tv.name];
                            return next;
                          });
                          setVars((prev) => ({ ...prev, [tv.name]: val }));
                        }
                      }}
                    />
                  )}
                </div>
              );
            })}
          </div>

          <div class="is-flex is-align-items-center is-size-7 has-text-grey is-tabular gf-toolbar-meta" style={{ gap: '0.5rem' }}>
            {csvHref && (
              <a
                class="button is-small mb-0"
                href={csvHref}
                download={uid === 'Y8upc6ZRk' ? 'teslamate-drives.csv' : 'teslamate-charges.csv'}
                title={
                  lang === 'zh'
                    ? uid === 'Y8upc6ZRk'
                      ? `导出当前范围及筛选行程 CSV (${csvRangeLabel})`
                      : `导出当前范围及筛选充电 CSV (${csvRangeLabel})`
                    : uid === 'Y8upc6ZRk'
                    ? `Export filtered drives as CSV (${csvRangeLabel})`
                    : `Export filtered charges as CSV (${csvRangeLabel})`
                }
                style={{ gap: '0.25rem' }}
              >
                <svg width="12" height="12" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                  <path d="M8 2v8M4.5 7.5 8 11l3.5-3.5M3 13.5h10" />
                </svg>
                <span>CSV · {csvRangeLabel}</span>
              </a>
            )}
            {renderStatus()}
          </div>
        </div>
      ) : (
        <div class="is-flex is-justify-content-flex-end is-size-7 has-text-grey is-tabular px-1">
          {renderStatus()}
        </div>
      )}

      {isDetailDash && detailErr && (
        <div class="notification is-warning is-light is-size-7 py-2 px-3 is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center" style={{ gap: '0.5rem' }}>
          <span>{detailErr}</span>
          <button
            type="button"
            class="button is-small is-warning"
            onClick={() => setDetailNonce((n) => n + 1)}
          >
            {t(lang, 'common.retry')}
          </button>
        </div>
      )}

      {err && (
        <div class="notification is-warning is-light is-size-7 py-2 px-3 is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center" style={{ gap: '0.5rem' }}>
          <span>{err}</span>
          <button
            type="button"
            class="button is-small is-warning"
            onClick={() => setQueryNonce((n) => n + 1)}
          >
            {t(lang, 'common.retry')}
          </button>
        </div>
      )}

      {isDetailDash && detailLoaded && !detailErr && detailOptions.length === 0 ? (
        <div class="notification is-info is-light is-size-7 py-3">
          {lang === 'zh'
            ? isDriveDetail
              ? '所选时间范围内暂无行程记录，请尝试切换更长的时间范围。'
              : '所选时间范围内暂无充电记录，请尝试切换更长的时间范围。'
            : isDriveDetail
            ? 'No drives in the selected time range.'
            : 'No charges in the selected time range.'}
        </div>
      ) : null}

      {!(isDetailDash && detailLoaded && (detailOptions.length === 0 || Boolean(detailErr))) &&
        sections.map((sec) => {
          const rawRow = (sec.rowPanel?.title || '').trim();
          const rowTitle = translateGrafanaLabel(lang, rawRow.replace(/\$\{?car_id\}?/g, carName));
          return (
            <div key={sec.key} style={{ display: 'flex', flexDirection: 'column', gap: '0.65rem' }}>
              {sec.rowPanel && !sec.hideHeader && (
                <button
                  type="button"
                  class="gf-row-header"
                  onClick={() =>
                    setCollapsedRows((prev) => ({ ...prev, [sec.rowPanel!.id]: !sec.collapsed }))
                  }
                >
                  <span>{sec.collapsed ? '▸' : '▾'} {rowTitle || carName || t(lang, 'common.section')}</span>
                  <span class="is-size-7 has-text-grey">{sec.collapsed ? t(lang, 'common.collapsed') : ''}</span>
                </button>
              )}

              {!sec.collapsed && sec.panels.length > 0 && (
                <div class="gf-grid">
                  {sec.panels.map(({ panel, gridStyle, heightPx }) => (
                    <GrafanaPanelRenderer
                      key={`panel-${panel.id}`}
                      panel={panel}
                      result={activeQres?.panels[String(panel.id)]}
                      allPanelResults={activeQres?.panels}
                      precomputed={precomputedByPanelId.get(panel.id)}
                      settings={settings}
                      vars={activeQres?.resolved_vars || mergedVars}
                      varTexts={activeQres?.resolved_var_texts || EMPTY_VAR_TEXTS}
                      timeRangeMs={currentRangeMs}
                      dashUid={uid}
                      lang={lang}
                      gridStyle={gridStyle}
                      panelHeightPx={heightPx}
                      mobSpan={mobSpanById.get(panel.id) ?? 'full'}
                      querying={isPendingQuery}
                      queryErr={err}
                      onRetry={handleRetryQuery}
                      onOpenDrive={onOpenDrive}
                      onOpenCharge={onOpenCharge}
                      onOpenDashboard={onOpenDashboard}
                      onOpenGeofenceLink={onOpenGeofenceLink}
                    />
                  ))}
                </div>
              )}
            </div>
          );
        })}
    </div>
  );
}
