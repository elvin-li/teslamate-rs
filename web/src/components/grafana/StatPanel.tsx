import { useId, useMemo } from 'preact/hooks';
import {
  applyValueMappings,
  formatGrafanaValue,
  reduceColumnValues,
  ResolvedFieldConfig,
  resolveFieldConfig,
  resolveGrafanaThresholdColor,
  resolveSemanticThresholdColor,
} from '../../lib/grafanaTransforms';
import { t, translateGrafanaLabel, translatePanelDescription } from '../../lib/i18n';
import { LazyEChart } from '../LazyEChart';
import {
  GrafanaPanelBaseContext,
  interpolateCellName,
  PanelHeader,
  renderSafeGrafanaText,
  resolveColLabel,
  selectTargetColumns,
  splitValueUnit,
  stripTrailingColon,
  trimTrailingComma,
} from './utils';

function StatSparkline({
  points,
  color,
}: {
  points: [number, number][];
  color: string;
}) {
  const rawGradId = useId();
  if (points.length < 2) return null;
  let sampled = points;
  if (points.length > 72) {
    const bucketCount = 64;
    const step = points.length / bucketCount;
    const buckets: [number, number][] = [];
    for (let i = 0; i < bucketCount; i++) {
      const s = Math.floor(i * step);
      const e = Math.min(points.length, Math.floor((i + 1) * step));
      let sx = 0;
      let sy = 0;
      let cnt = 0;
      for (let j = s; j < e; j++) {
        sx += points[j][0];
        sy += points[j][1];
        cnt++;
      }
      if (cnt > 0) buckets.push([sx / cnt, sy / cnt]);
    }
    if (buckets.length >= 2) sampled = buckets;
  }
  let minX = Infinity;
  let maxX = -Infinity;
  let minY = Infinity;
  let maxY = -Infinity;
  for (const [x, y] of sampled) {
    if (x < minX) minX = x;
    if (x > maxX) maxX = x;
    if (y < minY) minY = y;
    if (y > maxY) maxY = y;
  }
  const spanX = Math.max(1, maxX - minX);
  const spanY = Math.max(1e-6, maxY - minY);
  const coords = sampled.map(([x, y]) => {
    const px = ((x - minX) / spanX) * 120;
    const py = 30 - ((y - minY) / spanY) * 20;
    return [Number(px.toFixed(1)), Number(py.toFixed(1))] as [number, number];
  });
  const gradId = `tm-sp-${rawGradId.replace(/[^a-zA-Z0-9_-]/g, '')}`;
  const line = coords.map(([x, y]) => `${x},${y}`).join(' ');
  const area = `0,32 ${line} 120,32`;
  return (
    <svg
      viewBox="0 0 120 32"
      preserveAspectRatio="none"
      style={{ width: '100%', height: '28px', marginTop: '0.375rem', display: 'block', flexShrink: 0 }}
      aria-hidden="true"
    >
      <defs>
        <linearGradient id={gradId} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0%" stop-color={color} stop-opacity="0.24" />
          <stop offset="100%" stop-color={color} stop-opacity="0.01" />
        </linearGradient>
      </defs>
      <polygon points={area} fill={`url(#${gradId})`} />
      <polyline
        points={line}
        fill="none"
        stroke={color}
        stroke-width="1.65"
        stroke-linecap="round"
        stroke-linejoin="round"
        vector-effect="non-scaling-stroke"
      />
    </svg>
  );
}

export function StatPanel({ ctx }: { ctx: GrafanaPanelBaseContext }) {
  const {
    panel,
    title,
    table,
    colConfigs,
    settings,
    lang,
    theme,
    chartPalette,
    panelW,
    isNarrow,
    isMobile,
    panelCls,
    gridStyle,
    infoOpen,
    popoverAlignLeft,
    onToggleInfo,
  } = ctx;

  const defaults = panel.field_config?.defaults || {};
  const rawCalc = panel.options?.reduceOptions?.calcs?.[0] || 'lastNotNull';
  const calc =
    panel.options?.reduceOptions?.values === true && table.rows.length === 1 && rawCalc === 'count'
      ? 'lastNotNull'
      : rawCalc;
  const reduceFieldsPat: string | undefined = panel.options?.reduceOptions?.fields;
  const hasExplicitPat = Boolean(reduceFieldsPat && reduceFieldsPat !== '' && reduceFieldsPat !== '/.*/');

  const isLight = !theme.isDark;
  const items = useMemo(() => {
    const colIndices = selectTargetColumns(table.columns, colConfigs, reduceFieldsPat).filter(
      (idx) => {
        const col = table.columns[idx];
        if (!col || col.kind !== 'time') return true;
        const fc = colConfigs[idx];
        return (
          table.columns.length === 1 ||
          hasExplicitPat ||
          fc?.unit === 'dateTimeAsLocal' ||
          Boolean(fc?.unit && fc.unit.startsWith('time:'))
        );
      }
    );
    const timeIdx = table.columns.findIndex((c) => c.kind === 'time');
    const showArea = panel.options?.graphMode === 'area' && timeIdx >= 0 && table.rows.length > 1;

    return colIndices.map((idx) => {
      const col = table.columns[idx];
      const fc = colConfigs[idx];
      const rawVal = reduceColumnValues(table.rows, idx, calc);
      const inferredUnit = fc.unit || (col.kind === 'time' ? 'dateTimeAsLocal' : undefined);
      const formatted =
        rawVal == null || rawVal === ''
          ? fc.noValue || formatGrafanaValue(null, inferredUnit, fc.decimals, settings, fc.mappings, lang)
          : formatGrafanaValue(rawVal, inferredUnit, fc.decimals, settings, fc.mappings, lang);
      const display = trimTrailingComma(translateGrafanaLabel(lang, formatted));
      const label = stripTrailingColon(resolveColLabel(fc, col.name, lang));
      const mapped = applyValueMappings(rawVal, fc.mappings, isLight);
      const semanticThreshold = fc.thresholds
        ? resolveSemanticThresholdColor(rawVal, fc.thresholds, isLight)
        : resolveSemanticThresholdColor(rawVal, panel.field_config, isLight);
      const isNegativeDelta =
        rawVal != null && Number(rawVal) < 0 && /diff|lost|loss|变化|衰减/i.test(`${label} ${col.name}`);
      const colColor =
        mapped?.color ||
        semanticThreshold ||
        (isNegativeDelta ? (theme.isDark ? '#fbbf24' : '#d97706') : undefined);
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
  }, [table, colConfigs, reduceFieldsPat, hasExplicitPat, panel, calc, settings, lang, isLight, theme.isDark]);

  const showLabels = items.length > 1 || !title;
  const useHorizontalRows =
    items.length >= 2 &&
    (panel.options?.orientation === 'horizontal' ||
      (panelW >= 5 && (panel.grid_pos?.h ?? 6) >= 5)) &&
    !items.some((i) => i.sparkPoints.length > 1);

  return (
    <div class={panelCls} style={gridStyle}>
      <PanelHeader
        title={title}
        description={panel.description}
        timeFrom={panel.time_from}
        lang={lang}
        infoOpen={infoOpen}
        alignLeft={popoverAlignLeft}
        onToggleInfo={onToggleInfo}
        warning={ctx.partialError}
        warningRefs={ctx.partialRefs}
      />
      {items.length === 0 ? (
        <div class="has-text-centered is-flex-grow-1 is-flex is-align-items-center is-justify-content-center">
          <div class="gf-stat-value" style={{ fontSize: '1.15rem' }}>
            {defaults.noValue || '—'}
          </div>
        </div>
      ) : useHorizontalRows ? (
        <div class="gf-stat-rows">
          {items.map((it, i) => {
            const split = splitValueUnit(it.display);
            return (
              <div key={i} class="gf-stat-row">
                <span class="gf-stat-row-label" title={it.name}>
                  {it.name}
                </span>
                <span class="gf-stat-row-val" style={it.color ? { color: it.color } : undefined}>
                  {split ? (
                    <>
                      {split[0]}
                      <span class="gf-stat-val-unit">{split[1]}</span>
                    </>
                  ) : (
                    it.display
                  )}
                </span>
              </div>
            );
          })}
        </div>
      ) : (
        <div class={`gf-stat-grid is-count-${items.length <= 5 ? items.length : 'many'}`}>
          {items.map((it, i) => {
            const splitUnit = isNarrow && !isMobile && items.length === 1 ? splitValueUnit(it.display) : null;
            return (
              <div key={i} class={`gf-stat-item ${it.sparkPoints.length > 1 ? 'has-sparkline' : ''}`}>
                {showLabels && it.name && <div class="gf-stat-label">{it.name}</div>}
                <div class="gf-stat-value" style={it.color ? { color: it.color } : undefined}>
                  {splitUnit ? (
                    <>
                      <span>{splitUnit[0]}</span>
                      <span class="gf-stat-unit">{splitUnit[1]}</span>
                    </>
                  ) : (
                    it.display
                  )}
                </div>
                {it.sparkPoints.length > 1 && (
                  <StatSparkline points={it.sparkPoints} color={it.color || chartPalette[i % chartPalette.length]} />
                )}
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}

export function GaugePanel({ ctx }: { ctx: GrafanaPanelBaseContext }) {
  const {
    panel,
    title,
    table,
    colConfigs,
    dynamicConfig,
    settings,
    vars,
    lang,
    theme,
    chartPalette,
    chartHeight,
    isNarrow,
    panelCls,
    gridStyle,
    infoOpen,
    popoverAlignLeft,
    onToggleInfo,
  } = ctx;

  const calc = panel.options?.reduceOptions?.calcs?.[0] || 'lastNotNull';
  const reduceFieldsPat: string | undefined = panel.options?.reduceOptions?.fields;
  const colIndices = selectTargetColumns(table.columns, colConfigs, reduceFieldsPat);
  const valCol = colIndices[0] ?? 0;
  const fc =
    colConfigs[valCol] || resolveFieldConfig(panel, { name: 'val', kind: 'number' }, vars, dynamicConfig);
  const rawVal = table.rows.length > 0 ? reduceColumnValues(table.rows, valCol, calc) : null;
  const num = rawVal == null ? null : Number(rawVal);
  const hasVal = num != null && Number.isFinite(num);
  const min = fc.min ?? 0;
  const max = fc.max ?? 100;
  const color =
    resolveGrafanaThresholdColor(num, fc.thresholds) ||
    resolveGrafanaThresholdColor(num, panel.field_config) ||
    chartPalette[0];

  return (
    <div class={panelCls} style={gridStyle}>
      <PanelHeader
        title={title}
        description={panel.description}
        timeFrom={panel.time_from}
        lang={lang}
        infoOpen={infoOpen}
        alignLeft={popoverAlignLeft}
        onToggleInfo={onToggleInfo}
        warning={ctx.partialError}
        warningRefs={ctx.partialRefs}
      />
      <LazyEChart
        height={chartHeight}
        lang={lang}
        option={{
          tooltip: { show: false },
          series: [
            {
              type: 'gauge',
              startAngle: 205,
              endAngle: -25,
              center: ['50%', '60%'],
              min,
              max,
              radius: isNarrow ? '96%' : '90%',
              progress: {
                show: true,
                width: isNarrow ? 7 : 9,
                roundCap: true,
                itemStyle: { color: hasVal ? color : 'transparent' },
              },
              axisLine: { roundCap: true, lineStyle: { width: isNarrow ? 7 : 9, color: [[1, theme.grid]] } },
              axisTick: { show: false },
              splitLine: { show: false },
              axisLabel: { show: false },
              pointer: { show: false },
              detail: {
                valueAnimation: false,
                offsetCenter: [0, '8%'],
                fontSize: isNarrow ? 13 : 19,
                fontWeight: 'bold',
                color: hasVal ? theme.text : theme.muted,
                formatter: hasVal
                  ? formatGrafanaValue(num, fc.unit, fc.decimals, settings, fc.mappings, lang)
                  : '—',
              },
              data: [{ value: hasVal ? Number(num.toFixed(1)) : min }],
            },
          ],
        }}
      />
    </div>
  );
}

export function BarGaugePanel({ ctx }: { ctx: GrafanaPanelBaseContext }) {
  const {
    panel,
    title,
    table,
    colConfigs,
    settings,
    lang,
    chartPalette,
    panelCls,
    gridStyle,
    infoOpen,
    popoverAlignLeft,
    onToggleInfo,
  } = ctx;

  const calc = panel.options?.reduceOptions?.calcs?.[0] || 'lastNotNull';
  const reduceFieldsPat: string | undefined = panel.options?.reduceOptions?.fields;
  const labelIdx = table.columns.findIndex((c) => c.kind === 'string');
  const totalColIdx = table.columns.findIndex((c) => /^(total|usable_new|capacity|max)$/i.test(c.name));
  const fallbackRowMax =
    totalColIdx >= 0 ? Number(reduceColumnValues(table.rows, totalColIdx, calc) ?? NaN) : NaN;
  let items: { label: string; val: number; fc: ResolvedFieldConfig }[] = [];

  if (labelIdx >= 0 && table.rows.length >= 1) {
    items = table.rows.slice(0, 30).map((r, idx) => {
      const valIdx = table.columns.findIndex((c, ci) => c.kind === 'number' && r[ci] != null);
      const safeIdx = valIdx >= 0 ? valIdx : table.columns.findIndex((c) => c.kind === 'number');
      const fc = colConfigs[safeIdx >= 0 ? safeIdx : 0];
      return {
        label: trimTrailingComma(
          interpolateCellName(fc.displayName, r, String(r[labelIdx] ?? `#${idx + 1}`), lang)
        ),
        val: Number(r[safeIdx >= 0 ? safeIdx : 0] ?? 0),
        fc:
          fc.max == null && Number.isFinite(fallbackRowMax) && fallbackRowMax > 0
            ? { ...fc, max: fallbackRowMax }
            : fc,
      };
    });
  } else {
    const targetCols = selectTargetColumns(table.columns, colConfigs, reduceFieldsPat);
    items = targetCols.map((ci) => {
      const fc = colConfigs[ci];
      const rawVal = reduceColumnValues(table.rows, ci, calc);
      return {
        label: stripTrailingColon(resolveColLabel(fc, table.columns[ci].name, lang)),
        val: rawVal == null ? 0 : Number(rawVal),
        fc:
          fc.max == null && Number.isFinite(fallbackRowMax) && fallbackRowMax > 0
            ? { ...fc, max: fallbackRowMax }
            : fc,
      };
    });
  }

  const maxVal = Math.max(
    1e-6,
    ...items.map((x) => {
      const candidate = x.fc.max ?? x.val;
      return Number.isFinite(candidate) ? candidate : 0;
    })
  );
  const isInlineCompact = items.length === 1 && (panel.grid_pos?.h ?? 6) <= 3;

  if (isInlineCompact) {
    const it = items[0];
    const finiteVal = Number.isFinite(it.val) ? it.val : null;
    const barMin = it.fc.min ?? 0;
    const barMax = Math.max(barMin + 1e-6, it.fc.max ?? maxVal);
    const pct =
      finiteVal == null ? 0 : Math.max(0, Math.min(100, ((finiteVal - barMin) / (barMax - barMin)) * 100));
    const barColor =
      it.fc.color ||
      (finiteVal != null ? resolveGrafanaThresholdColor(finiteVal, it.fc.thresholds) : null) ||
      (finiteVal != null ? resolveGrafanaThresholdColor(finiteVal, panel.field_config) : null) ||
      chartPalette[0];
    const valText =
      finiteVal == null
        ? '—'
        : formatGrafanaValue(finiteVal, it.fc.unit, it.fc.decimals, settings, it.fc.mappings, lang);
    const translatedDesc = panel.description ? translatePanelDescription(lang, panel.description) : panel.description;
    const hasDesc = Boolean(translatedDesc && translatedDesc.trim().length > 0);
    return (
      <div class={panelCls} style={gridStyle}>
        <div class="gf-bargauge-compact">
          <div class="gf-bargauge-compact-top">
            <span class="gf-bargauge-compact-title">
              <span class="is-truncated" title={title || it.label}>
                {title || it.label}
              </span>
              {hasDesc && (
                <button
                  type="button"
                  class="gf-info-btn"
                  aria-label="Panel description"
                  title={translatedDesc || ''}
                  onClick={(e) => {
                    e.stopPropagation();
                    onToggleInfo();
                  }}
                >
                  i
                </button>
              )}
            </span>
            <strong class="is-tabular" style={{ color: barColor, flexShrink: 0, fontSize: '0.88rem' }}>
              {valText}
            </strong>
          </div>
          <div class="gf-bargauge-track" style={{ height: (panel.grid_pos?.h ?? 2) >= 3 ? '9px' : '7px' }}>
            <div class="gf-bargauge-fill" style={{ width: `${pct.toFixed(1)}%`, backgroundColor: barColor }} />
          </div>
        </div>
        {hasDesc && infoOpen && (
          <div
            class="gf-info-popover"
            style={popoverAlignLeft ? { left: '6px', right: 'auto' } : { right: '6px' }}
            onClick={(e) => e.stopPropagation()}
          >
            {renderSafeGrafanaText(translatedDesc || '')}
          </div>
        )}
      </div>
    );
  }

  const compactMultiList = items.length >= 2 && (panel.grid_pos?.h ?? 6) <= 4;

  return (
    <div class={panelCls} style={gridStyle}>
      <PanelHeader
        title={title}
        description={panel.description}
        timeFrom={panel.time_from}
        lang={lang}
        infoOpen={infoOpen}
        alignLeft={popoverAlignLeft}
        onToggleInfo={onToggleInfo}
        warning={ctx.partialError}
        warningRefs={ctx.partialRefs}
      />
      <div
        class="gf-table-wrap is-size-7"
        style={{
          display: 'flex',
          flexDirection: 'column',
          gap: compactMultiList ? (items.length >= 3 ? '0.12rem' : '0.22rem') : '0.45rem',
          justifyContent: compactMultiList ? (items.length >= 3 ? 'flex-start' : 'center') : undefined,
        }}
      >
        {items.length === 0 && (
          <div class="has-text-grey has-text-centered py-4">{t(lang, 'common.no_data')}</div>
        )}
        {items.map((it, idx) => {
          const finiteVal = Number.isFinite(it.val) ? it.val : null;
          const barMin = it.fc.min ?? 0;
          const barMax = Math.max(barMin + 1e-6, it.fc.max ?? maxVal);
          const pct =
            finiteVal == null
              ? 0
              : Math.max(0, Math.min(100, ((finiteVal - barMin) / (barMax - barMin)) * 100));
          const barColor =
            it.fc.color ||
            (finiteVal != null ? resolveGrafanaThresholdColor(finiteVal, it.fc.thresholds) : null) ||
            (finiteVal != null ? resolveGrafanaThresholdColor(finiteVal, panel.field_config) : null) ||
            chartPalette[0];
          return (
            <div key={idx}>
              <div
                class={`is-flex is-justify-content-space-between ${compactMultiList ? '' : 'mb-1'}`}
                style={{
                  gap: '0.4rem',
                  fontSize: compactMultiList ? '0.68rem' : undefined,
                  lineHeight: compactMultiList ? '1.15' : undefined,
                  marginBottom: compactMultiList ? '0.08rem' : undefined,
                }}
              >
                <span class="is-truncated" title={it.label}>
                  {it.label}
                </span>
                <strong class="is-tabular" style={{ color: barColor, flexShrink: 0 }}>
                  {finiteVal == null
                    ? '—'
                    : formatGrafanaValue(finiteVal, it.fc.unit, it.fc.decimals, settings, it.fc.mappings, lang)}
                </strong>
              </div>
              <div class="gf-bargauge-track" style={compactMultiList ? { height: '4px' } : undefined}>
                <div class="gf-bargauge-fill" style={{ width: `${pct.toFixed(1)}%`, backgroundColor: barColor }} />
              </div>
            </div>
          );
        })}
      </div>
    </div>
  );
}
