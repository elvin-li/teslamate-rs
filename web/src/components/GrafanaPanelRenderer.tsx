import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import { ComponentChildren } from 'preact';
import type { GlobalSettings, NormalizedPanel, PanelQueryResult } from '../lib/api';
import {
  applyGrafanaTransformations,
  formatGrafanaValue,
  resolveGrafanaThresholdColor,
  TableRowFrame,
} from '../lib/grafanaTransforms';
import { OsmMap, StateTimelinePanel } from './GrafanaWidgets';

const PALETTE = ['#5794f2', '#73bf69', '#ff9830', '#fade2a', '#b877d9', '#f2495c', '#56a64b', '#8ab8ff'];

function LazyEChart({
  option,
  height,
  onHoverTimeMs,
}: {
  option: any;
  height: number;
  onHoverTimeMs?: (tsMs: number | null) => void;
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
      <div style={{ height: `${height}px`, display: 'flex', alignItems: 'center', justifyContent: 'center' }} class="is-size-7 has-text-grey">
        Loading chart…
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
    muted: isDark ? '#9295a6' : '#6b7280',
    grid: isDark ? 'rgba(204,204,220,0.12)' : 'rgba(36,41,46,0.1)',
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
  onOpenDrive?: (id: number) => void;
  onOpenCharge?: (id: number) => void;
  onHoverTimeMs?: (tsMs: number | null) => void;
}

function renderInlineTextNodes(line: string, keyPrefix: string): ComponentChildren[] {
  const tokens: ComponentChildren[] = [];
  // Safe tokenizer for markdown **bold**, [label](https://...), and literal <a href="...">label</a>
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

export function GrafanaPanelRenderer({
  panel,
  result,
  settings,
  vars,
  dashUid,
  onOpenDrive,
  onOpenCharge,
  onHoverTimeMs,
}: Props) {
  const hostRef = useRef<HTMLDivElement>(null);
  const [visible, setVisible] = useState(false);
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
      { rootMargin: '250px' }
    );
    io.observe(el);
    return () => io.disconnect();
  }, [visible]);

  const transformed = useMemo(() => {
    const frames = result?.frames || [];
    return applyGrafanaTransformations(frames, panel.transformations);
  }, [result, panel.transformations]);

  const title = replaceTitleVars(panel.title || '', vars);
  const gridStyle = {
    gridColumn: `${(panel.grid_pos?.x ?? 0) + 1} / span ${Math.min(24, Math.max(1, panel.grid_pos?.w ?? 12))}`,
    gridRowEnd: `span ${Math.max(2, panel.grid_pos?.h ?? 6)}`,
  };
  const chartHeight = Math.max(130, (panel.grid_pos?.h ?? 7) * 34 - 46);

  if (panel.panel_type === 'text') {
    const content = String(panel.options?.content || '');
    return (
      <div ref={hostRef} class="gf-panel" style={gridStyle}>
        {title && <div class="gf-panel-title">{title}</div>}
        <div class="content is-small" style={{ overflowY: 'auto', lineHeight: 1.45 }}>
          {renderSafeGrafanaText(content)}
        </div>
      </div>
    );
  }

  if (result?.error && (!result.frames || result.frames.every((f) => f.row_count === 0))) {
    return (
      <div ref={hostRef} class="gf-panel" style={gridStyle}>
        {title && <div class="gf-panel-title">{title}</div>}
        <div class="is-size-7 has-text-grey has-text-centered p-3">
          {result.error.includes('pg_stat_statements')
            ? 'pg_stat_statements extension is not enabled on PostgreSQL.'
            : result.error}
        </div>
      </div>
    );
  }

  const table: TableRowFrame = transformed.table;
  const defaults = panel.field_config?.defaults || {};
  const unit: string | undefined = defaults.unit;
  const decimals: number | undefined = defaults.decimals;

  // 1. STAT PANEL
  if (panel.panel_type === 'stat') {
    const row = table.rows[table.rows.length - 1] || [];
    // Pick last non-time column, or col 0
    let valCol = table.columns.findIndex((c) => c.kind !== 'time');
    if (valCol < 0) valCol = 0;
    const rawVal = row[valCol];
    const color = resolveGrafanaThresholdColor(rawVal, panel.field_config);
    const display =
      rawVal == null || rawVal === ''
        ? panel.options?.textMode === 'value' || table.rows.length === 0
          ? defaults.noValue || '—'
          : '—'
        : formatGrafanaValue(rawVal, unit, decimals, settings);

    return (
      <div ref={hostRef} class="gf-panel is-justify-content-space-between" style={gridStyle}>
        {title && <div class="gf-panel-title">{title}</div>}
        <div class="has-text-centered is-flex-grow-1 is-flex is-flex-direction-column is-justify-content-center">
          <div
            class="gf-stat-value"
            style={{
              fontSize: 'clamp(0.95rem, 1.45vw, 1.4rem)',
              wordBreak: 'break-word',
              ...(color ? { color } : {}),
            }}
          >
            {display}
          </div>
          {panel.description && (
            <div class="is-size-7 has-text-grey mt-1 is-truncated" title={panel.description}>
              {panel.description}
            </div>
          )}
        </div>
      </div>
    );
  }

  // 2. GAUGE PANEL
  if (panel.panel_type === 'gauge') {
    const row = table.rows[table.rows.length - 1] || [];
    let valCol = table.columns.findIndex((c) => c.kind === 'number');
    if (valCol < 0) valCol = 0;
    const rawVal = row[valCol];
    const num = rawVal == null ? null : Number(rawVal);
    const min = Number(defaults.min ?? 0);
    const max = Number(defaults.max ?? (unit === 'percent' ? 100 : 100));
    const color = resolveGrafanaThresholdColor(num, panel.field_config) || '#73bf69';
    return (
      <div ref={hostRef} class="gf-panel" style={gridStyle}>
        {title && <div class="gf-panel-title">{title}</div>}
        {visible && (
          <LazyEChart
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
                    color: num == null ? theme.muted : theme.text,
                    formatter: num == null ? '—' : formatGrafanaValue(num, unit, decimals, settings),
                  },
                  data: [{ value: num == null ? min : Number(num.toFixed(1)) }],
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
    const valIdx = table.columns.findIndex((c) => c.kind === 'number');
    const items = table.rows.slice(0, 25).map((r, idx) => ({
      label: labelIdx >= 0 ? String(r[labelIdx] ?? `#${idx + 1}`) : `#${idx + 1}`,
      val: Number(r[valIdx >= 0 ? valIdx : 0] ?? 0),
    }));
    const max = Math.max(1e-6, ...items.map((x) => x.val));
    return (
      <div ref={hostRef} class="gf-panel" style={gridStyle}>
        {title && <div class="gf-panel-title">{title}</div>}
        <div class="gf-table-wrap is-size-7" style={{ display: 'flex', flexDirection: 'column', gap: '0.45rem' }}>
          {items.length === 0 && <div class="has-text-grey has-text-centered py-4">No data</div>}
          {items.map((it, idx) => (
            <div key={idx}>
              <div class="is-flex is-justify-content-space-between mb-1">
                <span class="is-truncated">{it.label}</span>
                <strong class="is-tabular">{formatGrafanaValue(it.val, unit, decimals, settings)}</strong>
              </div>
              <progress class="progress is-small is-link mb-0" value={it.val} max={max} />
            </div>
          ))}
        </div>
      </div>
    );
  }

  // 4. STATE TIMELINE PANEL
  if (panel.panel_type === 'state-timeline') {
    const timeIdx = table.columns.findIndex((c) => c.kind === 'time');
    const stIdx = table.columns.findIndex((c, i) => i !== timeIdx);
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
        <StateTimelinePanel title={title || 'States'} spans={spans} />
      </div>
    );
  }

  // 5. PIECHART PANEL
  if (panel.panel_type === 'piechart') {
    const strIdx = table.columns.findIndex((c) => c.kind === 'string');
    const numIdx = table.columns.findIndex((c) => c.kind === 'number');
    let pieData: { name: string; value: number }[] = [];
    if (table.rows.length === 1 && table.columns.filter((c) => c.kind === 'number').length > 1) {
      // Grafana wide single-row multi-column pie
      pieData = table.columns
        .map((c, ci) => ({ name: c.name, value: Number(table.rows[0][ci] ?? 0) }))
        .filter((x) => !Number.isNaN(x.value));
    } else {
      pieData = table.rows.map((r, i) => ({
        name: strIdx >= 0 ? String(r[strIdx] ?? `#${i + 1}`) : `#${i + 1}`,
        value: Number(r[numIdx >= 0 ? numIdx : 0] ?? 0),
      }));
    }
    return (
      <div ref={hostRef} class="gf-panel" style={gridStyle}>
        {title && <div class="gf-panel-title">{title}</div>}
        {visible && (
          <LazyEChart
            height={chartHeight}
            option={{
              tooltip: { trigger: 'item', formatter: '{b}: {c} ({d}%)' },
              legend: { bottom: 0, textStyle: { color: theme.text, fontSize: 11 } },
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
    return (
      <div ref={hostRef} class="gf-panel" style={gridStyle}>
        {title && <div class="gf-panel-title">{title}</div>}
        {visible && (
          <LazyEChart
            height={chartHeight}
            option={{
              tooltip: { position: 'top' },
              grid: { left: 42, right: 16, top: 14, bottom: 26 },
              xAxis: { type: 'category', data: Array.from({ length: 24 }, (_, i) => `${i}h`), axisLabel: { color: theme.muted, fontSize: 10 } },
              yAxis: { type: 'category', data: ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'], axisLabel: { color: theme.muted, fontSize: 10 } },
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
    // Expect columns like open/close/low/high or percentiles
    const seriesData = table.rows.map((r) => [
      Number(r[1] ?? r[0] ?? 0),
      Number(r[2] ?? r[1] ?? 0),
      Number(r[3] ?? r[1] ?? 0),
      Number(r[4] ?? r[2] ?? 0),
    ]);
    return (
      <div ref={hostRef} class="gf-panel" style={gridStyle}>
        {title && <div class="gf-panel-title">{title}</div>}
        {visible && (
          <LazyEChart
            height={chartHeight}
            option={{
              tooltip: { trigger: 'axis' },
              grid: { left: 48, right: 16, top: 20, bottom: 28 },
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
      <div ref={hostRef} class="gf-panel" style={gridStyle}>
        {title && <div class="gf-panel-title">{title}</div>}
        <OsmMap
          pins={pins}
          center={pins[0] ? [pins[0].lat, pins[0].lon] : undefined}
          height={chartHeight}
          showGcjToggle
        />
      </div>
    );
  }

  // 9. XYCHART PANEL (e.g. DC Charging Curve, Consumption vs Temp/Speed)
  if (panel.panel_type === 'xychart') {
    const numCols = table.columns
      .map((c, idx) => ({ ...c, idx }))
      .filter((c) => c.kind === 'number');
    const xCol = numCols[0];
    const yCols = numCols.slice(1);
    return (
      <div ref={hostRef} class="gf-panel" style={gridStyle}>
        {title && <div class="gf-panel-title">{title}</div>}
        {visible && xCol && yCols.length > 0 && (
          <LazyEChart
            height={chartHeight}
            option={{
              tooltip: { trigger: 'item' },
              legend: { top: 0, textStyle: { color: theme.text, fontSize: 11 } },
              grid: { left: 48, right: 20, top: 30, bottom: 28 },
              xAxis: { type: 'value', name: xCol.name, scale: true, axisLabel: { color: theme.muted }, splitLine: { lineStyle: { color: theme.grid } } },
              yAxis: { type: 'value', scale: true, axisLabel: { color: theme.muted }, splitLine: { lineStyle: { color: theme.grid } } },
              series: yCols.map((yc, si) => ({
                name: yc.name,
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
      .map((c, idx) => ({ ...c, idx }))
      .filter((c) => c.idx !== catIdx && c.kind === 'number');
    const chartType = panel.panel_type === 'barchart' ? 'bar' : 'line';

    return (
      <div ref={hostRef} class="gf-panel" style={gridStyle}>
        {title && <div class="gf-panel-title">{title}</div>}
        {table.rows.length === 0 ? (
          <div style={{ height: `${chartHeight}px`, display: 'flex', alignItems: 'center', justifyContent: 'center' }} class="is-size-7 has-text-grey">
            No data in selected range
          </div>
        ) : (
          visible && (
            <LazyEChart
              height={chartHeight}
              onHoverTimeMs={isTimeX ? onHoverTimeMs : undefined}
              option={{
                tooltip: { trigger: 'axis' },
                legend: { top: 0, textStyle: { color: theme.text, fontSize: 11 } },
                grid: { left: 48, right: 22, top: 30, bottom: 26 },
                xAxis: isTimeX
                  ? { type: 'time', axisLabel: { color: theme.muted, fontSize: 10 }, splitLine: { lineStyle: { color: theme.grid } } }
                  : {
                      type: 'category',
                      data: table.rows.map((r) => String(r[catIdx] ?? '')),
                      axisLabel: { color: theme.muted, fontSize: 10 },
                    },
                yAxis: {
                  type: 'value',
                  scale: true,
                  axisLabel: { color: theme.muted, fontSize: 10 },
                  splitLine: { lineStyle: { color: theme.grid } },
                },
                series: valCols.map((vc, si) => ({
                  name: vc.name,
                  type: chartType,
                  showSymbol: false,
                  lineStyle: { color: PALETTE[si % PALETTE.length], width: 2 },
                  itemStyle: { color: PALETTE[si % PALETTE.length] },
                  data: isTimeX
                    ? table.rows.map((r) => [r[catIdx], r[vc.idx]])
                    : table.rows.map((r) => r[vc.idx]),
                })),
              }}
            />
          )
        )}
      </div>
    );
  }

  // 11. TABLE PANEL (with sticky headers, sorting, & Drive/Charge Detail drill-down links)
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
    return n === 'charging_process_id' || (dashUid === 'bh1_X5fWz' && n === 'id');
  });

  return (
    <div ref={hostRef} class="gf-panel" style={gridStyle}>
      {title && <div class="gf-panel-title">{title}</div>}
      <div class="gf-table-wrap" tabIndex={0}>
        <table class="table is-narrow is-striped is-hoverable is-fullwidth is-size-7 tm-resp-table">
          <thead>
            <tr>
              {table.columns.map((c, ci) => (
                <th
                  key={c.name}
                  style={{ cursor: 'pointer', whiteSpace: 'nowrap' }}
                  onClick={() => {
                    if (sortCol === ci) setSortAsc((a) => !a);
                    else {
                      setSortCol(ci);
                      setSortAsc(false);
                    }
                  }}
                >
                  {c.name} {sortCol === ci ? (sortAsc ? '▲' : '▼') : ''}
                </th>
              ))}
              {(driveIdCol >= 0 || chargeIdCol >= 0) && <th />}
            </tr>
          </thead>
          <tbody>
            {displayRows.length === 0 && (
              <tr>
                <td colSpan={table.columns.length + 1} class="has-text-centered has-text-grey py-4">
                  No rows
                </td>
              </tr>
            )}
            {displayRows.slice(0, 300).map((row, rIdx) => {
              const did = driveIdCol >= 0 ? Number(row[driveIdCol]) : null;
              const chid = chargeIdCol >= 0 ? Number(row[chargeIdCol]) : null;
              return (
                <tr key={rIdx}>
                  {row.map((cell, ci) => {
                    const colDef = table.columns[ci];
                    let text: string;
                    if (cell == null) {
                      text = '—';
                    } else if (colDef?.kind === 'time' || (typeof cell === 'number' && colDef?.name.endsWith('_ts') && cell > 1_000_000_000_000)) {
                      text = new Date(Number(cell)).toLocaleString();
                    } else if (typeof cell === 'number') {
                      text = Number.isInteger(cell) ? cell.toLocaleString() : cell.toFixed(2);
                    } else {
                      text = String(cell);
                    }
                    return (
                      <td key={ci} data-label={colDef?.name || ''} class="is-tabular">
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
                          Detail
                        </button>
                      )}
                      {chid != null && Number.isFinite(chid) && chid > 0 && onOpenCharge && (
                        <button
                          type="button"
                          class="button is-small is-success is-light ml-1"
                          onClick={() => onOpenCharge(chid)}
                        >
                          Detail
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
