import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import { ComponentChildren } from 'preact';
import type { GlobalSettings, NormalizedPanel, PanelQueryResult } from '../lib/api';
import {
  applyGrafanaTransformations,
  DynamicPanelConfig,
  formatGrafanaValue,
  reduceColumnValues,
  ResolvedFieldConfig,
  resolveFieldConfig,
  resolveGrafanaThresholdColor,
  TableColumn,
  TableRowFrame,
} from '../lib/grafanaTransforms';
import { Lang, t, translateGrafanaLabel } from '../lib/i18n';
import { OsmMap, StateTimelinePanel } from './GrafanaWidgets';

const PALETTE = ['#5794f2', '#73bf69', '#ff9830', '#fade2a', '#b877d9', '#f2495c', '#56a64b', '#8ab8ff'];

function LazyEChart({
  option,
  height,
  onHoverTimeMs,
  lang,
}: {
  option: any;
  height: number;
  onHoverTimeMs?: (tsMs: number | null) => void;
  lang: Lang;
}) {
  const [Mod, setMod] = useState<any>(null);
  useEffect(() => {
    let alive = true;
    import('./EChart').then((m) => {
      if (alive) setMod(() => m.EChart);
    });
    return () => {
      alive = false;
    };
  }, []);
  if (!Mod) {
    return (
      <div
        style={{ height: `${height}px`, display: 'flex', alignItems: 'center', justifyContent: 'center' }}
        class="is-size-7 has-text-grey"
      >
        {t(lang, 'common.loading')}
      </div>
    );
  }
  return <Mod option={option} height={height} onHoverTimeMs={onHoverTimeMs} />;
}

function useThemeColorsSync() {
  const readDark = () =>
    typeof document === 'undefined' ||
    document.documentElement.getAttribute('data-theme') !== 'light';
  const [isDark, setIsDark] = useState(readDark);
  useEffect(() => {
    const obs = new MutationObserver(() => setIsDark(readDark()));
    obs.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ['data-theme', 'data-style-theme'],
    });
    return () => obs.disconnect();
  }, []);
  return {
    isDark,
    text: isDark ? '#ccccdc' : '#24292e',
    muted: isDark ? '#9295a6' : '#57606a',
    grid: isDark ? 'rgba(204,204,220,0.12)' : 'rgba(36,41,46,0.12)',
  };
}

function replaceTitleVars(title: string, vars: Record<string, string>): string {
  return title.replace(/\$\{?([a-zA-Z0-9_]+)\}?/g, (_, k) => vars[k] ?? _);
}

interface Props {
  panel: NormalizedPanel;
  result?: PanelQueryResult;
  settings: GlobalSettings;
  vars: Record<string, string>;
  dashUid: string;
  lang: Lang;
  onOpenDrive?: (id: number) => void;
  onOpenCharge?: (id: number) => void;
  onOpenDashboard?: (uid: string) => void;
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
  infoOpen,
  alignLeft,
  onToggleInfo,
}: {
  title: string;
  description?: string | null;
  infoOpen: boolean;
  alignLeft?: boolean;
  onToggleInfo: () => void;
}) {
  const hasDesc = Boolean(description && description.trim().length > 0);
  if (!title && !hasDesc) return null;
  return (
    <div class="gf-panel-head">
      {title ? <div class="gf-panel-title">{title}</div> : <div />}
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
      // ignore bad pattern
    }
  }

  if (reduceFieldsPat === '/.*/') {
    const nonTime = visible.filter(({ c }) => c.kind !== 'time');
    if (nonTime.length > 0) return nonTime.map((x) => x.idx);
  }

  // Default: all numeric non-time columns, or fall back to non-time columns
  const numericCols = visible.filter(({ c }) => c.kind === 'number');
  if (numericCols.length > 0) return numericCols.map((x) => x.idx);
  const nonTime = visible.filter(({ c }) => c.kind !== 'time');
  return nonTime.length > 0 ? nonTime.map((x) => x.idx) : visible.slice(0, 1).map((x) => x.idx);
}

export function GrafanaPanelRenderer({
  panel,
  result,
  settings,
  vars,
  dashUid,
  lang,
  onOpenDrive,
  onOpenCharge,
  onOpenDashboard,
  onHoverTimeMs,
}: Props) {
  const hostRef = useRef<HTMLDivElement>(null);
  const [visible, setVisible] = useState(false);
  const [infoOpen, setInfoOpen] = useState(false);
  const [sortCol, setSortCol] = useState<number | null>(null);
  const [sortAsc, setSortAsc] = useState(false);
  const theme = useThemeColorsSync();

  useEffect(() => {
    const el = hostRef.current;
    if (!el || visible) return;
    const io = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) {
          setVisible(true);
          io.disconnect();
        }
      },
      { rootMargin: '160px' }
    );
    io.observe(el);
    return () => io.disconnect();
  }, [visible]);

  useEffect(() => {
    if (!infoOpen) return;
    const close = () => setInfoOpen(false);
    document.addEventListener('click', close);
    return () => document.removeEventListener('click', close);
  }, [infoOpen]);

  const { table, dynamicConfig }: { table: TableRowFrame; dynamicConfig: DynamicPanelConfig } =
    useMemo(() => {
      const frames = result?.frames || [];
      return applyGrafanaTransformations(frames, panel.transformations);
    }, [result, panel.transformations]);

  const colConfigs = useMemo<ResolvedFieldConfig[]>(
    () => table.columns.map((c) => resolveFieldConfig(panel, c, vars, dynamicConfig)),
    [panel, table.columns, vars, dynamicConfig]
  );

  const rawTitle = replaceTitleVars(panel.title || '', vars);
  const title = translateGrafanaLabel(lang, rawTitle);
  const gridStyle = {
    gridColumn: `${(panel.grid_pos?.x ?? 0) + 1} / span ${Math.min(24, Math.max(1, panel.grid_pos?.w ?? 12))}`,
    gridRowEnd: `span ${Math.max(2, panel.grid_pos?.h ?? 6)}`,
  };
  const chartHeight = Math.max(130, (panel.grid_pos?.h ?? 7) * 34 - 46);
  const panelCls = `gf-panel ${infoOpen ? 'is-info-open' : ''}`;
  const popoverAlignLeft = (panel.grid_pos?.x ?? 0) < 12;

  if (panel.panel_type === 'text') {
    const content = String(panel.options?.content || '');
    return (
      <div ref={hostRef} class={panelCls} style={gridStyle}>
        <PanelHeader
          title={title}
          description={panel.description}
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
      <div ref={hostRef} class={panelCls} style={gridStyle}>
        <PanelHeader
          title={title}
          description={panel.description}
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
    return (
      <div ref={hostRef} class={panelCls} style={gridStyle}>
        <PanelHeader
          title={title}
          description={panel.description}
          infoOpen={infoOpen}
          alignLeft={popoverAlignLeft}
          onToggleInfo={() => setInfoOpen((v) => !v)}
        />
        <div class="is-size-7 has-text-grey has-text-centered p-3">
          {result.error.includes('pg_stat_statements')
            ? 'pg_stat_statements extension is not enabled on PostgreSQL.'
            : result.error}
        </div>
      </div>
    );
  }

  const defaults = panel.field_config?.defaults || {};
  const calc = panel.options?.reduceOptions?.calcs?.[0] || 'lastNotNull';
  const reduceFieldsPat: string | undefined = panel.options?.reduceOptions?.fields;

  // 1. STAT PANEL (supports single & multi-field stat tiles with full reduce calcs, overrides, and mappings)
  if (panel.panel_type === 'stat') {
    const colIndices = selectTargetColumns(table.columns, colConfigs, reduceFieldsPat);
    const items = colIndices.map((idx) => {
      const col = table.columns[idx];
      const fc = colConfigs[idx];
      const rawVal = reduceColumnValues(table.rows, idx, calc);
      const display =
        rawVal == null || rawVal === ''
          ? fc.noValue || formatGrafanaValue(null, fc.unit, fc.decimals, settings, fc.mappings)
          : formatGrafanaValue(rawVal, fc.unit, fc.decimals, settings, fc.mappings);
      const colColor =
        fc.color ||
        (fc.thresholds
          ? resolveGrafanaThresholdColor(rawVal, fc.thresholds)
          : resolveGrafanaThresholdColor(rawVal, panel.field_config));
      const label = translateGrafanaLabel(lang, fc.displayName || col.name);
      return { name: label, display, color: colColor };
    });

    const showLabels = items.length > 1 || !title;

    return (
      <div ref={hostRef} class={`${panelCls} is-justify-content-space-between`} style={gridStyle}>
        <PanelHeader
          title={title}
          description={panel.description}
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
                    fontSize: items.length > 2 ? 'clamp(0.92rem, 1.2vw, 1.2rem)' : 'clamp(1rem, 1.45vw, 1.45rem)',
                    wordBreak: 'break-word',
                    ...(it.color ? { color: it.color } : {}),
                  }}
                >
                  {it.display}
                </div>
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
    const fc = colConfigs[valCol] || resolveFieldConfig(panel, { name: 'val', kind: 'number' }, vars, dynamicConfig);
    const rawVal = table.rows.length > 0 ? reduceColumnValues(table.rows, valCol, calc) : null;
    const num = rawVal == null ? null : Number(rawVal);
    const min = fc.min ?? 0;
    const max = fc.max ?? 100;
    const color =
      resolveGrafanaThresholdColor(num, fc.thresholds) ||
      resolveGrafanaThresholdColor(num, panel.field_config) ||
      '#73bf69';
    return (
      <div ref={hostRef} class={panelCls} style={gridStyle}>
        <PanelHeader
          title={title}
          description={panel.description}
          infoOpen={infoOpen}
          alignLeft={popoverAlignLeft}
          onToggleInfo={() => setInfoOpen((v) => !v)}
        />
        {visible && (
          <LazyEChart
            lang={lang}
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
        )}
      </div>
    );
  }

  // 3. BARGAUGE PANEL
  if (panel.panel_type === 'bargauge') {
    const labelIdx = table.columns.findIndex((c) => c.kind === 'string');
    let items: { label: string; val: number; fc: ResolvedFieldConfig }[] = [];
    if (labelIdx >= 0 && table.rows.length > 1) {
      const valIdx = table.columns.findIndex((c) => c.kind === 'number');
      const fc = colConfigs[valIdx >= 0 ? valIdx : 0];
      items = table.rows.slice(0, 25).map((r, idx) => ({
        label: translateGrafanaLabel(lang, String(r[labelIdx] ?? `#${idx + 1}`)),
        val: Number(r[valIdx >= 0 ? valIdx : 0] ?? 0),
        fc,
      }));
    } else {
      const targetCols = selectTargetColumns(table.columns, colConfigs, reduceFieldsPat);
      items = targetCols.map((ci) => {
        const fc = colConfigs[ci];
        const rawVal = reduceColumnValues(table.rows, ci, calc);
        return {
          label: translateGrafanaLabel(lang, fc.displayName || table.columns[ci].name),
          val: rawVal == null ? 0 : Number(rawVal),
          fc,
        };
      });
    }
    const maxVal = Math.max(
      1e-6,
      ...items.map((x) => x.fc.max ?? x.val)
    );
    return (
      <div ref={hostRef} class={panelCls} style={gridStyle}>
        <PanelHeader
          title={title}
          description={panel.description}
          infoOpen={infoOpen}
          alignLeft={popoverAlignLeft}
          onToggleInfo={() => setInfoOpen((v) => !v)}
        />
        <div class="gf-table-wrap is-size-7" style={{ display: 'flex', flexDirection: 'column', gap: '0.45rem' }}>
          {items.length === 0 && (
            <div class="has-text-grey has-text-centered py-4">{t(lang, 'common.no_data')}</div>
          )}
          {items.map((it, idx) => {
            const barMax = it.fc.max ?? maxVal;
            const barColor =
              resolveGrafanaThresholdColor(it.val, it.fc.thresholds) ||
              resolveGrafanaThresholdColor(it.val, panel.field_config);
            return (
              <div key={idx}>
                <div class="is-flex is-justify-content-space-between mb-1">
                  <span class="is-truncated">{it.label}</span>
                  <strong class="is-tabular" style={barColor ? { color: barColor } : undefined}>
                    {formatGrafanaValue(it.val, it.fc.unit, it.fc.decimals, settings, it.fc.mappings)}
                  </strong>
                </div>
                <progress class="progress is-small is-link mb-0" value={it.val} max={barMax} />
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
    const spans = [];
    for (let i = 0; i < table.rows.length; i++) {
      const t0 = Number(table.rows[i][timeIdx >= 0 ? timeIdx : 0]);
      const t1 =
        i + 1 < table.rows.length
          ? Number(table.rows[i + 1][timeIdx >= 0 ? timeIdx : 0])
          : t0 + 60_000;
      const st = String(table.rows[i][stIdx >= 0 ? stIdx : 1] ?? 'online');
      if (Number.isFinite(t0) && t1 >= t0) {
        spans.push({ state: st, start_ms: t0, end_ms: Math.max(t0 + 1000, t1) });
      }
    }
    return (
      <div ref={hostRef} style={gridStyle}>
        <StateTimelinePanel title={title || 'States'} spans={spans} lang={lang} />
      </div>
    );
  }

  // 5. PIECHART PANEL
  if (panel.panel_type === 'piechart') {
    const strIdx = table.columns.findIndex((c) => c.kind === 'string');
    const numIdx = table.columns.findIndex((c) => c.kind === 'number');
    let pieData: { name: string; value: number }[] = [];
    if (table.rows.length === 1 && table.columns.filter((c) => c.kind === 'number').length > 1) {
      pieData = table.columns
        .map((c, ci) => ({
          name: translateGrafanaLabel(lang, colConfigs[ci]?.displayName || c.name),
          value: Number(table.rows[0][ci] ?? 0),
        }))
        .filter((x) => !Number.isNaN(x.value));
    } else {
      pieData = table.rows.map((r, i) => ({
        name: strIdx >= 0 ? String(r[strIdx] ?? `#${i + 1}`) : `#${i + 1}`,
        value: Number(r[numIdx >= 0 ? numIdx : 0] ?? 0),
      }));
    }
    return (
      <div ref={hostRef} class={panelCls} style={gridStyle}>
        <PanelHeader
          title={title}
          description={panel.description}
          infoOpen={infoOpen}
          alignLeft={popoverAlignLeft}
          onToggleInfo={() => setInfoOpen((v) => !v)}
        />
        {visible && (
          <LazyEChart
            lang={lang}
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
        )}
      </div>
    );
  }

  // 6. HEATMAP PANEL
  if (panel.panel_type === 'heatmap') {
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
    const pts = Array.from(heat.entries()).map(([k, v]) => {
      const [h, wd] = k.split(':').map(Number);
      return [h, wd, Math.round(v)];
    });
    const maxV = Math.max(1, ...pts.map((p) => p[2]));
    const dayLabels =
      lang === 'zh'
        ? ['周日', '周一', '周二', '周三', '周四', '周五', '周六']
        : ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'];
    return (
      <div ref={hostRef} class={panelCls} style={gridStyle}>
        <PanelHeader
          title={title}
          description={panel.description}
          infoOpen={infoOpen}
          alignLeft={popoverAlignLeft}
          onToggleInfo={() => setInfoOpen((v) => !v)}
        />
        {visible && (
          <LazyEChart
            lang={lang}
            height={chartHeight}
            option={{
              tooltip: { position: 'top' },
              grid: { left: 44, right: 16, top: 16, bottom: 26 },
              xAxis: { type: 'category', data: Array.from({ length: 24 }, (_, i) => `${i}h`), axisLabel: { color: theme.muted, fontSize: 10 } },
              yAxis: { type: 'category', data: dayLabels, axisLabel: { color: theme.muted, fontSize: 10 } },
              visualMap: { min: 0, max: maxV, show: false, inRange: { color: [theme.grid, '#3274d9', '#73bf69', '#fade2a'] } },
              series: [{ type: 'heatmap', data: pts }],
            }}
          />
        )}
      </div>
    );
  }

  // 7. CANDLESTICK PANEL
  if (panel.panel_type === 'candlestick') {
    const xIdx = 0;
    const cats = table.rows.map((r) => {
      const v = r[xIdx];
      return typeof v === 'number' && v > 1_000_000_000_000 ? new Date(v).toLocaleDateString() : String(v);
    });
    const seriesData = table.rows.map((r) => [
      Number(r[1] ?? r[0] ?? 0),
      Number(r[2] ?? r[1] ?? 0),
      Number(r[3] ?? r[1] ?? 0),
      Number(r[4] ?? r[2] ?? 0),
    ]);
    return (
      <div ref={hostRef} class={panelCls} style={gridStyle}>
        <PanelHeader
          title={title}
          description={panel.description}
          infoOpen={infoOpen}
          alignLeft={popoverAlignLeft}
          onToggleInfo={() => setInfoOpen((v) => !v)}
        />
        {visible && (
          <LazyEChart
            lang={lang}
            height={chartHeight}
            option={{
              tooltip: { trigger: 'axis' },
              grid: { left: 52, right: 18, top: 24, bottom: 28 },
              xAxis: { type: 'category', data: cats, axisLabel: { color: theme.muted, fontSize: 10 } },
              yAxis: { type: 'value', scale: true, axisLabel: { color: theme.muted }, splitLine: { lineStyle: { color: theme.grid } } },
              series: [{ type: 'candlestick', data: seriesData }],
            }}
          />
        )}
      </div>
    );
  }

  // 8. GEOMAP PANEL (Free OSM + GCJ-02 toggle)
  if (panel.panel_type === 'geomap') {
    const latIdx = table.columns.findIndex((c) => c.name.toLowerCase().includes('lat'));
    const lonIdx = table.columns.findIndex((c) => c.name.toLowerCase().includes('lon'));
    const lblIdx = table.columns.findIndex(
      (c, idx) => idx !== latIdx && idx !== lonIdx && c.kind === 'string'
    );
    const pins =
      latIdx >= 0 && lonIdx >= 0
        ? table.rows
            .filter((r) => r[latIdx] != null && r[lonIdx] != null)
            .slice(0, 600)
            .map((r) => ({
              lat: Number(r[latIdx]),
              lon: Number(r[lonIdx]),
              label: lblIdx >= 0 ? String(r[lblIdx] ?? '') : `${Number(r[latIdx]).toFixed(4)}, ${Number(r[lonIdx]).toFixed(4)}`,
              color: '#5794f2',
            }))
        : [];
    return (
      <div ref={hostRef} class={panelCls} style={gridStyle}>
        <PanelHeader
          title={title}
          description={panel.description}
          infoOpen={infoOpen}
          alignLeft={popoverAlignLeft}
          onToggleInfo={() => setInfoOpen((v) => !v)}
        />
        <OsmMap
          pins={pins}
          center={pins[0] ? [pins[0].lat, pins[0].lon] : undefined}
          height={chartHeight}
          showGcjToggle
        />
      </div>
    );
  }

  // 9. XYCHART PANEL
  if (panel.panel_type === 'xychart') {
    const numCols = table.columns
      .map((c, idx) => ({ ...c, idx, fc: colConfigs[idx] }))
      .filter((c) => c.kind === 'number' && !c.fc.hidden);
    const xCol = numCols[0];
    const yCols = numCols.slice(1);
    return (
      <div ref={hostRef} class={panelCls} style={gridStyle}>
        <PanelHeader
          title={title}
          description={panel.description}
          infoOpen={infoOpen}
          alignLeft={popoverAlignLeft}
          onToggleInfo={() => setInfoOpen((v) => !v)}
        />
        {visible && xCol && yCols.length > 0 && (
          <LazyEChart
            lang={lang}
            height={chartHeight}
            option={{
              tooltip: { trigger: 'item' },
              legend: { type: 'scroll', top: 2, textStyle: { color: theme.text, fontSize: 11 } },
              grid: { left: 52, right: 20, top: 40, bottom: 28 },
              xAxis: { type: 'value', name: xCol.fc.displayName || xCol.name, scale: true, axisLabel: { color: theme.muted }, splitLine: { lineStyle: { color: theme.grid } } },
              yAxis: { type: 'value', scale: true, axisLabel: { color: theme.muted }, splitLine: { lineStyle: { color: theme.grid } } },
              series: yCols.map((yc, si) => ({
                name: translateGrafanaLabel(lang, yc.fc.displayName || yc.name),
                type: 'scatter',
                symbolSize: 6,
                itemStyle: { color: PALETTE[si % PALETTE.length], opacity: 0.8 },
                data: table.rows.map((r) => [r[xCol.idx], r[yc.idx]]),
              })),
            }}
          />
        )}
      </div>
    );
  }

  // 10. TIMESERIES & BARCHART PANELS
  if (panel.panel_type === 'timeseries' || panel.panel_type === 'barchart') {
    const timeIdx = table.columns.findIndex((c) => c.kind === 'time');
    const catIdx = timeIdx >= 0 ? timeIdx : 0;
    const isTimeX = timeIdx >= 0;
    const valCols = table.columns
      .map((c, idx) => ({ ...c, idx, fc: colConfigs[idx] }))
      .filter((c) => c.idx !== catIdx && c.kind === 'number' && !c.fc.hidden);
    const chartType = panel.panel_type === 'barchart' ? 'bar' : 'line';

    const stride = table.rows.length > 2500 ? Math.ceil(table.rows.length / 2500) : 1;
    const sampledRows = stride > 1 ? table.rows.filter((_, idx) => idx % stride === 0) : table.rows;

    return (
      <div ref={hostRef} class={panelCls} style={gridStyle}>
        <PanelHeader
          title={title}
          description={panel.description}
          infoOpen={infoOpen}
          alignLeft={popoverAlignLeft}
          onToggleInfo={() => setInfoOpen((v) => !v)}
        />
        {visible && (
          <LazyEChart
            lang={lang}
            height={chartHeight}
            onHoverTimeMs={isTimeX ? onHoverTimeMs : undefined}
            option={{
              tooltip: { trigger: 'axis' },
              legend: { type: 'scroll', top: 2, textStyle: { color: theme.text, fontSize: 11 } },
              grid: { left: 52, right: 18, top: 40, bottom: 28 },
              xAxis: isTimeX
                ? { type: 'time', axisLabel: { color: theme.muted, fontSize: 10 }, splitLine: { show: false } }
                : { type: 'category', data: sampledRows.map((r) => String(r[catIdx] ?? '')), axisLabel: { color: theme.muted, fontSize: 10 } },
              yAxis: {
                type: 'value',
                scale: true,
                axisLabel: { color: theme.muted, fontSize: 10 },
                splitLine: { lineStyle: { color: theme.grid } },
              },
              series: valCols.map((vc, si) => ({
                name: translateGrafanaLabel(lang, vc.fc.displayName || vc.name),
                type: chartType,
                showSymbol: false,
                smooth: false,
                lineStyle: { width: 1.6 },
                itemStyle: { color: PALETTE[si % PALETTE.length] },
                data: isTimeX
                  ? sampledRows.map((r) => [r[catIdx], r[vc.idx]])
                  : sampledRows.map((r) => r[vc.idx]),
              })),
            }}
          />
        )}
      </div>
    );
  }

  // 11. TABLE PANEL (respecting hidden columns, displayName overrides, unit/threshold formatting, & drill-down links)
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

  return (
    <div ref={hostRef} class={panelCls} style={gridStyle}>
      <PanelHeader
        title={title}
        description={panel.description}
        infoOpen={infoOpen}
        onToggleInfo={() => setInfoOpen((v) => !v)}
      />
      <div class="gf-table-wrap" tabIndex={0}>
        <table class="table is-narrow is-striped is-hoverable is-fullwidth is-size-7 tm-resp-table">
          <thead>
            <tr>
              {visibleCols.map(({ c, idx, fc }) => {
                const headerLabel = translateGrafanaLabel(lang, fc.displayName || c.name);
                return (
                  <th
                    key={c.name}
                    style={{
                      cursor: 'pointer',
                      whiteSpace: 'nowrap',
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
                      (c.kind === 'time' || (typeof cell === 'number' && c.name.endsWith('_ts') && cell > 1_000_000_000_000)
                        ? 'dateTimeAsLocal'
                        : undefined);
                    const text = formatGrafanaValue(cell, inferredUnit, fc.decimals, settings, fc.mappings);
                    const textColor = fc.cellColorText
                      ? resolveGrafanaThresholdColor(cell, fc.thresholds)
                      : undefined;
                    const label = translateGrafanaLabel(lang, fc.displayName || c.name);
                    return (
                      <td
                        key={c.name}
                        data-label={label}
                        class="is-tabular"
                        style={textColor ? { color: textColor, fontWeight: 600 } : undefined}
                      >
                        {text}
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
