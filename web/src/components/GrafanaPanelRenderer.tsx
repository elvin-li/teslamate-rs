import { useEffect, useMemo, useState } from 'preact/hooks';
import {
  applyGrafanaTransformations,
  applyValueMappings,
  formatGrafanaValue,
  resolveFieldConfig,
} from '../lib/grafanaTransforms';
import { t, translateGrafanaLabel, translatePanelDescription } from '../lib/i18n';
import { useThemeColors } from '../lib/themeStore';
import { EChart } from './EChart';
import { StateTimelinePanel } from './GrafanaWidgets';
import { GeomapPanel } from './grafana/GeomapPanel';
import { BarGaugePanel, GaugePanel, StatPanel } from './grafana/StatPanel';
import { TablePanel } from './grafana/TablePanel';
import { TimeSeriesPanel } from './grafana/TimeSeriesPanel';
import {
  GrafanaPanelBaseContext,
  GrafanaPanelProps,
  NUMERIC_STATE_FALLBACK,
  PALETTE,
  PanelHeader,
  renderSafeGrafanaText,
  replaceTitleVars,
  resolveColLabel,
  resolvePanelFrames,
  trimTrailingComma,
} from './grafana/utils';
import { XyChartPanel } from './grafana/XyChartPanel';

export function GrafanaPanelRenderer({
  panel,
  result,
  allPanelResults,
  settings,
  vars,
  varTexts = {},
  timeRangeMs,
  dashUid,
  lang,
  gridStyle: externalGridStyle,
  panelHeightPx,
  onOpenDrive,
  onOpenCharge,
  onOpenDashboard,
  onOpenGeofenceLink,
  onHoverTimeMs,
}: GrafanaPanelProps) {
  const [infoOpen, setInfoOpen] = useState(false);
  const theme = useThemeColors();

  useEffect(() => {
    if (!infoOpen) return;
    const close = () => setInfoOpen(false);
    document.addEventListener('click', close);
    return () => document.removeEventListener('click', close);
  }, [infoOpen]);

  const { table, dynamicConfig, dataFrames } = useMemo(() => {
    const frames = resolvePanelFrames(result, allPanelResults);
    return applyGrafanaTransformations(frames, panel.transformations, vars);
  }, [result, allPanelResults, panel.transformations, vars]);

  const colConfigs = useMemo(
    () => table.columns.map((c) => resolveFieldConfig(panel, c, vars, dynamicConfig, varTexts)),
    [panel, table.columns, vars, varTexts, dynamicConfig]
  );

  const rawTitle = replaceTitleVars(panel.title || '', vars, varTexts);
  const titleKey = panel.panel_type === 'table' && rawTitle.trim() === 'Drive' ? 'Drives' : rawTitle;
  const title = translateGrafanaLabel(lang, titleKey);
  const panelW = panel.grid_pos?.w ?? 12;
  const isNarrow = panelW <= 3;
  const isUltraNarrow = panelW <= 2;
  const fallbackGridStyle: Record<string, string> = {
    gridColumn: `${(panel.grid_pos?.x ?? 0) + 1} / span ${Math.min(24, Math.max(1, panelW))}`,
    gridRowEnd: `span ${Math.max(2, panel.grid_pos?.h ?? 6)}`,
  };
  const gridStyle = externalGridStyle || fallbackGridStyle;
  const approxH = panelHeightPx ?? (panel.grid_pos?.h ?? 7) * 22;
  const chartHeight = Math.max(88, approxH - 30);
  const panelCls = `gf-panel ${infoOpen ? 'is-info-open' : ''} ${isNarrow ? 'is-narrow' : ''} ${
    isUltraNarrow ? 'is-ultra-narrow' : ''
  }`;
  const popoverAlignLeft = (panel.grid_pos?.x ?? 0) < 12;
  const chartPalette = theme.palette?.length ? theme.palette : PALETTE;
  const toggleInfo = () => setInfoOpen((v) => !v);

  if (panel.panel_type === 'text') {
    const content = String(panel.options?.content || '');
    return (
      <div class={`${panelCls} gf-panel-text`} style={gridStyle}>
        <PanelHeader
          title={title}
          description={panel.description}
          timeFrom={panel.time_from}
          lang={lang}
          infoOpen={infoOpen}
          alignLeft={popoverAlignLeft}
          onToggleInfo={toggleInfo}
        />
        <div class="content is-small" style={{ lineHeight: 1.6, overflowY: 'visible' }}>
          {renderSafeGrafanaText(translatePanelDescription(lang, content))}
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
          onToggleInfo={toggleInfo}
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

  if (result?.error && (!dataFrames || dataFrames.every((f) => f.row_count === 0))) {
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
          onToggleInfo={toggleInfo}
        />
        <div class="is-size-7 has-text-grey has-text-centered p-3">{msg}</div>
      </div>
    );
  }

  const ctx: GrafanaPanelBaseContext = {
    panel,
    title,
    table,
    colConfigs,
    dynamicConfig,
    dataFrames,
    settings,
    vars,
    varTexts,
    timeRangeMs,
    dashUid,
    lang,
    theme,
    chartPalette,
    chartHeight,
    panelW,
    isNarrow,
    panelCls,
    gridStyle,
    infoOpen,
    popoverAlignLeft,
    onToggleInfo: toggleInfo,
  };

  if (panel.panel_type === 'stat') return <StatPanel ctx={ctx} />;
  if (panel.panel_type === 'gauge') return <GaugePanel ctx={ctx} />;
  if (panel.panel_type === 'bargauge') return <BarGaugePanel ctx={ctx} />;

  if (panel.panel_type === 'state-timeline') {
    const defaults = panel.field_config?.defaults || {};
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
        spans.push({
          state: st,
          start_ms: t0,
          end_ms: Math.max(t0 + 1000, t1),
          ...(mapped?.color ? { color: mapped.color } : {}),
        });
      }
    }
    return (
      <div style={gridStyle}>
        <StateTimelinePanel title={title} spans={spans} lang={lang} height={approxH} />
      </div>
    );
  }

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
    const pieFc = numIdx >= 0 ? colConfigs[numIdx] : colConfigs[0];
    const pieTotal = pieData.reduce((s, d) => s + (d.value > 0 ? d.value : 0), 0);
    const pieLegendH = pieData.length > 0 ? Math.min(96, pieData.length * 22 + 10) : 0;
    const pieChartH = Math.max(135, chartHeight - pieLegendH);
    const pieTotalText =
      pieTotal > 0
        ? pieFc?.unit
          ? formatGrafanaValue(pieTotal, pieFc.unit, pieFc.decimals, settings, pieFc.mappings, lang)
          : String(Math.round(pieTotal * 10) / 10)
        : '';
    return (
      <div class={panelCls} style={gridStyle}>
        <PanelHeader
          title={title}
          description={panel.description}
          timeFrom={panel.time_from}
          lang={lang}
          infoOpen={infoOpen}
          alignLeft={popoverAlignLeft}
          onToggleInfo={toggleInfo}
        />
        <div class="gf-pie-wrap">
          <EChart
            height={pieChartH}
            option={{
              color: chartPalette,
              tooltip: {
                trigger: 'item',
                confine: true,
                formatter: (p: any) => {
                  const formattedVal = pieFc?.unit
                    ? formatGrafanaValue(p.value, pieFc.unit, pieFc.decimals, settings, pieFc.mappings, lang)
                    : p.value;
                  return `${p.name}: <strong>${formattedVal}</strong> (${p.percent}%)`;
                },
              },
              title: pieTotalText
                ? {
                    text: pieTotalText,
                    subtext: lang === 'zh' ? '总计' : 'Total',
                    left: 'center',
                    top: '41%',
                    itemGap: 2,
                    textStyle: { fontSize: 12, fontWeight: 700, color: theme.text },
                    subtextStyle: { fontSize: 10, color: theme.muted },
                  }
                : undefined,
              legend: { show: false },
              series: [
                {
                  type: 'pie',
                  radius: ['52%', '84%'],
                  center: ['50%', '50%'],
                  itemStyle: {
                    borderRadius: 4,
                    borderWidth: 2,
                    borderColor: theme.isDark ? '#141922' : '#ffffff',
                  },
                  label: {
                    show: true,
                    position: 'inside',
                    fontSize: 10,
                    fontWeight: 600,
                    color: '#ffffff',
                    formatter: (p: any) => (p.percent >= 7 ? `${Math.round(p.percent)}%` : ''),
                  },
                  data: pieData,
                },
              ],
            }}
          />
          {pieData.length > 0 && (
            <div class="gf-pie-legend">
              {pieData.slice(0, 5).map((d, idx) => {
                const sliceColor = d.itemStyle?.color || chartPalette[idx % chartPalette.length];
                const pct = pieTotal > 0 ? ((d.value / pieTotal) * 100).toFixed(1) : '0.0';
                const valText = pieFc?.unit
                  ? formatGrafanaValue(d.value, pieFc.unit, pieFc.decimals, settings, pieFc.mappings, lang)
                  : String(d.value);
                return (
                  <div key={idx} class="gf-pie-legend-row">
                    <span class="gf-pie-legend-name" title={d.name}>
                      <span class="gf-pie-dot" style={{ backgroundColor: sliceColor }} />
                      <span>{d.name}</span>
                    </span>
                    <span class="gf-pie-legend-vals">
                      <strong>{valText}</strong>
                      <span class="has-text-grey">{pct}%</span>
                    </span>
                  </div>
                );
              })}
            </div>
          )}
        </div>
      </div>
    );
  }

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
          onToggleInfo={toggleInfo}
        />
        <EChart
          height={chartHeight}
          option={{
            tooltip: {
              position: 'top',
              formatter: (p: any) => {
                const [xi, yi, val] = p.value || [0, 0, 0];
                return `${xLabels[xi] || xi} → ${yLabels[yi] || yi}: <strong>${val}</strong>`;
              },
            },
            grid: { left: 56, right: 16, top: 18, bottom: 32 },
            xAxis: {
              type: 'category',
              name: startIdx >= 0 ? (lang === 'zh' ? '起始电量' : 'Start %') : '',
              nameLocation: 'middle',
              nameGap: 19,
              nameTextStyle: { color: theme.muted, fontSize: 10 },
              data: xLabels,
              axisLabel: { color: theme.muted, fontSize: 10 },
            },
            yAxis: {
              type: 'category',
              name: endIdx >= 0 ? (lang === 'zh' ? '结束电量' : 'End %') : '',
              nameTextStyle: { color: theme.muted, fontSize: 10 },
              data: yLabels,
              axisLabel: { color: theme.muted, fontSize: 10 },
            },
            visualMap: {
              min: 0,
              max: maxV,
              show: false,
              inRange: {
                color: theme.isDark
                  ? ['rgba(148,163,184,0.12)', '#7c2d12', '#ea580c', '#fbbf24']
                  : ['#fff7ed', '#fdba74', '#f97316', '#dc2626'],
              },
            },
            series: [
              {
                type: 'heatmap',
                data: pts,
                itemStyle: { borderColor: theme.isDark ? '#181b1f' : '#ffffff', borderWidth: 1 },
              },
            ],
          }}
        />
      </div>
    );
  }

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
          onToggleInfo={toggleInfo}
        />
        <EChart
          height={chartHeight}
          option={{
            tooltip: {
              trigger: 'axis',
              formatter: (params: any) => {
                const p = Array.isArray(params) ? params[0] : params;
                const d = p?.data || [];
                const openV = d[1];
                const closeV = d[2];
                const lowV = d[3];
                const highV = d[4];
                const uStr = `°${settings.unit_of_temperature}`;
                const fmt = (v: any) => (Number.isFinite(Number(v)) ? `${Number(v).toFixed(1)} ${uStr}` : '—');
                return [
                  `<div style="font-weight:600;margin-bottom:4px">${p?.axisValue ?? ''}</div>`,
                  lang === 'zh'
                    ? `最高气温：${fmt(highV)}<br/>85% 分位：${fmt(closeV)}<br/>15% 分位：${fmt(openV)}<br/>最低气温：${fmt(lowV)}`
                    : `Max: ${fmt(highV)}<br/>P85: ${fmt(closeV)}<br/>P15: ${fmt(openV)}<br/>Min: ${fmt(lowV)}`,
                ].join('');
              },
            },
            grid: { left: 52, right: 18, top: 24, bottom: 28 },
            xAxis: { type: 'category', data: cats, axisLabel: { color: theme.muted, fontSize: 10 } },
            yAxis: {
              type: 'value',
              scale: true,
              axisLabel: { color: theme.muted, formatter: `{value} °${settings.unit_of_temperature}` },
              splitLine: { lineStyle: { color: theme.grid } },
            },
            series: [
              {
                type: 'candlestick',
                itemStyle: { color: '#b877d9', color0: '#8b5cf6', borderColor: '#d8b4fe', borderColor0: '#a78bfa' },
                data: seriesData,
              },
            ],
          }}
        />
      </div>
    );
  }

  if (panel.panel_type === 'geomap') return <GeomapPanel ctx={ctx} />;
  if (panel.panel_type === 'xychart') return <XyChartPanel ctx={ctx} />;
  if (panel.panel_type === 'timeseries' || panel.panel_type === 'barchart' || panel.panel_type === 'histogram') {
    return <TimeSeriesPanel ctx={ctx} onHoverTimeMs={onHoverTimeMs} />;
  }

  return (
    <TablePanel
      ctx={ctx}
      onOpenDrive={onOpenDrive}
      onOpenCharge={onOpenCharge}
      onOpenDashboard={onOpenDashboard}
      onOpenGeofenceLink={onOpenGeofenceLink}
    />
  );
}
