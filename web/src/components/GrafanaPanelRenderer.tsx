import { useEffect, useMemo, useState } from 'preact/hooks';
import { ComponentChildren } from 'preact';
import type { ColumnarDataFrame, GlobalSettings, NormalizedPanel, PanelQueryResult } from '../lib/api';
import {
  applyGrafanaTransformations,
  applyValueMappings,
  DynamicPanelConfig,
  formatGrafanaValue,
  mapGrafanaColorName,
  reduceColumnValues,
  ResolvedFieldConfig,
  resolveFieldConfig,
  resolveGrafanaThresholdColor,
  TableColumn,
  TableRowFrame,
} from '../lib/grafanaTransforms';
import { Lang, t, translateGrafanaLabel, translateTimeFromBadge } from '../lib/i18n';
import { EChart } from './EChart';
import { OsmMap, OsmPin, StateTimelinePanel } from './GrafanaWidgets';

const PALETTE = ['#5794f2', '#73bf69', '#ff9830', '#fade2a', '#b877d9', '#f2495c', '#56a64b', '#8ab8ff'];

const NUMERIC_STATE_FALLBACK: Record<string, string> = {
  '0': 'online',
  '1': 'driving',
  '2': 'charging',
  '3': 'offline',
  '4': 'asleep',
  '5': 'online',
  '6': 'updating',
};

function readThemeColors() {
  if (typeof document === 'undefined') {
    return {
      isDark: true,
      text: '#ccccdc',
      muted: '#9295a6',
      grid: 'rgba(204,204,220,0.12)',
      palette: PALETTE,
    };
  }
  const isDark = document.documentElement.getAttribute('data-theme') !== 'light';
  const cs = getComputedStyle(document.documentElement);
  const custom = [1, 2, 3, 4, 5, 6]
    .map((n) => cs.getPropertyValue(`--tm-chart-${n}`).trim())
    .filter((v) => v.length > 0);
  return {
    isDark,
    text: isDark ? '#e2e8f0' : '#1e293b',
    muted: isDark ? '#94a3b8' : '#64748b',
    grid: isDark ? 'rgba(148,163,184,0.13)' : 'rgba(15,23,42,0.10)',
    palette: custom.length >= 4 ? [...custom, '#56a64b', '#8ab8ff'] : PALETTE,
  };
}

function useThemeColorsSync() {
  const [colors, setColors] = useState(readThemeColors);
  useEffect(() => {
    const update = () => requestAnimationFrame(() => setColors(readThemeColors()));
    const obs = new MutationObserver(update);
    obs.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ['data-theme', 'data-style-theme'],
    });
    return () => obs.disconnect();
  }, []);
  return colors;
}

function replaceTitleVars(title: string, vars: Record<string, string>): string {
  return title.replace(/\$\{?([a-zA-Z0-9_]+)(?::[^}]+)?\}?/g, (full, k) => vars[k] ?? full);
}

function trimTrailingComma(val: string): string {
  return val.replace(/,\s*$/, '');
}

function resolveColLabel(fc: ResolvedFieldConfig, colName: string, lang: Lang): string {
  if (fc.displayName !== undefined) {
    if (fc.displayName === ' ' || fc.displayName === '') return fc.displayName;
    return translateGrafanaLabel(lang, fc.displayName);
  }
  const low = colName.trim().toLowerCase();
  if (low === '?column?' || low === 'coalesce') return '';
  return translateGrafanaLabel(lang, colName);
}

interface Props {
  panel: NormalizedPanel;
  result?: PanelQueryResult;
  settings: GlobalSettings;
  vars: Record<string, string>;
  dashUid: string;
  lang: Lang;
  gridStyle?: Record<string, string>;
  panelHeightPx?: number;
  onOpenDrive?: (id: number) => void;
  onOpenCharge?: (id: number) => void;
  onOpenDashboard?: (uid: string) => void;
  onOpenGeofenceLink?: (href: string) => void;
  onHoverTimeMs?: (tsMs: number | null) => void;
}

function renderInlineTextNodes(line: string, keyPrefix: string): ComponentChildren[] {
  const tokens: ComponentChildren[] = [];
  const re = /\*\*([^*]+)\*\*|\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)|<a\s+[^>]*href=["'](https?:\/\/[^"']+)["'][^>]*>([^<]*)<\/a>/gi;
  let last = 0;
  let idx = 0;
  let m: RegExpExecArray | null;
  while ((m = re.exec(line)) !== null) {
    if (m.index > last) {
      tokens.push(line.slice(last, m.index));
    }
    if (m[1] !== undefined) {
      tokens.push(<strong key={`${keyPrefix}-b-${idx++}`}>{m[1]}</strong>);
    } else if (m[2] !== undefined && m[3] !== undefined) {
      tokens.push(
        <a key={`${keyPrefix}-m-${idx++}`} href={m[3]} target="_blank" rel="noopener noreferrer">
          {m[2]}
        </a>
      );
    } else if (m[4] !== undefined) {
      tokens.push(
        <a key={`${keyPrefix}-h-${idx++}`} href={m[4]} target="_blank" rel="noopener noreferrer">
          {m[5] || m[4]}
        </a>
      );
    }
    last = m.index + m[0].length;
  }
  if (last < line.length) {
    tokens.push(line.slice(last));
  }
  return tokens;
}

function renderSafeGrafanaText(raw: string): ComponentChildren {
  const cleaned = raw.replace(/<br\s*\/?>/gi, '\n').trim();
  const lines = cleaned.split(/\r?\n/).filter((l) => l.trim().length > 0);
  return lines.map((line, i) => (
    <p key={i} class="mb-1">
      {renderInlineTextNodes(line.replace(/<\/?(p|div)>/gi, ''), `p-${i}`)}
    </p>
  ));
}

function PanelHeader({
  title,
  description,
  timeFrom,
  lang,
  infoOpen,
  alignLeft,
  onToggleInfo,
}: {
  title: string;
  description?: string | null;
  timeFrom?: string | null;
  lang: Lang;
  infoOpen: boolean;
  alignLeft?: boolean;
  onToggleInfo: () => void;
}) {
  const hasDesc = Boolean(description && description.trim().length > 0);
  const badge = translateTimeFromBadge(lang, timeFrom);
  if (!title && !hasDesc && !badge) return null;
  return (
    <div class="gf-panel-head">
      <div class="gf-panel-title">
        <span>{title}</span>
        {badge && <span class="gf-panel-time-badge">{badge}</span>}
      </div>
      {hasDesc && (
        <button
          type="button"
          class="gf-info-btn"
          aria-label="Panel description"
          title={description || ''}
          onClick={(e) => {
            e.stopPropagation();
            onToggleInfo();
          }}
        >
          i
        </button>
      )}
      {hasDesc && infoOpen && (
        <div
          class="gf-info-popover"
          style={alignLeft ? { left: '0px', right: 'auto' } : { right: '0px' }}
          onClick={(e) => e.stopPropagation()}
        >
          {renderSafeGrafanaText(description || '')}
        </div>
      )}
    </div>
  );
}

function selectTargetColumns(
  columns: TableColumn[],
  resolvedConfigs: ResolvedFieldConfig[],
  reduceFieldsPat?: string
): number[] {
  const visible = columns
    .map((c, idx) => ({ c, idx, fc: resolvedConfigs[idx] }))
    .filter(({ fc }) => !fc.hidden);

  if (reduceFieldsPat && reduceFieldsPat !== '' && reduceFieldsPat !== '/.*/') {
    const m = /^\/(.*)\/([a-z]*)$/i.exec(reduceFieldsPat);
    try {
      const re = m ? new RegExp(m[1], m[2]) : new RegExp(reduceFieldsPat);
      const matched = visible.filter(({ c }) => re.test(c.name));
      if (matched.length > 0) return matched.map((x) => x.idx);
    } catch {
      // ignore invalid regex
    }
  }

  if (reduceFieldsPat === '/.*/') {
    const nonTime = visible.filter(({ c }) => c.kind !== 'time');
    if (nonTime.length > 0) return nonTime.map((x) => x.idx);
  }

  const numericCols = visible.filter(({ c }) => c.kind === 'number');
  if (numericCols.length > 0) return numericCols.map((x) => x.idx);
  const nonTime = visible.filter(({ c }) => c.kind !== 'time');
  return nonTime.length > 0 ? nonTime.map((x) => x.idx) : visible.slice(0, 1).map((x) => x.idx);
}

function StatSparkline({
  points,
  color,
}: {
  points: [number, number][];
  color: string;
}) {
  if (points.length < 2) return null;
  const xs = points.map((p) => p[0]);
  const ys = points.map((p) => p[1]);
  const minX = Math.min(...xs);
  const maxX = Math.max(...xs);
  const minY = Math.min(...ys);
  const maxY = Math.max(...ys);
  const spanX = Math.max(1, maxX - minX);
  const spanY = Math.max(1e-6, maxY - minY);
  const coords = points.map(([x, y]) => {
    const px = ((x - minX) / spanX) * 120;
    const py = 26 - ((y - minY) / spanY) * 22;
    return [Number(px.toFixed(1)), Number(py.toFixed(1))] as [number, number];
  });
  const line = coords.map(([x, y]) => `${x},${y}`).join(' ');
  const area = `0,28 ${line} 120,28`;
  return (
    <svg
      viewBox="0 0 120 28"
      preserveAspectRatio="none"
      style={{ width: '100%', height: '24px', marginTop: '0.35rem', display: 'block', flexShrink: 0 }}
      aria-hidden="true"
    >
      <polygon points={area} fill={color} fillOpacity="0.18" />
      <polyline points={line} fill="none" stroke={color} strokeWidth="1.6" strokeLinejoin="round" />
    </svg>
  );
}

function resolveDataLinkUrl(
  rawUrl: string,
  row: any[],
  columns: TableColumn[],
  cellVal: any,
  vars: Record<string, string>,
  dashUid: string
): string {
  return rawUrl
    .replace(/\$\{__url_time_range\}/g, 'from=now-90d&to=now')
    .replace(/\$\{__dashboard\.uid\}/g, () => encodeURIComponent(dashUid))
    .replace(/\$\{__data\.fields\["([^"]+)"\](?::[^}]+)?\}/g, (_, name) => {
      const idx = columns.findIndex((c) => c.name === name);
      return idx >= 0 && row[idx] != null ? encodeURIComponent(String(row[idx])) : '';
    })
    .replace(/\$\{__data\.fields\['([^']+)'\](?::[^}]+)?\}/g, (_, name) => {
      const idx = columns.findIndex((c) => c.name === name);
      return idx >= 0 && row[idx] != null ? encodeURIComponent(String(row[idx])) : '';
    })
    .replace(/\$\{__data\.fields\.([^}:]+)(?::[^}]+)?\}/g, (_, name) => {
      const idx = columns.findIndex((c) => c.name === name);
      return idx >= 0 && row[idx] != null ? encodeURIComponent(String(row[idx])) : '';
    })
    .replace(/\$\{__value(?:\.raw)?(?::[^}]+)?\}/g, () =>
      cellVal != null ? encodeURIComponent(String(cellVal)) : ''
    )
    .replace(/\$\{([a-zA-Z0-9_]+)(?::[^}]+)?\}/g, (full, k) =>
      vars[k] != null ? encodeURIComponent(vars[k]) : full
    );
}

function interpolateCellName(
  pattern: string | undefined,
  row: any[],
  fallbackName: string,
  lang: Lang
): string {
  if (pattern === undefined) return translateGrafanaLabel(lang, fallbackName);
  const replaced = pattern.replace(/\$\{?__cell_(\d+)\}?/g, (_, i) => {
    const idx = Number(i);
    return row[idx] != null ? String(row[idx]) : '';
  });
  return translateGrafanaLabel(lang, replaced.trim() || fallbackName);
}

export function GrafanaPanelRenderer({
  panel,
  result,
  settings,
  vars,
  dashUid,
  lang,
  gridStyle: externalGridStyle,
  panelHeightPx,
  onOpenDrive,
  onOpenCharge,
  onOpenDashboard,
  onOpenGeofenceLink,
  onHoverTimeMs,
}: Props) {
  const [infoOpen, setInfoOpen] = useState(false);
  const [sortCol, setSortCol] = useState<number | null>(null);
  const [sortAsc, setSortAsc] = useState(false);
  const theme = useThemeColorsSync();

  useEffect(() => {
    if (!infoOpen) return;
    const close = () => setInfoOpen(false);
    document.addEventListener('click', close);
    return () => document.removeEventListener('click', close);
  }, [infoOpen]);

  const {
    table,
    dynamicConfig,
    dataFrames,
  }: { table: TableRowFrame; dynamicConfig: DynamicPanelConfig; dataFrames: ColumnarDataFrame[] } =
    useMemo(() => {
      const frames = result?.frames || [];
      return applyGrafanaTransformations(frames, panel.transformations, vars);
    }, [result, panel.transformations, vars]);

  const colConfigs = useMemo<ResolvedFieldConfig[]>(
    () => table.columns.map((c) => resolveFieldConfig(panel, c, vars, dynamicConfig)),
    [panel, table.columns, vars, dynamicConfig]
  );

  const rawTitle = replaceTitleVars(panel.title || '', vars);
  const title = translateGrafanaLabel(lang, rawTitle);
  const fallbackGridStyle = {
    gridColumn: `${(panel.grid_pos?.x ?? 0) + 1} / span ${Math.min(24, Math.max(1, panel.grid_pos?.w ?? 12))}`,
    gridRowEnd: `span ${Math.max(2, panel.grid_pos?.h ?? 6)}`,
  };
  const gridStyle = externalGridStyle || fallbackGridStyle;
  const approxH = panelHeightPx ?? (panel.grid_pos?.h ?? 7) * 28;
  const chartHeight = Math.max(120, approxH - 46);
  const panelCls = `gf-panel ${infoOpen ? 'is-info-open' : ''}`;
  const popoverAlignLeft = (panel.grid_pos?.x ?? 0) < 12;
  const chartPalette = theme.palette || PALETTE;

  if (panel.panel_type === 'text') {
    const content = String(panel.options?.content || '');
    return (
      <div class={panelCls} style={gridStyle}>
        <PanelHeader
          title={title}
          description={panel.description}
          timeFrom={panel.time_from}
          lang={lang}
          infoOpen={infoOpen}
          alignLeft={popoverAlignLeft}
          onToggleInfo={() => setInfoOpen((v) => !v)}
        />
        <div class="content is-small" style={{ overflowY: 'auto', lineHeight: 1.45 }}>
          {renderSafeGrafanaText(content)}
        </div>
      </div>
    );
  }

  if (panel.panel_type === 'dashlist') {
    const quick = [
      { uid: 'kOuP_Fggz', name: 'Overview' },
      { uid: 'Y8upc6ZRk', name: 'Drives' },
      { uid: 'TSmNYvRRk', name: 'Charges' },
      { uid: 'jchmRiqUfXgTM', name: 'Battery Health' },
      { uid: 'fu4SiQgWz', name: 'Efficiency' },
      { uid: 'RG_DxSmgk', name: 'Visited' },
    ];
    return (
      <div class={panelCls} style={gridStyle}>
        <PanelHeader
          title={title}
          description={panel.description}
          timeFrom={panel.time_from}
          lang={lang}
          infoOpen={infoOpen}
          alignLeft={popoverAlignLeft}
          onToggleInfo={() => setInfoOpen((v) => !v)}
        />
        <div class="tags mb-0">
          {quick.map((q) => (
            <button
              key={q.uid}
              type="button"
              class="button is-small is-light"
              onClick={() => onOpenDashboard?.(q.uid)}
            >
              {translateGrafanaLabel(lang, q.name)}
            </button>
          ))}
        </div>
      </div>
    );
  }

  if (result?.error && (!result.frames || result.frames.every((f) => f.row_count === 0))) {
    const msg = result.error.includes('pg_stat_statements')
      ? t(lang, 'dash.pg_stat_missing')
      : result.error;
    return (
      <div class={panelCls} style={gridStyle}>
        <PanelHeader
          title={title}
          description={panel.description}
          timeFrom={panel.time_from}
          lang={lang}
          infoOpen={infoOpen}
          alignLeft={popoverAlignLeft}
          onToggleInfo={() => setInfoOpen((v) => !v)}
        />
        <div class="is-size-7 has-text-grey has-text-centered p-3">{msg}</div>
      </div>
    );
  }

  const defaults = panel.field_config?.defaults || {};
  const calc = panel.options?.reduceOptions?.calcs?.[0] || 'lastNotNull';
  const reduceFieldsPat: string | undefined = panel.options?.reduceOptions?.fields;

  // 1. STAT PANEL
  if (panel.panel_type === 'stat') {
    const colIndices = selectTargetColumns(table.columns, colConfigs, reduceFieldsPat).filter(
      (idx) => table.columns[idx]?.kind !== 'time' || table.columns.length === 1
    );
    const timeIdx = table.columns.findIndex((c) => c.kind === 'time');
    const showArea = panel.options?.graphMode === 'area' && timeIdx >= 0 && table.rows.length > 1;

    const items = colIndices.map((idx) => {
      const col = table.columns[idx];
      const fc = colConfigs[idx];
      const rawVal = reduceColumnValues(table.rows, idx, calc);
      const formatted =
        rawVal == null || rawVal === ''
          ? fc.noValue || formatGrafanaValue(null, fc.unit, fc.decimals, settings, fc.mappings)
          : formatGrafanaValue(rawVal, fc.unit, fc.decimals, settings, fc.mappings);
      const display = trimTrailingComma(translateGrafanaLabel(lang, formatted));
      const colColor =
        fc.color ||
        (fc.thresholds
          ? resolveGrafanaThresholdColor(rawVal, fc.thresholds)
          : resolveGrafanaThresholdColor(rawVal, panel.field_config));
      const label = resolveColLabel(fc, col.name, lang);
      const sparkPoints: [number, number][] = showArea
        ? table.rows
            .map((r, rIdx) => {
              const xv = r[timeIdx] != null ? Number(r[timeIdx]) : rIdx;
              const yv = r[idx] != null ? Number(r[idx]) : NaN;
              return Number.isFinite(xv) && Number.isFinite(yv) ? ([xv, yv] as [number, number]) : null;
            })
            .filter((pt): pt is [number, number] => pt !== null)
            .sort((a, b) => a[0] - b[0])
        : [];
      return { name: label, display, color: colColor, sparkPoints };
    });

    const showLabels = items.length > 1 || !title;

    return (
      <div class={`${panelCls} is-justify-content-space-between`} style={gridStyle}>
        <PanelHeader
          title={title}
          description={panel.description}
          timeFrom={panel.time_from}
          lang={lang}
          infoOpen={infoOpen}
          alignLeft={popoverAlignLeft}
          onToggleInfo={() => setInfoOpen((v) => !v)}
        />
        {items.length === 0 ? (
          <div class="has-text-centered is-flex-grow-1 is-flex is-align-items-center is-justify-content-center">
            <div class="gf-stat-value" style={{ fontSize: '1.25rem' }}>
              {defaults.noValue || '—'}
            </div>
          </div>
        ) : (
          <div class="gf-stat-grid">
            {items.map((it, i) => (
              <div key={i} class="gf-stat-item">
                {showLabels && it.name && <div class="gf-stat-label">{it.name}</div>}
                <div
                  class="gf-stat-value"
                  style={{
                    fontSize:
                      String(it.display ?? '').length >= 10
                        ? 'clamp(0.82rem, 1.02vw, 1.05rem)'
                        : items.length > 2
                        ? 'clamp(0.9rem, 1.15vw, 1.15rem)'
                        : 'clamp(1rem, 1.45vw, 1.4rem)',
                    whiteSpace: it.display.length > 18 ? 'normal' : 'nowrap',
                    wordBreak: 'break-word',
                    ...(it.color ? { color: it.color } : {}),
                  }}
                >
                  {it.display}
                </div>
                {it.sparkPoints.length > 1 && (
                  <StatSparkline points={it.sparkPoints} color={it.color || chartPalette[i % chartPalette.length]} />
                )}
              </div>
            ))}
          </div>
        )}
      </div>
    );
  }

  // 2. GAUGE PANEL
  if (panel.panel_type === 'gauge') {
    const colIndices = selectTargetColumns(table.columns, colConfigs, reduceFieldsPat);
    const valCol = colIndices[0] ?? 0;
    const fc =
      colConfigs[valCol] || resolveFieldConfig(panel, { name: 'val', kind: 'number' }, vars, dynamicConfig);
    const rawVal = table.rows.length > 0 ? reduceColumnValues(table.rows, valCol, calc) : null;
    const num = rawVal == null ? null : Number(rawVal);
    const min = fc.min ?? 0;
    const max = fc.max ?? 100;
    const color =
      resolveGrafanaThresholdColor(num, fc.thresholds) ||
      resolveGrafanaThresholdColor(num, panel.field_config) ||
      '#73bf69';
    return (
      <div class={panelCls} style={gridStyle}>
        <PanelHeader
          title={title}
          description={panel.description}
          timeFrom={panel.time_from}
          lang={lang}
          infoOpen={infoOpen}
          alignLeft={popoverAlignLeft}
          onToggleInfo={() => setInfoOpen((v) => !v)}
        />
        <EChart
          height={chartHeight}
          option={{
            series: [
              {
                type: 'gauge',
                startAngle: 205,
                endAngle: -25,
                min,
                max,
                radius: '92%',
                progress: { show: true, width: 12, itemStyle: { color } },
                axisLine: { lineStyle: { width: 12, color: [[1, theme.grid]] } },
                axisTick: { show: false },
                splitLine: { show: false },
                axisLabel: { show: false },
                pointer: { show: false },
                detail: {
                  valueAnimation: false,
                  offsetCenter: [0, '8%'],
                  fontSize: 18,
                  fontWeight: 'bold',
                  color: num == null || Number.isNaN(num) ? theme.muted : theme.text,
                  formatter:
                    num == null || Number.isNaN(num)
                      ? '—'
                      : formatGrafanaValue(num, fc.unit, fc.decimals, settings, fc.mappings),
                },
                data: [{ value: num == null || Number.isNaN(num) ? min : Number(num.toFixed(1)) }],
              },
            ],
          }}
        />
      </div>
    );
  }

  // 3. BARGAUGE PANEL
  if (panel.panel_type === 'bargauge') {
    const labelIdx = table.columns.findIndex((c) => c.kind === 'string');
    let items: { label: string; val: number; fc: ResolvedFieldConfig }[] = [];
    if (labelIdx >= 0 && table.rows.length >= 1) {
      const valIdx = table.columns.findIndex((c) => c.kind === 'number');
      const fc = colConfigs[valIdx >= 0 ? valIdx : 0];
      items = table.rows.slice(0, 30).map((r, idx) => ({
        label: trimTrailingComma(
          interpolateCellName(
            fc.displayName,
            r,
            String(r[labelIdx] ?? `#${idx + 1}`),
            lang
          )
        ),
        val: Number(r[valIdx >= 0 ? valIdx : 0] ?? 0),
        fc,
      }));
    } else {
      const targetCols = selectTargetColumns(table.columns, colConfigs, reduceFieldsPat);
      items = targetCols.map((ci) => {
        const fc = colConfigs[ci];
        const rawVal = reduceColumnValues(table.rows, ci, calc);
        return {
          label: resolveColLabel(fc, table.columns[ci].name, lang),
          val: rawVal == null ? 0 : Number(rawVal),
          fc,
        };
      });
    }
    const maxVal = Math.max(1e-6, ...items.map((x) => x.fc.max ?? x.val));
    return (
      <div class={panelCls} style={gridStyle}>
        <PanelHeader
          title={title}
          description={panel.description}
          timeFrom={panel.time_from}
          lang={lang}
          infoOpen={infoOpen}
          alignLeft={popoverAlignLeft}
          onToggleInfo={() => setInfoOpen((v) => !v)}
        />
        <div class="gf-table-wrap is-size-7" style={{ display: 'flex', flexDirection: 'column', gap: '0.45rem' }}>
          {items.length === 0 && (
            <div class="has-text-grey has-text-centered py-4">{t(lang, 'common.no_data')}</div>
          )}
          {items.map((it, idx) => {
            const barMin = it.fc.min ?? 0;
            const barMax = Math.max(barMin + 1e-6, it.fc.max ?? maxVal);
            const pct = Math.max(0, Math.min(100, ((it.val - barMin) / (barMax - barMin)) * 100));
            const barColor =
              it.fc.color ||
              resolveGrafanaThresholdColor(it.val, it.fc.thresholds) ||
              resolveGrafanaThresholdColor(it.val, panel.field_config) ||
              PALETTE[idx % PALETTE.length];
            return (
              <div key={idx}>
                <div class="is-flex is-justify-content-space-between mb-1">
                  <span class="is-truncated">{it.label}</span>
                  <strong class="is-tabular" style={{ color: barColor }}>
                    {formatGrafanaValue(it.val, it.fc.unit, it.fc.decimals, settings, it.fc.mappings)}
                  </strong>
                </div>
                <div class="gf-bargauge-track">
                  <div
                    class="gf-bargauge-fill"
                    style={{ width: `${pct.toFixed(1)}%`, backgroundColor: barColor }}
                  />
                </div>
              </div>
            );
          })}
        </div>
      </div>
    );
  }

  // 4. STATE TIMELINE PANEL
  if (panel.panel_type === 'state-timeline') {
    const timeIdx = table.columns.findIndex((c) => c.kind === 'time');
    const stIdx = table.columns.findIndex((_, i) => i !== timeIdx);
    const stFc = stIdx >= 0 ? colConfigs[stIdx] : undefined;
    const mappings = stFc?.mappings?.length ? stFc.mappings : defaults.mappings;
    const spans = [];
    for (let i = 0; i < table.rows.length; i++) {
      const t0 = Number(table.rows[i][timeIdx >= 0 ? timeIdx : 0]);
      const t1 =
        i + 1 < table.rows.length
          ? Number(table.rows[i + 1][timeIdx >= 0 ? timeIdx : 0])
          : t0 + 60_000;
      const rawSt = table.rows[i][stIdx >= 0 ? stIdx : 1];
      const mapped = applyValueMappings(rawSt, mappings);
      const rawKey = rawSt == null ? 'online' : String(rawSt).trim().toLowerCase();
      const st = (mapped?.text || NUMERIC_STATE_FALLBACK[rawKey] || rawKey || 'online').toLowerCase();
      if (Number.isFinite(t0) && t1 >= t0) {
        spans.push({ state: st, start_ms: t0, end_ms: Math.max(t0 + 1000, t1) });
      }
    }
    return (
      <div style={gridStyle}>
        <StateTimelinePanel title={title || 'States'} spans={spans} lang={lang} height={approxH} />
      </div>
    );
  }

  // 5. PIECHART PANEL
  if (panel.panel_type === 'piechart') {
    const strIdx = table.columns.findIndex((c) => c.kind === 'string');
    const numIdx = table.columns.findIndex((c) => c.kind === 'number');
    let pieData: { name: string; value: number; itemStyle?: { color: string } }[] = [];
    if (table.rows.length === 1 && table.columns.filter((c) => c.kind === 'number').length > 1) {
      pieData = table.columns
        .map((c, ci) => ({
          name: resolveColLabel(colConfigs[ci], c.name, lang),
          value: Number(table.rows[0][ci] ?? 0),
          ...(colConfigs[ci]?.color ? { itemStyle: { color: colConfigs[ci].color! } } : {}),
        }))
        .filter((x) => !Number.isNaN(x.value));
    } else {
      pieData = table.rows.map((r, i) => ({
        name: trimTrailingComma(
          translateGrafanaLabel(lang, strIdx >= 0 ? String(r[strIdx] ?? `#${i + 1}`) : `#${i + 1}`)
        ),
        value: Number(r[numIdx >= 0 ? numIdx : 0] ?? 0),
      }));
    }
    return (
      <div class={panelCls} style={gridStyle}>
        <PanelHeader
          title={title}
          description={panel.description}
          timeFrom={panel.time_from}
          lang={lang}
          infoOpen={infoOpen}
          alignLeft={popoverAlignLeft}
          onToggleInfo={() => setInfoOpen((v) => !v)}
        />
        <EChart
          height={chartHeight}
          option={{
            tooltip: { trigger: 'item', formatter: '{b}: {c} ({d}%)' },
            legend: { type: 'scroll', bottom: 0, textStyle: { color: theme.text, fontSize: 11 } },
            series: [
              {
                type: 'pie',
                radius: ['40%', '70%'],
                center: ['50%', '44%'],
                label: { show: false },
                data: pieData,
              },
            ],
          }}
        />
      </div>
    );
  }

  // 6. HEATMAP PANEL (supports 10% SOC Start->End buckets + Hour x Weekday)
  if (panel.panel_type === 'heatmap') {
    const startIdx = table.columns.findIndex((c) => /start.*(battery|soc|level)/i.test(c.name));
    const endIdx = table.columns.findIndex((c) => /end.*(battery|soc|level)/i.test(c.name));

    let xLabels: string[];
    let yLabels: string[];
    let pts: [number, number, number][];

    if (startIdx >= 0 && endIdx >= 0) {
      xLabels = Array.from({ length: 10 }, (_, i) => `${i * 10}-${(i + 1) * 10}%`);
      yLabels = [...xLabels];
      const heat = new Map<string, number>();
      for (const r of table.rows) {
        const s = Number(r[startIdx]);
        const e = Number(r[endIdx]);
        if (!Number.isFinite(s) || !Number.isFinite(e)) continue;
        const bx = Math.min(9, Math.max(0, Math.floor(s / 10)));
        const by = Math.min(9, Math.max(0, Math.floor(e / 10)));
        const k = `${bx}:${by}`;
        heat.set(k, (heat.get(k) || 0) + 1);
      }
      pts = Array.from(heat.entries()).map(([k, v]) => {
        const [bx, by] = k.split(':').map(Number);
        return [bx, by, v];
      });
    } else {
      xLabels = Array.from({ length: 24 }, (_, i) => `${i}h`);
      yLabels =
        lang === 'zh'
          ? ['周日', '周一', '周二', '周三', '周四', '周五', '周六']
          : ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'];
      const heat = new Map<string, number>();
      const timeIdx = table.columns.findIndex((c) => c.kind === 'time');
      const valIdx = table.columns.findIndex((c) => c.kind === 'number');
      for (const r of table.rows) {
        const ts = Number(r[timeIdx >= 0 ? timeIdx : 0]);
        if (!Number.isFinite(ts)) continue;
        const d = new Date(ts);
        const key = `${d.getHours()}:${d.getDay()}`;
        heat.set(key, (heat.get(key) || 0) + (valIdx >= 0 ? Math.abs(Number(r[valIdx] || 1)) : 1));
      }
      pts = Array.from(heat.entries()).map(([k, v]) => {
        const [h, wd] = k.split(':').map(Number);
        return [h, wd, Math.round(v)];
      });
    }
    const maxV = Math.max(1, ...pts.map((p) => p[2]));
    return (
      <div class={panelCls} style={gridStyle}>
        <PanelHeader
          title={title}
          description={panel.description}
          timeFrom={panel.time_from}
          lang={lang}
          infoOpen={infoOpen}
          alignLeft={popoverAlignLeft}
          onToggleInfo={() => setInfoOpen((v) => !v)}
        />
        <EChart
          height={chartHeight}
          option={{
            tooltip: {
              position: 'top',
              formatter: (p: any) => {
                const [xi, yi, val] = p.value || [0, 0, 0];
                return `${xLabels[xi] || xi} → ${yLabels[yi] || yi}: ${val}`;
              },
            },
            grid: { left: 54, right: 16, top: 16, bottom: 28 },
            xAxis: { type: 'category', data: xLabels, axisLabel: { color: theme.muted, fontSize: 10 } },
            yAxis: { type: 'category', data: yLabels, axisLabel: { color: theme.muted, fontSize: 10 } },
            visualMap: {
              min: 0,
              max: maxV,
              show: false,
              inRange: { color: [theme.grid, '#3274d9', '#73bf69', '#fade2a'] },
            },
            series: [{ type: 'heatmap', data: pts }],
          }}
        />
      </div>
    );
  }

  // 7. CANDLESTICK PANEL (uses options.fields mapping + ECharts [open, close, low, high] order)
  if (panel.panel_type === 'candlestick') {
    const fCfg = panel.options?.fields || {};
    const findFieldIdx = (explicitName?: string, pat?: RegExp, fallback = 0) => {
      if (explicitName) {
        const exact = table.columns.findIndex((c) => c.name === explicitName);
        if (exact >= 0) return exact;
      }
      if (pat) {
        const hit = table.columns.findIndex((c) => pat.test(c.name));
        if (hit >= 0) return hit;
      }
      return Math.min(table.columns.length - 1, fallback);
    };
    const xIdx = findFieldIdx(fCfg.x, /^(date|time|month|day)$/i, 0);
    const openIdx = findFieldIdx(fCfg.open, /15th|open|p15/i, 3);
    const closeIdx = findFieldIdx(fCfg.close, /85th|close|p85/i, 4);
    const lowIdx = findFieldIdx(fCfg.low, /min|low/i, 2);
    const highIdx = findFieldIdx(fCfg.high, /max|high/i, 1);

    const cats = table.rows.map((r) => {
      const v = r[xIdx];
      return typeof v === 'number' && v > 1_000_000_000_000
        ? new Date(v).toLocaleDateString()
        : String(v ?? '');
    });
    const seriesData = table.rows.map((r) => [
      Number(r[openIdx] ?? 0),
      Number(r[closeIdx] ?? 0),
      Number(r[lowIdx] ?? 0),
      Number(r[highIdx] ?? 0),
    ]);
    return (
      <div class={panelCls} style={gridStyle}>
        <PanelHeader
          title={title}
          description={panel.description}
          timeFrom={panel.time_from}
          lang={lang}
          infoOpen={infoOpen}
          alignLeft={popoverAlignLeft}
          onToggleInfo={() => setInfoOpen((v) => !v)}
        />
        <EChart
          height={chartHeight}
          option={{
            tooltip: { trigger: 'axis' },
            grid: { left: 52, right: 18, top: 24, bottom: 28 },
            xAxis: { type: 'category', data: cats, axisLabel: { color: theme.muted, fontSize: 10 } },
            yAxis: {
              type: 'value',
              scale: true,
              axisLabel: { color: theme.muted },
              splitLine: { lineStyle: { color: theme.grid } },
            },
            series: [
              {
                type: 'candlestick',
                itemStyle: { color: '#73bf69', color0: '#5794f2', borderColor: '#73bf69', borderColor0: '#5794f2' },
                data: seriesData,
              },
            ],
          }}
        />
      </div>
    );
  }

  // 8. GEOMAP PANEL (renders track polylines + ALL labeled city/location pins)
  if (panel.panel_type === 'geomap') {
    const polylines: [number, number][][] = [];
    const pins: OsmPin[] = [];
    const layers = Array.isArray(panel.options?.layers) ? panel.options.layers : [];

    dataFrames.forEach((f, fi) => {
      const latIdx = f.columns.findIndex((c) => c.name.toLowerCase().includes('lat'));
      const lonIdx = f.columns.findIndex((c) => c.name.toLowerCase().includes('lon'));
      if (latIdx < 0 || lonIdx < 0) return;

      const lblIdx = f.columns.findIndex(
        (c, idx) => idx !== latIdx && idx !== lonIdx && c.kind === 'string'
      );
      const pts: [number, number][] = [];
      for (let r = 0; r < f.row_count; r++) {
        const lat = Number(f.cols[latIdx]?.[r]);
        const lon = Number(f.cols[lonIdx]?.[r]);
        if (Number.isFinite(lat) && Number.isFinite(lon)) {
          pts.push([lat, lon]);
        }
      }
      if (!pts.length) return;

      const layerType = layers[fi]?.type || '';
      const isTrack =
        layerType === 'route' ||
        layerType === 'geojson' ||
        (lblIdx < 0 && f.row_count > 60) ||
        f.row_count > 500;

      if (isTrack) {
        const stride = pts.length > 6000 ? Math.ceil(pts.length / 6000) : 1;
        polylines.push(stride > 1 ? pts.filter((_, i) => i % stride === 0) : pts);
      } else {
        for (let r = 0; r < f.row_count; r++) {
          const lat = Number(f.cols[latIdx]?.[r]);
          const lon = Number(f.cols[lonIdx]?.[r]);
          if (!Number.isFinite(lat) || !Number.isFinite(lon)) continue;
          const rawLbl = lblIdx >= 0 ? String(f.cols[lblIdx]?.[r] ?? '') : '';
          pins.push({
            lat,
            lon,
            label: trimTrailingComma(rawLbl) || `${lat.toFixed(4)}, ${lon.toFixed(4)}`,
            color: PALETTE[fi % PALETTE.length],
            radiusPx: 6,
          });
        }
      }
    });

    const firstCenter =
      pins[0]
        ? ([pins[0].lat, pins[0].lon] as [number, number])
        : polylines[0]?.[0]
        ? polylines[0][0]
        : undefined;

    return (
      <div class={panelCls} style={gridStyle}>
        <PanelHeader
          title={title}
          description={panel.description}
          timeFrom={panel.time_from}
          lang={lang}
          infoOpen={infoOpen}
          alignLeft={popoverAlignLeft}
          onToggleInfo={() => setInfoOpen((v) => !v)}
        />
        <OsmMap
          pins={pins}
          polylines={polylines}
          center={firstCenter}
          height={chartHeight}
          fillParent
          showGcjToggle
        />
      </div>
    );
  }

  // 9. XYCHART PANEL (supports options.mapping === 'manual' & regression overlays)
  if (panel.panel_type === 'xychart') {
    const manualSeries =
      panel.options?.mapping === 'manual' && Array.isArray(panel.options?.series)
        ? panel.options.series
        : null;

    let xAxisName = '';
    const builtSeries: any[] = [];

    if (manualSeries && manualSeries.length > 0) {
      manualSeries.forEach((sOpt: any, si: number) => {
        const xName: string | undefined = sOpt?.x?.fixed || sOpt?.xField;
        const yName: string | undefined = sOpt?.y?.fixed || sOpt?.yField;
        if (!xName || !yName) return;

        // Find matching frame that has both fields, or fallback to merged table
        const frameMatch = dataFrames.find(
          (f) => f.columns.some((c) => c.name === xName) && f.columns.some((c) => c.name === yName)
        );
        let pts: [number, number][] = [];
        let yFc: ResolvedFieldConfig;
        if (frameMatch) {
          const xi = frameMatch.columns.findIndex((c) => c.name === xName);
          const yi = frameMatch.columns.findIndex((c) => c.name === yName);
          yFc = resolveFieldConfig(panel, frameMatch.columns[yi], vars, dynamicConfig);
          if (!xAxisName) {
            const xFc = resolveFieldConfig(panel, frameMatch.columns[xi], vars, dynamicConfig);
            xAxisName = resolveColLabel(xFc, xName, lang);
          }
          for (let r = 0; r < frameMatch.row_count; r++) {
            const xv = frameMatch.cols[xi]?.[r];
            const yv = frameMatch.cols[yi]?.[r];
            if (xv != null && yv != null) pts.push([Number(xv), Number(yv)]);
          }
        } else {
          const xi = table.columns.findIndex((c) => c.name === xName);
          const yi = table.columns.findIndex((c) => c.name === yName);
          if (xi < 0 || yi < 0) return;
          yFc = colConfigs[yi];
          if (!xAxisName) xAxisName = resolveColLabel(colConfigs[xi], xName, lang);
          for (const r of table.rows) {
            if (r[xi] != null && r[yi] != null) pts.push([Number(r[xi]), Number(r[yi])]);
          }
        }
        const isLine = Boolean(sOpt?.showLine) || /trend|reg|curve|linear/i.test(yName);
        if (isLine) pts.sort((a, b) => a[0] - b[0]);
        builtSeries.push({
          name: sOpt?.name ? translateGrafanaLabel(lang, sOpt.name) : resolveColLabel(yFc, yName, lang),
          type: isLine ? 'line' : 'scatter',
          showSymbol: !isLine,
          symbolSize: isLine ? 0 : 6,
          lineStyle: isLine ? { width: 2 } : undefined,
          itemStyle: { color: yFc.color || PALETTE[si % PALETTE.length], opacity: isLine ? 1 : 0.78 },
          data: pts,
        });
      });
    }

    if (builtSeries.length === 0) {
      dataFrames.forEach((f, fi) => {
        const numCols = f.columns
          .map((c, idx) => ({ ...c, idx, fc: resolveFieldConfig(panel, c, vars, dynamicConfig) }))
          .filter((c) => c.kind === 'number' && !c.fc.hidden);
        if (numCols.length < 2) return;
        const xCol = numCols[0];
        if (!xAxisName) xAxisName = resolveColLabel(xCol.fc, xCol.name, lang);
        numCols.slice(1).forEach((yc, si) => {
          const pts: [number, number][] = [];
          for (let r = 0; r < f.row_count; r++) {
            const xv = f.cols[xCol.idx]?.[r];
            const yv = f.cols[yc.idx]?.[r];
            if (xv != null && yv != null) pts.push([Number(xv), Number(yv)]);
          }
          const isLine = fi > 0 && /trend|reg|curve|est|fit/i.test(yc.name);
          if (isLine) pts.sort((a, b) => a[0] - b[0]);
          builtSeries.push({
            name: resolveColLabel(yc.fc, yc.name, lang),
            type: isLine ? 'line' : 'scatter',
            showSymbol: !isLine,
            symbolSize: isLine ? 0 : 6,
            itemStyle: {
              color: yc.fc.color || PALETTE[(fi + si) % PALETTE.length],
              opacity: isLine ? 1 : 0.78,
            },
            data: pts,
          });
        });
      });
    }

    return (
      <div class={panelCls} style={gridStyle}>
        <PanelHeader
          title={title}
          description={panel.description}
          timeFrom={panel.time_from}
          lang={lang}
          infoOpen={infoOpen}
          alignLeft={popoverAlignLeft}
          onToggleInfo={() => setInfoOpen((v) => !v)}
        />
        {builtSeries.length > 0 ? (
          <EChart
            height={chartHeight}
            option={{
              tooltip: { trigger: 'item' },
              legend: { type: 'scroll', top: 2, textStyle: { color: theme.text, fontSize: 11 } },
              grid: { left: 54, right: 20, top: 38, bottom: 28 },
              xAxis: {
                type: 'value',
                name: xAxisName,
                scale: true,
                axisLabel: { color: theme.muted, hideOverlap: true },
                splitLine: { lineStyle: { color: theme.grid } },
              },
              yAxis: {
                type: 'value',
                scale: true,
                axisLabel: { color: theme.muted, hideOverlap: true },
                splitLine: { lineStyle: { color: theme.grid } },
              },
              series: builtSeries,
            }}
          />
        ) : (
          <div class="is-size-7 has-text-grey has-text-centered py-5">{t(lang, 'common.no_data')}</div>
        )}
      </div>
    );
  }

  // 10. TIMESERIES, HISTOGRAM & BARCHART PANELS
  if (panel.panel_type === 'timeseries' || panel.panel_type === 'barchart' || panel.panel_type === 'histogram') {
    const trIds = new Set((panel.transformations || []).map((tr: any) => tr?.id));
    const useMergedTable =
      dataFrames.length <= 1 ||
      panel.panel_type === 'barchart' ||
      trIds.has('joinByField') ||
      trIds.has('seriesToColumns') ||
      trIds.has('calculateField') ||
      trIds.has('reduce');

    const chartType = panel.panel_type === 'barchart' || panel.panel_type === 'histogram' ? 'bar' : 'line';

    interface SeriesCandidate {
      name: string;
      fc: ResolvedFieldConfig;
      points: any[];
      isTimeX: boolean;
    }

    const candidates: SeriesCandidate[] = [];
    let anyTimeX = false;
    let catLabels: string[] = [];

    if (useMergedTable) {
      const timeIdx = table.columns.findIndex((c) => c.kind === 'time');
      const catIdx = timeIdx >= 0 ? timeIdx : 0;
      const isTimeX = timeIdx >= 0;
      anyTimeX = isTimeX;
      const stride = table.rows.length > 2500 ? Math.ceil(table.rows.length / 2500) : 1;
      const sampledRows = stride > 1 ? table.rows.filter((_, idx) => idx % stride === 0) : table.rows;
      if (!isTimeX) {
        catLabels = sampledRows.map((r) => trimTrailingComma(String(r[catIdx] ?? '')));
      }
      const valCols = table.columns
        .map((c, idx) => ({ ...c, idx, fc: colConfigs[idx] }))
        .filter((c) => c.idx !== catIdx && c.kind === 'number' && !c.fc.hidden);
      for (const vc of valCols) {
        candidates.push({
          name: resolveColLabel(vc.fc, vc.name, lang),
          fc: vc.fc,
          isTimeX,
          points: isTimeX
            ? sampledRows.map((r) => [r[catIdx], r[vc.idx]])
            : sampledRows.map((r) => r[vc.idx]),
        });
      }
    } else {
      for (const f of dataFrames) {
        let xIdx = f.columns.findIndex((c) => c.kind === 'time');
        if (xIdx < 0) {
          xIdx = f.columns.findIndex((c) => /^(time|ts|date|series_id)$/i.test(c.name));
        }
        const isTimeX = xIdx >= 0;
        if (isTimeX) anyTimeX = true;
        else {
          xIdx = 0;
          if (!catLabels.length) {
            catLabels = Array.from({ length: f.row_count }, (_, r) =>
              trimTrailingComma(String(f.cols[xIdx]?.[r] ?? ''))
            );
          }
        }
        const stride = f.row_count > 2500 ? Math.ceil(f.row_count / 2500) : 1;
        for (let ci = 0; ci < f.columns.length; ci++) {
          if (ci === xIdx) continue;
          const col = f.columns[ci];
          if (col.kind !== 'number') continue;
          const fc = resolveFieldConfig(panel, col, vars, dynamicConfig);
          if (fc.hidden) continue;
          const points: any[] = [];
          for (let r = 0; r < f.row_count; r += stride) {
            points.push(isTimeX ? [f.cols[xIdx]?.[r], f.cols[ci]?.[r]] : f.cols[ci]?.[r]);
          }
          candidates.push({
            name: resolveColLabel(fc, col.name, lang),
            fc,
            isTimeX,
            points,
          });
        }
      }
    }

    // Dual Y-axis detection (explicit right placement OR multiple distinct units)
    const explicitRight = candidates.some((c) => c.fc.axisPlacement === 'right');
    const distinctUnits = Array.from(
      new Set(candidates.map((c) => c.fc.unit).filter((u): u is string => Boolean(u)))
    );
    const primaryUnit = distinctUnits[0];
    const hasRightAxis = explicitRight || (anyTimeX && distinctUnits.length > 1);

    const markLineData = (dynamicConfig.thresholds?.steps || [])
      .filter((s) => s.value != null)
      .map((s) => ({
        yAxis: s.value,
        lineStyle: { color: mapGrafanaColorName(s.color) || '#ff9830', type: 'dashed' },
      }));

    const series = candidates.map((cand, si) => {
      const useRight =
        cand.fc.axisPlacement === 'right' ||
        (!explicitRight && hasRightAxis && cand.fc.unit && cand.fc.unit !== primaryUnit);
      const lineColor = cand.fc.color || chartPalette[si % chartPalette.length];
      const sType = cand.fc.drawStyle === 'bars' ? 'bar' : chartType;
      return {
        name: cand.name,
        type: sType,
        yAxisIndex: useRight ? 1 : 0,
        connectNulls: true,
        showSymbol: cand.fc.showPoints === 'always',
        symbolSize: cand.fc.showPoints === 'always' ? 4 : 3,
        smooth: false,
        lineStyle: {
          width: cand.fc.lineWidth ?? 1.6,
          type: cand.fc.lineStyle === 'dashed' ? 'dashed' : 'solid',
        },
        areaStyle:
          cand.fc.fillOpacity && cand.fc.fillOpacity > 0
            ? { opacity: Math.min(0.65, cand.fc.fillOpacity / 100) }
            : undefined,
        itemStyle: { color: lineColor },
        data: cand.points,
        ...(si === 0 && markLineData.length > 0 ? { markLine: { silent: true, data: markLineData } } : {}),
      };
    });

    const leftAxis = {
      type: 'value',
      scale: true,
      name: candidates.find((c) => c.fc.axisPlacement !== 'right')?.fc.axisLabel,
      axisLabel: { color: theme.muted, fontSize: 10, hideOverlap: true },
      splitLine: { lineStyle: { color: theme.grid } },
    };
    const rightAxis = {
      type: 'value',
      scale: true,
      position: 'right',
      name: candidates.find((c) => c.fc.axisPlacement === 'right')?.fc.axisLabel,
      axisLabel: { color: theme.muted, fontSize: 10, hideOverlap: true },
      splitLine: { show: false },
    };

    return (
      <div class={panelCls} style={gridStyle}>
        <PanelHeader
          title={title}
          description={panel.description}
          timeFrom={panel.time_from}
          lang={lang}
          infoOpen={infoOpen}
          alignLeft={popoverAlignLeft}
          onToggleInfo={() => setInfoOpen((v) => !v)}
        />
        <EChart
          height={chartHeight}
          onHoverTimeMs={anyTimeX ? onHoverTimeMs : undefined}
          option={{
            tooltip: { trigger: 'axis' },
            legend: { type: 'scroll', top: 2, textStyle: { color: theme.text, fontSize: 11 } },
            grid: { left: 52, right: hasRightAxis ? 48 : 18, top: 38, bottom: 28 },
            xAxis: anyTimeX
              ? {
                  type: 'time',
                  axisLabel: { color: theme.muted, fontSize: 10, hideOverlap: true },
                  splitLine: { show: false },
                }
              : {
                  type: 'category',
                  data: catLabels,
                  axisLabel: { color: theme.muted, fontSize: 10, hideOverlap: true },
                },
            yAxis: hasRightAxis ? [leftAxis, rightAxis] : leftAxis,
            series,
          }}
        />
      </div>
    );
  }

  // 11. TABLE PANEL
  const visibleCols = useMemo(
    () =>
      table.columns
        .map((c, idx) => ({ c, idx, fc: colConfigs[idx] }))
        .filter(({ fc }) => !fc.hidden),
    [table.columns, colConfigs]
  );

  const displayRows = useMemo(() => {
    if (sortCol == null || sortCol >= table.columns.length) return table.rows;
    return [...table.rows].sort((a, b) => {
      const va = a[sortCol];
      const vb = b[sortCol];
      if (va == null && vb == null) return 0;
      if (va == null) return 1;
      if (vb == null) return -1;
      const cmp =
        typeof va === 'number' && typeof vb === 'number'
          ? va - vb
          : String(va).localeCompare(String(vb));
      return sortAsc ? cmp : -cmp;
    });
  }, [table.rows, sortCol, sortAsc]);

  const driveIdCol = table.columns.findIndex((c) => {
    const n = c.name.toLowerCase();
    return n === 'drive_id' || (dashUid === 'Y8upc6ZRk' && n === 'id');
  });
  const chargeIdCol = table.columns.findIndex((c) => {
    const n = c.name.toLowerCase();
    return n === 'charging_process_id' || (dashUid === 'TSmNYvRRk' && n === 'id');
  });

  function handleDataLinkClick(e: Event, href: string, row: any[]) {
    e.preventDefault();
    if (href.includes('geo-fences')) {
      onOpenGeofenceLink?.(href);
      return;
    }
    const dashMatch = /\/d\/([a-zA-Z0-9_-]+)/.exec(href);
    if (dashMatch && onOpenDashboard) {
      onOpenDashboard(dashMatch[1]);
      return;
    }
    const did = driveIdCol >= 0 ? Number(row[driveIdCol]) : NaN;
    if (href.includes('drive') && Number.isFinite(did) && did > 0 && onOpenDrive) {
      onOpenDrive(did);
      return;
    }
    const chid = chargeIdCol >= 0 ? Number(row[chargeIdCol]) : NaN;
    if (href.includes('charge') && Number.isFinite(chid) && chid > 0 && onOpenCharge) {
      onOpenCharge(chid);
      return;
    }
    window.open(href, '_blank', 'noopener,noreferrer');
  }

  return (
    <div class={panelCls} style={gridStyle}>
      <PanelHeader
        title={title}
        description={panel.description}
        timeFrom={panel.time_from}
        lang={lang}
        infoOpen={infoOpen}
        alignLeft={popoverAlignLeft}
        onToggleInfo={() => setInfoOpen((v) => !v)}
      />
      <div class="gf-table-wrap" tabIndex={0}>
        <table class="table is-narrow is-striped is-hoverable is-fullwidth is-size-7 tm-resp-table">
          <thead>
            <tr>
              {visibleCols.map(({ c, idx, fc }) => {
                const headerLabel = resolveColLabel(fc, c.name, lang);
                return (
                  <th
                    key={c.name}
                    style={{
                      cursor: 'pointer',
                      whiteSpace: 'nowrap',
                      textAlign: (fc.align as any) || undefined,
                      ...(fc.minWidth ? { minWidth: `${fc.minWidth}px` } : {}),
                    }}
                    onClick={() => {
                      if (sortCol === idx) setSortAsc((a) => !a);
                      else {
                        setSortCol(idx);
                        setSortAsc(false);
                      }
                    }}
                  >
                    {headerLabel} {sortCol === idx ? (sortAsc ? '▲' : '▼') : ''}
                  </th>
                );
              })}
              {(driveIdCol >= 0 || chargeIdCol >= 0) && <th />}
            </tr>
          </thead>
          <tbody>
            {displayRows.length === 0 && (
              <tr>
                <td colSpan={visibleCols.length + 1} class="has-text-centered has-text-grey py-4">
                  {t(lang, 'common.no_rows')}
                </td>
              </tr>
            )}
            {displayRows.slice(0, 300).map((row, rIdx) => {
              const did = driveIdCol >= 0 ? Number(row[driveIdCol]) : null;
              const chid = chargeIdCol >= 0 ? Number(row[chargeIdCol]) : null;
              return (
                <tr key={rIdx}>
                  {visibleCols.map(({ c, idx, fc }) => {
                    const cell = row[idx];
                    const inferredUnit =
                      fc.unit ||
                      (c.kind === 'time' ||
                      (typeof cell === 'number' && c.name.endsWith('_ts') && cell > 1_000_000_000_000)
                        ? 'dateTimeAsLocal'
                        : undefined);
                    const mapped = applyValueMappings(cell, fc.mappings);
                    const rawText =
                      mapped?.color === 'transparent' && mapped.text === ''
                        ? ''
                        : formatGrafanaValue(cell, inferredUnit, fc.decimals, settings, fc.mappings);
                    const text = trimTrailingComma(translateGrafanaLabel(lang, rawText));
                    const textColor =
                      mapped?.color && mapped.color !== 'transparent'
                        ? mapped.color
                        : fc.cellColorText
                        ? resolveGrafanaThresholdColor(cell, fc.thresholds)
                        : undefined;
                    const label = resolveColLabel(fc, c.name, lang);
                    const linkDef = fc.links?.[0];
                    const linkHref = linkDef?.url
                      ? resolveDataLinkUrl(String(linkDef.url), row, table.columns, cell, vars, dashUid)
                      : null;

                    let gaugePct: number | null = null;
                    if (fc.cellGaugeMode && typeof cell === 'number' && Number.isFinite(cell)) {
                      const gmin = fc.min ?? 0;
                      const gmax = fc.max ?? 100;
                      if (gmax > gmin) {
                        gaugePct = Math.max(0, Math.min(100, ((cell - gmin) / (gmax - gmin)) * 100));
                      }
                    }

                    return (
                      <td
                        key={c.name}
                        data-label={label || undefined}
                        class="is-tabular"
                        style={{
                          textAlign: (fc.align as any) || undefined,
                          ...(textColor ? { color: textColor, fontWeight: 600 } : {}),
                        }}
                      >
                        {gaugePct !== null ? (
                          <div class="gf-cell-gauge">
                            <div class="gf-cell-gauge-track">
                              <div
                                class="gf-cell-gauge-fill"
                                style={{
                                  width: `${gaugePct.toFixed(1)}%`,
                                  backgroundColor:
                                    resolveGrafanaThresholdColor(cell, fc.thresholds) || '#5794f2',
                                }}
                              />
                            </div>
                            <span>{text}</span>
                          </div>
                        ) : linkHref ? (
                          <a
                            href={linkHref}
                            class="has-text-link"
                            title={linkDef?.title || text}
                            onClick={(e) => handleDataLinkClick(e, linkHref, row)}
                          >
                            {text || t(lang, 'common.detail')}
                          </a>
                        ) : (
                          text
                        )}
                      </td>
                    );
                  })}
                  {(driveIdCol >= 0 || chargeIdCol >= 0) && (
                    <td style={{ whiteSpace: 'nowrap' }}>
                      {did != null && Number.isFinite(did) && did > 0 && onOpenDrive && (
                        <button
                          type="button"
                          class="button is-small is-link is-light"
                          onClick={() => onOpenDrive(did)}
                        >
                          {t(lang, 'common.detail')}
                        </button>
                      )}
                      {chid != null && Number.isFinite(chid) && chid > 0 && onOpenCharge && (
                        <button
                          type="button"
                          class="button is-small is-success is-light ml-1"
                          onClick={() => onOpenCharge(chid)}
                        >
                          {t(lang, 'common.detail')}
                        </button>
                      )}
                    </td>
                  )}
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </div>
  );
}
