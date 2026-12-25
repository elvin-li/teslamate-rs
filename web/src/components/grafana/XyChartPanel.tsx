import { useMemo } from 'preact/hooks';
import type { ColumnarDataFrame } from '../../lib/api';
import {
  formatGrafanaValue,
  ResolvedFieldConfig,
  resolveFieldConfig,
} from '../../lib/grafanaTransforms';
import { t, translateGrafanaLabel } from '../../lib/i18n';
import { LazyEChart } from '../LazyEChart';
import {
  escHtml,
  GrafanaPanelBaseContext,
  interpolateRdYlGr,
  PanelHeader,
  resolveColLabel,
} from './utils';

function resolveMatcherName(spec: any): string | undefined {
  if (!spec) return undefined;
  if (spec.fixed) return String(spec.fixed);
  if (spec.matcher?.options != null) return String(spec.matcher.options);
  return undefined;
}

function resolveFrameBySpec(
  dataFrames: ColumnarDataFrame[],
  spec: any,
  xName: string,
  yName: string
): ColumnarDataFrame | undefined {
  const m = spec?.frame?.matcher;
  if (m?.id === 'byIndex' && m.options != null) {
    const idx = Number(m.options);
    if (Number.isInteger(idx) && dataFrames[idx]) return dataFrames[idx];
  } else if ((m?.id === 'byFrameRefID' || m?.id === 'byRefId') && m.options) {
    const found = dataFrames.find((f) => f.ref_id === String(m.options));
    if (found) return found;
  } else if (m?.id === 'byName' && m.options) {
    const found = dataFrames.find((f) => f.columns.some((c) => c.name === String(m.options)));
    if (found) return found;
  }
  return dataFrames.find(
    (f) => f.columns.some((c) => c.name === xName) && f.columns.some((c) => c.name === yName)
  );
}

type FrameMetaDesc = {
  kind: 'frame';
  frame: any;
  labels: string[];
  configs: any[];
};

type TableMetaDesc = {
  kind: 'table';
  table: any;
  labels: string[];
  configs: any[];
};

type PointMetaRef =
  | { desc: FrameMetaDesc; rowIdx: number }
  | { desc: TableMetaDesc; rowRef: any[] };

function resolvePointMeta(
  metaRef: PointMetaRef,
  settings: any,
  lang: any
): { label: string; text: string }[] {
  if (metaRef.desc.kind === 'frame') {
    const { frame, labels, configs } = metaRef.desc;
    const rowIdx = (metaRef as { desc: FrameMetaDesc; rowIdx: number }).rowIdx;
    const out: { label: string; text: string }[] = [];
    for (let idx = 0; idx < frame.columns.length; idx++) {
      const col = frame.columns[idx];
      if (col.name.endsWith('_id') || col.name.endsWith('_ts')) continue;
      const cfc = configs[idx];
      const u = cfc.unit || (col.kind === 'time' ? 'dateTimeAsLocal' : undefined);
      out.push({
        label: labels[idx],
        text: formatGrafanaValue(frame.cols[idx]?.[rowIdx], u, cfc.decimals, settings, cfc.mappings, lang),
      });
    }
    return out;
  }
  const { table, labels, configs } = metaRef.desc;
  const rowRef = (metaRef as { desc: TableMetaDesc; rowRef: any[] }).rowRef;
  return table.columns.map((_: any, idx: number) => ({
    label: labels[idx],
    text: formatGrafanaValue(
      rowRef[idx],
      configs[idx].unit,
      configs[idx].decimals,
      settings,
      configs[idx].mappings,
      lang
    ),
  }));
}

function buildPointItem(
  xv: number,
  yv: number,
  metaRef: PointMetaRef,
  cv?: number
) {
  return {
    value: cv !== undefined ? [xv, yv, cv] : [xv, yv],
    metaRef,
  };
}

export function XyChartPanel({ ctx }: { ctx: GrafanaPanelBaseContext }) {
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
    panelCls,
    gridStyle,
    infoOpen,
    popoverAlignLeft,
    onToggleInfo,
  } = ctx;

  const chartOption = useMemo(() => {
    const manualSeries =
      panel.options?.mapping === 'manual' && Array.isArray(panel.options?.series)
        ? panel.options.series
        : null;

    let xAxisName = '';
    let xAxisFc: ResolvedFieldConfig | undefined;
    let yAxisFc: ResolvedFieldConfig | undefined;
    const builtSeries: any[] = [];
    const visualMaps: any[] = [];

    if (manualSeries && manualSeries.length > 0) {
      manualSeries.forEach((sOpt: any, si: number) => {
        const xName: string | undefined = resolveMatcherName(sOpt?.x) || sOpt?.xField;
        const yName: string | undefined = resolveMatcherName(sOpt?.y) || sOpt?.yField;
        if (!xName || !yName) return;

        const frameMatch = resolveFrameBySpec(dataFrames, sOpt, xName, yName);
        const colorName = resolveMatcherName(sOpt?.color);
        let yFc: ResolvedFieldConfig;
        let xFc: ResolvedFieldConfig;
        const rawRows: { xv: number; yv: number; cv?: number; metaRef: PointMetaRef }[] = [];

        if (frameMatch) {
          const xi = frameMatch.columns.findIndex((c) => c.name === xName);
          const yi = frameMatch.columns.findIndex((c) => c.name === yName);
          if (xi < 0 || yi < 0) return;
          const ci = colorName ? frameMatch.columns.findIndex((c) => c.name === colorName) : -1;
          const colConfigsInFrame = frameMatch.columns.map((col) =>
            resolveFieldConfig(panel, { ...col, refId: frameMatch.ref_id }, vars, dynamicConfig, varTexts)
          );
          xFc = colConfigsInFrame[xi];
          yFc = colConfigsInFrame[yi];
          if (!xAxisName) {
            xAxisName = resolveColLabel(xFc, xName, lang);
            xAxisFc = xFc;
          }
          if (!yAxisFc) yAxisFc = yFc;

          const colLabels = frameMatch.columns.map(
            (c, idx) => resolveColLabel(colConfigsInFrame[idx], c.name, lang) || c.name
          );
          const metaDesc: FrameMetaDesc = {
            kind: 'frame',
            frame: frameMatch,
            labels: colLabels,
            configs: colConfigsInFrame,
          };

          for (let r = 0; r < frameMatch.row_count; r++) {
            const xvRaw = frameMatch.cols[xi]?.[r];
            const yvRaw = frameMatch.cols[yi]?.[r];
            if (xvRaw == null || yvRaw == null) continue;
            const xv = Number(xvRaw);
            const yv = Number(yvRaw);
            if (!Number.isFinite(xv) || !Number.isFinite(yv)) continue;
            const cvRaw = ci >= 0 ? Number(frameMatch.cols[ci]?.[r]) : undefined;
            const cv = cvRaw != null && Number.isFinite(cvRaw) ? cvRaw : undefined;
            rawRows.push({ xv, yv, cv, metaRef: { desc: metaDesc, rowIdx: r } });
          }
        } else {
          const xi = table.columns.findIndex((c) => c.name === xName);
          const yi = table.columns.findIndex((c) => c.name === yName);
          if (xi < 0 || yi < 0) return;
          xFc = colConfigs[xi];
          yFc = colConfigs[yi];
          if (!xAxisName) {
            xAxisName = resolveColLabel(xFc, xName, lang);
            xAxisFc = xFc;
          }
          if (!yAxisFc) yAxisFc = yFc;
          const ci = colorName ? table.columns.findIndex((c) => c.name === colorName) : -1;
          const colLabels = table.columns.map(
            (c, idx) => resolveColLabel(colConfigs[idx], c.name, lang) || c.name
          );
          const metaDesc: TableMetaDesc = {
            kind: 'table',
            table,
            labels: colLabels,
            configs: colConfigs,
          };
          for (const r of table.rows) {
            if (r[xi] == null || r[yi] == null) continue;
            const xv = Number(r[xi]);
            const yv = Number(r[yi]);
            if (!Number.isFinite(xv) || !Number.isFinite(yv)) continue;
            const cvRaw = ci >= 0 ? Number(r[ci]) : undefined;
            const cv = cvRaw != null && Number.isFinite(cvRaw) ? cvRaw : undefined;
            rawRows.push({ xv, yv, cv, metaRef: { desc: metaDesc, rowRef: r } });
          }
        }

        const refId = frameMatch?.ref_id || '';
        const isLine =
          yFc.xyShow === 'lines' ||
          Boolean(sOpt?.showLine) ||
          /median|trend|reg|curve|linear/i.test(refId) ||
          /trend|reg|curve|linear|median/i.test(yName);

        let cMin = Infinity;
        let cMax = -Infinity;
        if (!isLine && yFc.colorMode?.startsWith('continuous')) {
          for (const row of rawRows) {
            const v = row.cv ?? row.yv;
            if (v < cMin) cMin = v;
            if (v > cMax) cMax = v;
          }
        }

        if (isLine) {
          rawRows.sort((a, b) => a.xv - b.xv);
        }

        const isReverseRamp = yFc.colorMode === 'continuous-RdYlGr';
        const useContinuousMap =
          !isLine && Boolean(yFc.colorMode?.startsWith('continuous')) && Number.isFinite(cMin) && cMax > cMin;
        const dataItems = rawRows.map((row) =>
          buildPointItem(
            row.xv,
            row.yv,
            row.metaRef,
            useContinuousMap ? (row.cv ?? row.yv) : undefined
          )
        );

        if (useContinuousMap) {
          const ramp = [0, 0.25, 0.5, 0.75, 1].map((tVal) =>
            interpolateRdYlGr(isReverseRamp ? tVal : 1 - tVal, theme.isDark)
          );
          visualMaps.push({
            show: false,
            type: 'continuous',
            seriesIndex: builtSeries.length,
            dimension: 2,
            min: cMin,
            max: cMax,
            inRange: { color: ramp },
          });
        }

        const baseColor =
          yFc.color ||
          (isLine ? (theme.isDark ? '#f87171' : '#e11d48') : chartPalette[si % chartPalette.length]);
        const rawSName = sOpt?.name
          ? translateGrafanaLabel(lang, sOpt.name)
          : refId && /^median$/i.test(refId)
          ? lang === 'zh'
            ? '中位数趋势线'
            : 'Median'
          : resolveColLabel(yFc, yName, lang);
        const sName = builtSeries.some((s) => s.name === rawSName)
          ? lang === 'zh'
            ? `${rawSName} (${isLine ? '趋势' : refId || si + 1})`
            : `${rawSName} (${isLine ? 'Trend' : refId || si + 1})`
          : rawSName;

        builtSeries.push({
          name: sName,
          type: isLine ? 'line' : 'scatter',
          z: isLine ? 10 : 4,
          showSymbol: true,
          symbolSize: isLine ? 4 : Math.max(6, yFc.pointSize ?? 6),
          emphasis: isLine ? { scale: 1.5 } : { scale: 1.8 },
          lineStyle: isLine ? { width: yFc.lineWidth ?? 2, color: baseColor } : undefined,
          itemStyle: { color: baseColor, opacity: isLine ? 0.95 : 0.85 },
          large: !isLine && dataItems.length > 1500,
          largeThreshold: 1500,
          data: dataItems,
        });
      });
    }

    if (builtSeries.length === 0) {
      dataFrames.forEach((f, fi) => {
        const frameConfigs = f.columns.map((c) =>
          resolveFieldConfig(panel, { ...c, refId: f.ref_id }, vars, dynamicConfig, varTexts)
        );
        const frameLabels = f.columns.map(
          (c, idx) => resolveColLabel(frameConfigs[idx], c.name, lang) || c.name
        );
        const numCols = f.columns
          .map((c, idx) => ({ ...c, idx, fc: frameConfigs[idx] }))
          .filter((c) => c.kind === 'number' && !c.fc.hidden);
        if (numCols.length < 2) return;
        const xCol = numCols[0];
        if (!xAxisName) {
          xAxisName = frameLabels[xCol.idx];
          xAxisFc = xCol.fc;
        }
        const yc = numCols[1];
        if (!yAxisFc) yAxisFc = yc.fc;
        const pts: any[] = [];
        const metaDesc: FrameMetaDesc = {
          kind: 'frame',
          frame: f,
          labels: frameLabels,
          configs: frameConfigs,
        };
        for (let r = 0; r < f.row_count; r++) {
          const xv = Number(f.cols[xCol.idx]?.[r]);
          const yv = Number(f.cols[yc.idx]?.[r]);
          if (Number.isFinite(xv) && Number.isFinite(yv)) {
            pts.push(buildPointItem(xv, yv, { desc: metaDesc, rowIdx: r }));
          }
        }
        const isLine =
          yc.fc.xyShow === 'lines' ||
          /median|trend|reg|curve|est|fit/i.test(f.ref_id || yc.name);
        if (isLine) pts.sort((a, b) => a.value[0] - b.value[0]);
        const c =
          yc.fc.color ||
          (isLine ? (theme.isDark ? '#f87171' : '#e11d48') : chartPalette[fi % chartPalette.length]);
        const baseLbl = frameLabels[yc.idx];
        const sName = builtSeries.some((s) => s.name === baseLbl)
          ? lang === 'zh'
            ? `${baseLbl} (${isLine ? '趋势' : f.ref_id || fi + 1})`
            : `${baseLbl} (${isLine ? 'Trend' : f.ref_id || fi + 1})`
          : baseLbl;
        builtSeries.push({
          name: sName,
          type: isLine ? 'line' : 'scatter',
          z: isLine ? 10 : 4,
          showSymbol: true,
          symbolSize: isLine ? 4 : Math.max(6, yc.fc.pointSize ?? 6),
          emphasis: isLine ? { scale: 1.5 } : { scale: 1.8 },
          lineStyle: isLine ? { width: yc.fc.lineWidth ?? 2, color: c } : undefined,
          itemStyle: { color: c, opacity: isLine ? 0.95 : 0.85 },
          large: !isLine && pts.length > 1500,
          largeThreshold: 1500,
          data: pts,
        });
      });
    }

    const hasData = builtSeries.length > 0 && builtSeries.some((s) => Array.isArray(s.data) && s.data.length > 0);
    if (!hasData) return null;

    return {
      ...(visualMaps.length > 0 ? { visualMap: visualMaps } : {}),
      tooltip: {
        trigger: 'item',
        confine: true,
        axisPointer: {
          show: true,
          type: 'cross',
          lineStyle: { type: 'dashed', color: theme.grid },
        },
        formatter: (p: any) => {
          const meta: { label: string; text: string }[] | undefined = p?.data?.metaRef
            ? resolvePointMeta(p.data.metaRef, settings, lang)
            : p?.data?.meta;
          if (meta && meta.length > 0) {
            return [
              `<div style="font-weight:600;margin-bottom:4px">${escHtml(p.seriesName)}</div>`,
              ...meta.map(
                (m) =>
                  `<div style="display:flex;justify-content:space-between;gap:12px"><span>${escHtml(m.label)}</span><strong>${escHtml(m.text)}</strong></div>`
              ),
            ].join('');
          }
          const val = Array.isArray(p?.value) ? p.value : [];
          return `${escHtml(p.seriesName)}: (${escHtml(val[0] ?? '—')}, ${escHtml(val[1] ?? '—')})`;
        },
      },
      legend: {
        show: builtSeries.length > 1,
        type: 'plain',
        bottom: 0,
        icon: 'roundRect',
        itemWidth: 10,
        itemHeight: 3,
        itemGap: 12,
        textStyle: { color: theme.muted, fontSize: 11 },
      },
      grid: { left: 10, right: 14, top: 14, bottom: builtSeries.length > 1 ? 36 : 26, containLabel: true },
      xAxis: {
        type: 'value',
        name: xAxisName,
        nameLocation: 'middle',
        nameGap: 22,
        nameTextStyle: { color: theme.muted, fontSize: 10 },
        scale: true,
        axisLabel: {
          color: theme.muted,
          fontSize: 11,
          hideOverlap: true,
          formatter: (v: number) =>
            xAxisFc?.unit ? formatGrafanaValue(v, xAxisFc.unit, 0, settings, undefined, lang) : String(v),
        },
        splitLine: { lineStyle: { color: theme.grid, type: 'dashed' } },
      },
      yAxis: {
        type: 'value',
        scale: true,
        min: yAxisFc?.min,
        max: yAxisFc?.max,
        axisLabel: {
          color: theme.muted,
          fontSize: 11,
          hideOverlap: true,
          formatter: (v: number) =>
            yAxisFc?.unit ? formatGrafanaValue(v, yAxisFc.unit, 1, settings, undefined, lang) : String(v),
        },
        splitLine: { lineStyle: { color: theme.grid } },
      },
      series: builtSeries,
    };
  }, [
    panel,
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
        onToggleInfo={onToggleInfo}
        warning={ctx.partialError}
        warningRefs={ctx.partialRefs}
      />
      {chartOption ? (
        <LazyEChart height={chartHeight} lang={lang} option={chartOption} />
      ) : (
        <div class="is-size-7 has-text-grey has-text-centered py-5">{t(lang, 'common.no_data')}</div>
      )}
    </div>
  );
}
