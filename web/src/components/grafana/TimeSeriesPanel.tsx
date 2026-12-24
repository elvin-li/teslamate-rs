import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import {
  formatGrafanaValue,
  mapGrafanaColorName,
  ResolvedFieldConfig,
  resolveFieldConfig,
} from '../../lib/grafanaTransforms';
import {
  MAX_FRONTEND_SERIES_ROWS,
  selectSeriesIndices,
  shortenLegendLabel,
} from '../../lib/downsample';
import { t, translateGrafanaLabel } from '../../lib/i18n';
import { LazyEChart } from '../LazyEChart';
import { escHtml, GrafanaPanelBaseContext, PanelHeader, resolveColLabel, trimTrailingComma } from './utils';

interface SeriesCandidate {
  name: string;
  rawName: string;
  fullName: string;
  fc: ResolvedFieldConfig;
  points: any[];
  isTimeX: boolean;
}

let measureCtx: CanvasRenderingContext2D | null | undefined;
function measureTextPx(text: string, fontSize: number): number {
  if (typeof document !== 'undefined' && measureCtx === undefined) {
    try {
      measureCtx = document.createElement('canvas').getContext('2d');
    } catch {
      measureCtx = null;
    }
  }
  if (measureCtx) {
    measureCtx.font = `${fontSize}px system-ui, -apple-system, sans-serif`;
    return measureCtx.measureText(text).width;
  }
  let w = 0;
  for (let i = 0; i < text.length; i++) {
    w += text.charCodeAt(i) > 255 ? fontSize : fontSize * 0.62;
  }
  return w;
}

function toFiniteOrNull(v: unknown): number | null {
  if (v == null || v === '') return null;
  const n = Number(v);
  return Number.isFinite(n) ? n : null;
}

function seriesHasNegative(pts: any[]): boolean {
  for (const p of pts) {
    const y = Array.isArray(p) ? Number(p[1]) : Number(p);
    if (Number.isFinite(y) && y < 0) return true;
  }
  return false;
}

export function TimeSeriesPanel({
  ctx,
  onHoverTimeMs,
}: {
  ctx: GrafanaPanelBaseContext;
  onHoverTimeMs?: (tsMs: number | null) => void;
}) {
  const {
    panel,
    title,
    table,
    colConfigs,
    dynamicConfig,
    dataFrames,
    settings,
    vars,
    varTexts,
    lang,
    theme,
    chartPalette,
    chartHeight,
    panelW,
    panelCls,
    gridStyle,
    infoOpen,
    popoverAlignLeft,
    onToggleInfo,
  } = ctx;

  const wrapRef = useRef<HTMLDivElement>(null);
  const [containerW, setContainerW] = useState<number>(() =>
    typeof window !== 'undefined' ? window.innerWidth : 1024
  );

  useEffect(() => {
    const el = wrapRef.current;
    if (!el) return;
    let rafTimer: number | undefined;
    const applyWidth = () => {
      const rawW = Math.round(el.clientWidth);
      if (rawW > 0) {
        const quantized = Math.max(240, Math.round(rawW / 32) * 32);
        setContainerW((prev) => (Math.abs(quantized - prev) >= 32 ? quantized : prev));
      }
    };
    applyWidth();
    if (typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(() => {
      if (rafTimer != null) window.clearTimeout(rafTimer);
      rafTimer = window.setTimeout(applyWidth, 120);
    });
    ro.observe(el);
    return () => {
      if (rafTimer != null) window.clearTimeout(rafTimer);
      ro.disconnect();
    };
  }, []);

  const { option, hasTimeX, effectiveChartHeight } = useMemo(() => {
    const trIds = new Set((panel.transformations || []).map((tr: any) => tr?.id));
    const useMergedTable =
      dataFrames.length <= 1 ||
      panel.panel_type === 'barchart' ||
      trIds.has('joinByField') ||
      trIds.has('seriesToColumns') ||
      trIds.has('calculateField') ||
      trIds.has('reduce');

    const chartType =
      panel.panel_type === 'barchart' || panel.panel_type === 'histogram' ? 'bar' : 'line';

    const pixelCap = Math.max(
      800,
      Math.min(MAX_FRONTEND_SERIES_ROWS, Math.round(Math.max(300, containerW - 48) * 2))
    );

    const candidates: SeriesCandidate[] = [];
    let anyTimeX = false;
    let catLabels: string[] = [];

    if (useMergedTable) {
      const timeIdx = table.columns.findIndex((c) => c.kind === 'time');
      const xField = panel.options?.xField ? String(panel.options.xField) : '';
      const xFieldIdx = xField ? table.columns.findIndex((c) => c.name === xField) : -1;
      const catIdx = timeIdx >= 0 ? timeIdx : xFieldIdx >= 0 ? xFieldIdx : 0;
      const isTimeX = timeIdx >= 0;
      anyTimeX = isTimeX;
      const valCols = table.columns
        .map((c, idx) => ({ ...c, idx, fc: colConfigs[idx] }))
        .filter((c) => c.idx !== catIdx && c.kind === 'number' && !c.fc.hidden);
      const sampledIndices =
        isTimeX && table.rows.length > MAX_FRONTEND_SERIES_ROWS
          ? selectSeriesIndices(
              table.rows.length,
              (ci, ri) => toFiniteOrNull(table.rows[ri][valCols[ci].idx]),
              valCols.length,
              pixelCap
            )
          : null;
      const sampledRows = sampledIndices
        ? sampledIndices.map((ri) => table.rows[ri])
        : table.rows;
      if (!isTimeX) {
        catLabels = sampledRows.map((r) =>
          trimTrailingComma(translateGrafanaLabel(lang, String(r[catIdx] ?? '')))
        );
      }
      for (const vc of valCols) {
        const fullName = resolveColLabel(vc.fc, vc.name, lang);
        candidates.push({
          name: fullName,
          rawName: vc.name,
          fullName,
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
              trimTrailingComma(translateGrafanaLabel(lang, String(f.cols[xIdx]?.[r] ?? '')))
            );
          }
        }
        const visibleCols: { ci: number; col: (typeof f.columns)[number]; fc: ResolvedFieldConfig }[] = [];
        for (let ci = 0; ci < f.columns.length; ci++) {
          if (ci === xIdx) continue;
          const col = f.columns[ci];
          if (col.kind !== 'number') continue;
          const fc = resolveFieldConfig(panel, { ...col, refId: f.ref_id }, vars, dynamicConfig, varTexts);
          if (fc.hidden) continue;
          visibleCols.push({ ci, col, fc });
        }
        if (visibleCols.length === 0) continue;

        const rowIndices =
          isTimeX && f.row_count > MAX_FRONTEND_SERIES_ROWS
            ? selectSeriesIndices(
                f.row_count,
                (vi, ri) => toFiniteOrNull(f.cols[visibleCols[vi].ci]?.[ri]),
                visibleCols.length,
                pixelCap
              )
            : null;

        for (const { ci, col, fc } of visibleCols) {
          const fullName = resolveColLabel(fc, col.name, lang);
          const points: any[] = [];
          if (rowIndices) {
            for (const r of rowIndices) {
              points.push(isTimeX ? [f.cols[xIdx]?.[r], f.cols[ci]?.[r]] : f.cols[ci]?.[r]);
            }
          } else {
            for (let r = 0; r < f.row_count; r++) {
              points.push(isTimeX ? [f.cols[xIdx]?.[r], f.cols[ci]?.[r]] : f.cols[ci]?.[r]);
            }
          }
          candidates.push({
            name: fullName,
            rawName: col.name,
            fullName,
            fc,
            isTimeX,
            points,
          });
        }
      }
    }

    const hasNonNullPoint = candidates.some((c) =>
      c.points.some((p) => {
        const y = Array.isArray(p) ? p[1] : p;
        return y != null && Number.isFinite(Number(y));
      })
    );
    if (candidates.length === 0 || !hasNonNullPoint) {
      return { option: null, hasTimeX: false, effectiveChartHeight: chartHeight };
    }

    const explicitLeft = candidates.some(
      (c) => c.fc.axisPlacement !== 'hidden' && c.fc.axisPlacement !== 'right'
    );
    const promotedLeftIdx = !explicitLeft
      ? candidates.findIndex((c) => c.fc.axisPlacement !== 'right')
      : -1;
    const explicitRight = candidates.some((c) => c.fc.axisPlacement === 'right');
    const visibleCandidates = candidates.filter(
      (c, idx) => idx === promotedLeftIdx || c.fc.axisPlacement !== 'hidden'
    );
    const distinctVisibleUnits = Array.from(
      new Set(visibleCandidates.map((c) => c.fc.unit).filter((u): u is string => Boolean(u)))
    );
    const distinctAxisLabels = Array.from(
      new Set(visibleCandidates.map((c) => c.fc.axisLabel).filter((lbl): lbl is string => Boolean(lbl)))
    );
    const primaryUnit = visibleCandidates[0]?.fc.unit || distinctVisibleUnits[0];
    const primaryAxisLabel = visibleCandidates[0]?.fc.axisLabel || distinctAxisLabels[0];
    const hasRightAxis =
      explicitRight || (anyTimeX && (distinctVisibleUnits.length > 1 || distinctAxisLabels.length > 1));

    const isRightAxisCand = (c: SeriesCandidate) =>
      c.fc.axisPlacement === 'right' ||
      (!explicitRight &&
        hasRightAxis &&
        ((c.fc.axisLabel && c.fc.axisLabel !== primaryAxisLabel) ||
          (c.fc.unit && c.fc.unit !== primaryUnit)));

    const makeYAxis = (
      show: boolean,
      position: 'left' | 'right',
      sampleCand?: SeriesCandidate,
      groupCands?: SeriesCandidate[]
    ) => {
      const sampleFc = sampleCand?.fc;
      const axisCands =
        groupCands ??
        (sampleCand
          ? show
            ? visibleCandidates.filter((c) =>
                c.fc.axisPlacement !== 'hidden' &&
                (position === 'right' ? isRightAxisCand(c) : !isRightAxisCand(c))
              )
            : [sampleCand]
          : []);
      const unsignedNonNeg =
        axisCands.length > 0 && axisCands.every((c) => !seriesHasNegative(c.points));
      const rawAxisTitle = show && sampleFc?.axisLabel ? translateGrafanaLabel(lang, sampleFc.axisLabel) : undefined;
      const normTitle = (s: string) => s.trim().toLowerCase();
      const axisName =
        rawAxisTitle && title && normTitle(rawAxisTitle) === normTitle(title)
          ? undefined
          : rawAxisTitle;
      const axisObj: any = {
        type: 'value',
        show,
        position,
        scale: true,
        name: axisName,
        nameGap: 8,
        nameTextStyle: { color: theme.muted, fontSize: 10 },
        axisLine: { show: false },
        axisTick: { show: false },
        axisLabel: {
          show,
          color: theme.muted,
          fontSize: 11,
          margin: 8,
          hideOverlap: true,
          formatter: (v: number) =>
            sampleFc?.unit
              ? formatGrafanaValue(
                  v,
                  sampleFc.unit,
                  sampleFc.decimals != null
                    ? sampleFc.decimals
                    : Number.isInteger(v)
                      ? 0
                      : sampleFc.unit === 'pressurebar'
                        ? 2
                        : 1,
                  settings,
                  undefined,
                  lang
                )
              : String(v),
        },
        splitLine:
          show && position === 'left'
            ? { lineStyle: { color: theme.grid, type: 'dashed' } }
            : { show: false },
      };
      if (sampleFc?.unit === 'bool_on_off' && !show) {
        axisObj.min = 0;
        axisObj.max = 4;
      } else if (sampleFc?.min != null) axisObj.min = sampleFc.min;
      else if (
        unsignedNonNeg &&
        sampleFc?.axisSoftMin == null &&
        sampleFc?.unit &&
        /velocity|kwatt|kwatth|length|percent/i.test(sampleFc.unit)
      ) {
        axisObj.min = 0;
      } else if (sampleFc?.axisSoftMin != null) {
        const sMin = sampleFc.axisSoftMin;
        axisObj.min = (v: { min: number }) => Math.min(v.min, sMin);
      }
      if (sampleFc?.unit === 'bool_on_off' && !show) {
        axisObj.max = 4;
      } else if (sampleFc?.max != null) axisObj.max = sampleFc.max;
      else if (sampleFc?.axisSoftMax != null) {
        const sMax = sampleFc.axisSoftMax;
        axisObj.max = (v: { max: number }) => Math.max(v.max, sMax);
      }
      return axisObj;
    };

    const leftCand =
      (promotedLeftIdx >= 0 ? candidates[promotedLeftIdx] : undefined) ||
      visibleCandidates.find((c) => c.fc.axisPlacement !== 'right') ||
      candidates[0];
    const rightCand = hasRightAxis
      ? visibleCandidates.find(
          (c) =>
            c.fc.axisPlacement === 'right' ||
            (!explicitRight &&
              ((c.fc.axisLabel && c.fc.axisLabel !== primaryAxisLabel) ||
                (c.fc.unit && c.fc.unit !== primaryUnit)))
        )
      : undefined;

    const yAxes: any[] = [makeYAxis(true, 'left', leftCand)];
    if (hasRightAxis) {
      yAxes.push(makeYAxis(true, 'right', rightCand));
    }
    const hiddenGroups = new Map<string, SeriesCandidate[]>();
    for (let i = 0; i < candidates.length; i++) {
      if (i === promotedLeftIdx) continue;
      const c = candidates[i];
      if (c.fc.axisPlacement === 'hidden') {
        const key = `${c.fc.unit || c.name}:${c.fc.min ?? ''}:${c.fc.max ?? ''}`;
        const list = hiddenGroups.get(key);
        if (list) list.push(c);
        else hiddenGroups.set(key, [c]);
      }
    }
    const hiddenAxisIdx = new Map<string, number>();

    const hideAlignedThresholdLabel = (val: unknown) =>
      yAxes[0].show !== false &&
      leftCand?.fc.unit === 'percent' &&
      Number.isFinite(Number(val)) &&
      Number(val) % 10 === 0;

    const markLineData = (dynamicConfig.thresholds?.steps || [])
      .filter((s) => s.value != null)
      .map((s) => ({
        yAxis: s.value,
        lineStyle: { color: mapGrafanaColorName(s.color) || '#d97706', type: 'dashed', width: 1 },
        label: { show: !hideAlignedThresholdLabel(s.value) },
      }));

    const unifyManySeries = candidates.length >= 4;

    const series = candidates.map((cand, si) => {
      let yAxisIndex = 0;
      if (si === promotedLeftIdx) {
        yAxisIndex = 0;
      } else if (cand.fc.axisPlacement === 'hidden') {
        const key = `${cand.fc.unit || cand.name}:${cand.fc.min ?? ''}:${cand.fc.max ?? ''}`;
        if (!hiddenAxisIdx.has(key)) {
          hiddenAxisIdx.set(key, yAxes.length);
          yAxes.push(makeYAxis(false, 'left', cand, hiddenGroups.get(key)));
        }
        yAxisIndex = hiddenAxisIdx.get(key)!;
      } else if (
        cand.fc.axisPlacement === 'right' ||
        (!explicitRight &&
          hasRightAxis &&
          ((cand.fc.axisLabel && cand.fc.axisLabel !== primaryAxisLabel) ||
            (cand.fc.unit && cand.fc.unit !== primaryUnit)))
      ) {
        yAxisIndex = 1;
      }

      const isBatteryPrimary = /^battery[_\s-]?level$/i.test(cand.rawName);
      const isUsableBattery = /^usable[_\s-]?battery[_\s-]?level$/i.test(cand.rawName);
      const isEnvelope = /percentile/i.test(cand.rawName) || /percentile|分位/i.test(cand.fullName);
      const isMedian = /median/i.test(cand.rawName) || /median|中位/i.test(cand.fullName);
      const isPower = /^power$/i.test(cand.rawName) || /^power$|功率/i.test(cand.fullName);
      const isAvg =
        /\b(average|avg|mean)\b/i.test(cand.rawName) || /average|均线|平均/i.test(cand.fullName);
      const isHeater = /heater/i.test(cand.rawName) || /heater|加热/i.test(cand.fullName);
      const isSecondary =
        isUsableBattery ||
        /\b(est|usable|heater|setpoint|fan)\b/i.test(cand.rawName) ||
        /est\.|预估|usable|可用|heater|加热|setpoint|设定|fan|风扇|range\s*\(|续航/i.test(
          cand.fullName
        );

      let lineColor: string;
      if (unifyManySeries) {
        if (isEnvelope) {
          lineColor = theme.isDark ? 'rgba(148,163,184,0.68)' : 'rgba(100,116,139,0.68)';
        } else if (isBatteryPrimary) {
          lineColor = chartPalette[0];
        } else if (isUsableBattery) {
          lineColor = chartPalette[1];
        } else if (isMedian) {
          lineColor = chartPalette[4] || '#d97706';
        } else if (isPower) {
          lineColor = chartPalette[1];
        } else if (isAvg) {
          lineColor = chartPalette[3];
        } else if (isHeater) {
          lineColor = chartPalette[4];
        } else if (si === 0) {
          lineColor = chartPalette[0];
        } else {
          lineColor = chartPalette[Math.min(chartPalette.length - 1, si % chartPalette.length)];
        }
      } else {
        lineColor = cand.fc.color || chartPalette[si % chartPalette.length];
      }

      const sType = cand.fc.drawStyle === 'bars' ? 'bar' : chartType;
      const dashType =
        isEnvelope ||
        (unifyManySeries &&
          (isUsableBattery ||
            /\b(est|usable)\b/i.test(cand.rawName) ||
            /est\.|预估|usable|可用/i.test(cand.fullName)))
          ? 'dashed'
          : cand.fc.lineStyle === 'dash' || cand.fc.lineStyle === 'dashed'
          ? 'dashed'
          : cand.fc.lineStyle === 'dot' || cand.fc.lineStyle === 'dotted'
          ? 'dotted'
          : 'solid';
      const rawFill = cand.fc.fillOpacity ?? (cand.fc.fillBelowTo ? 10 : 0);
      const areaOpacity =
        candidates.length >= 3 ? 0 : rawFill > 0 ? Math.min(0.18, rawFill / 100) : 0;
      const lineWidth = isEnvelope
        ? 1.1
        : isBatteryPrimary && unifyManySeries
        ? 1.9
        : isMedian && unifyManySeries
        ? 1.35
        : isAvg && unifyManySeries
        ? 1.25
        : unifyManySeries && isSecondary
        ? 1.25
        : cand.fc.lineWidth != null
        ? Math.max(1.5, Math.min(2.2, cand.fc.lineWidth))
        : 1.6;
      const lineOpacity = isEnvelope
        ? 0.65
        : isBatteryPrimary && unifyManySeries
        ? 0.98
        : isMedian && unifyManySeries
        ? 0.78
        : isAvg && unifyManySeries
        ? 0.72
        : unifyManySeries && isSecondary
        ? 0.65
        : 0.95;

      return {
        name: cand.name,
        type: sType,
        yAxisIndex,
        z: isBatteryPrimary ? 5 : isEnvelope ? 1 : 2,
        connectNulls: cand.fc.spanNulls !== false,
        showSymbol: cand.fc.showPoints === 'always',
        symbolSize: cand.fc.showPoints === 'always' ? 4 : 3,
        smooth: cand.fc.lineInterpolation === 'smooth',
        step:
          cand.fc.lineInterpolation === 'stepAfter'
            ? 'end'
            : cand.fc.lineInterpolation === 'stepBefore'
            ? 'start'
            : false,
        lineStyle:
          sType === 'line'
            ? { width: lineWidth, type: dashType, color: lineColor, opacity: lineOpacity }
            : undefined,
        areaStyle:
          sType === 'line' && areaOpacity > 0
            ? {
                color: {
                  type: 'linear',
                  x: 0,
                  y: 0,
                  x2: 0,
                  y2: 1,
                  colorStops: [
                    { offset: 0, color: lineColor },
                    { offset: 1, color: 'rgba(0,0,0,0)' },
                  ],
                },
                opacity: areaOpacity,
              }
            : undefined,
        itemStyle: {
          color: lineColor,
          ...(sType === 'bar' ? { borderRadius: [4, 4, 0, 0] } : {}),
        },
        data: cand.points,
        ...(si === 0 && markLineData.length > 0
          ? {
              markLine: {
                symbol: ['none', 'none'],
                silent: true,
                label: {
                  position: 'insideEndTop',
                  color: theme.muted,
                  fontSize: 10,
                  formatter: (p: any) =>
                    leftCand?.fc.unit
                      ? formatGrafanaValue(p.value, leftCand.fc.unit, 0, settings, undefined, lang)
                      : String(p.value),
                },
                data: markLineData,
              },
            }
          : {}),
      };
    });

    if (!series.some((s) => s.yAxisIndex === 0)) {
      yAxes[0].show = false;
      if (yAxes[0].axisLabel) yAxes[0].axisLabel.show = false;
    }

    const shortPairs = candidates.map((c) => ({
      full: c.fullName,
      short: shortenLegendLabel(c.rawName, c.fullName, lang),
    }));
    const shortCounts = new Map<string, number>();
    for (const p of shortPairs) {
      shortCounts.set(p.short, (shortCounts.get(p.short) || 0) + 1);
    }
    const legendLabelByName = new Map<string, string>();
    for (const p of shortPairs) {
      legendLabelByName.set(p.full, (shortCounts.get(p.short) || 0) > 1 ? p.full : p.short);
    }

    const isNarrowViewport = containerW < 640;
    const legendFontSize = isNarrowViewport ? 10 : 11;
    const itemGap = isNarrowViewport ? 10 : 14;
    const availLegendW = Math.max(180, containerW - 32);

    let legendRows = 0;
    if (candidates.length > 1) {
      legendRows = 1;
      let curRowW = 0;
      for (const c of candidates) {
        const lbl = legendLabelByName.get(c.fullName) ?? c.fullName;
        const itemW = 10 + 5 + Math.ceil(measureTextPx(lbl, legendFontSize)) + 4;
        if (curRowW > 0 && curRowW + itemGap + itemW > availLegendW) {
          legendRows += 1;
          curRowW = itemW;
        } else {
          curRowW = curRowW === 0 ? itemW : curRowW + itemGap + itemW;
        }
      }
    }

    const rowH = legendFontSize + 10;
    const bottomSpace = candidates.length > 1 ? 14 + legendRows * rowH : 10;
    const effectiveH = chartHeight + (legendRows > 1 ? (legendRows - 1) * rowH : 0);

    return {
      hasTimeX: anyTimeX,
      effectiveChartHeight: effectiveH,
      option: {
        tooltip: {
          trigger: 'axis',
          confine: true,
          formatter: (params: any) => {
            const list = Array.isArray(params) ? params : [params];
            if (!list.length) return '';
            const head = escHtml(list[0]?.axisValueLabel || list[0]?.name || '');
            const lines = list.map((it: any) => {
              const cand = candidates[it.seriesIndex];
              const rawY = Array.isArray(it.value) ? it.value[1] : it.value;
              const txt = cand
                ? formatGrafanaValue(rawY, cand.fc.unit, cand.fc.decimals, settings, cand.fc.mappings, lang)
                : String(rawY ?? '—');
              const tipName = cand?.fullName ?? it.seriesName;
              return `<div style="display:flex;justify-content:space-between;gap:12px"><span>${it.marker}${escHtml(tipName)}</span><strong>${escHtml(txt)}</strong></div>`;
            });
            return `<div style="font-weight:600;margin-bottom:5px;padding-bottom:3px;border-bottom:1px solid rgba(148,163,184,0.18)">${head}</div>${lines.join('')}`;
          },
        },
        legend: {
          show: candidates.length > 1,
          type: 'plain',
          left: 'center',
          bottom: 0,
          width: availLegendW,
          icon: 'roundRect',
          itemWidth: 10,
          itemHeight: 3,
          itemGap,
          formatter: (name: string) => legendLabelByName.get(name) ?? name,
          textStyle: { color: theme.muted, fontSize: legendFontSize },
        },
        grid: {
          left: 6,
          right: hasRightAxis ? 6 : 10,
          top: 14,
          bottom: bottomSpace,
          containLabel: true,
        },
        xAxis: anyTimeX
          ? {
              type: 'time',
              axisLine: { lineStyle: { color: theme.grid } },
              axisTick: { show: false },
              axisLabel: { color: theme.muted, fontSize: 11, margin: 6, hideOverlap: true },
              splitLine: { show: false },
            }
          : {
              type: 'category',
              data: catLabels,
              axisLine: { lineStyle: { color: theme.grid } },
              axisTick: { show: false },
              axisLabel: { color: theme.muted, fontSize: 11, margin: 6, hideOverlap: true },
            },
        yAxis: yAxes.length === 1 ? yAxes[0] : yAxes,
        series,
      },
    };
  }, [
    panel,
    title,
    table,
    colConfigs,
    dynamicConfig,
    dataFrames,
    settings,
    vars,
    varTexts,
    lang,
    theme,
    chartPalette,
    panelW,
    containerW,
    chartHeight,
  ]);

  return (
    <div ref={wrapRef} class={panelCls} style={gridStyle}>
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
      {option ? (
        <LazyEChart
          height={effectiveChartHeight}
          lang={lang}
          onHoverTimeMs={hasTimeX ? onHoverTimeMs : undefined}
          option={option}
        />
      ) : (
        <div class="is-size-7 has-text-grey has-text-centered py-5">{t(lang, 'common.no_data')}</div>
      )}
    </div>
  );
}
