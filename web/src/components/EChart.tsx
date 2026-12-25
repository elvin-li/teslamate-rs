import { useEffect, useRef } from 'preact/hooks';
import * as echarts from 'echarts/core';
import type { EChartsCoreOption } from 'echarts/core';
import {
  LineChart,
  BarChart,
  ScatterChart,
  PieChart,
  GaugeChart,
  HeatmapChart,
  CandlestickChart,
} from 'echarts/charts';
import {
  TitleComponent,
  TooltipComponent,
  GridComponent,
  LegendComponent,
  VisualMapComponent,
  MarkLineComponent,
  AxisPointerComponent,
} from 'echarts/components';
import { CanvasRenderer } from 'echarts/renderers';
import { useThemeColors } from '../lib/themeStore';
export { useThemeColors };

echarts.use([
  LineChart,
  BarChart,
  ScatterChart,
  PieChart,
  GaugeChart,
  HeatmapChart,
  CandlestickChart,
  TitleComponent,
  TooltipComponent,
  GridComponent,
  LegendComponent,
  VisualMapComponent,
  MarkLineComponent,
  AxisPointerComponent,
  CanvasRenderer,
]);

interface Props {
  option: EChartsCoreOption;
  height?: number;
  onHoverTimeMs?: (tsMs: number | null) => void;
  onResizeWidth?: (widthPx: number) => void;
}

function withThemeTooltip(
  option: EChartsCoreOption,
  isDark: boolean,
  surface: string,
  border: string,
  text: string
): EChartsCoreOption {
  const tip = (option as any)?.tooltip;
  if (tip === false || tip?.show === false) {
    return { ...(option as any), animation: false };
  }
  const mergedTip = {
    appendToBody: true,
    confine: true,
    backgroundColor: surface,
    borderColor: border,
    borderWidth: 1,
    padding: [9, 12],
    axisPointer: {
      type: 'line',
      lineStyle: {
        color: isDark ? 'rgba(148, 163, 184, 0.35)' : 'rgba(100, 116, 139, 0.32)',
        width: 1,
        type: 'dashed',
      },
      ...(tip?.axisPointer || {}),
    },
    extraCssText: isDark
      ? 'box-shadow: 0 12px 28px rgba(0,0,0,0.52); border-radius: 10px; max-width: 360px; font-variant-numeric: tabular-nums;'
      : 'box-shadow: 0 12px 28px rgba(15,23,42,0.14); border-radius: 10px; max-width: 360px; font-variant-numeric: tabular-nums;',
    textStyle: {
      color: text,
      fontSize: 12,
      ...(tip?.textStyle || {}),
    },
    ...(tip && typeof tip === 'object' ? tip : {}),
  };
  return { ...(option as any), animation: false, tooltip: mergedTip };
}

export function EChart({ option, height = 240, onHoverTimeMs, onResizeWidth }: Props) {
  const hostRef = useRef<HTMLDivElement>(null);
  const chartRef = useRef<echarts.ECharts | null>(null);
  const lastSizeRef = useRef<{ w: number; h: number }>({ w: 0, h: 0 });
  const resizeRafRef = useRef<number | null>(null);
  const hoverRef = useRef(onHoverTimeMs);
  hoverRef.current = onHoverTimeMs;
  const resizeWidthCbRef = useRef(onResizeWidth);
  resizeWidthCbRef.current = onResizeWidth;
  const { isDark, surface, border, text } = useThemeColors();

  const scheduleResize = () => {
    if (resizeRafRef.current != null) return;
    resizeRafRef.current = requestAnimationFrame(() => {
      resizeRafRef.current = null;
      const el = hostRef.current;
      const ch = chartRef.current;
      if (!el || !ch) return;
      const w = Math.round(el.clientWidth);
      const h = Math.round(el.clientHeight);
      if (w <= 0 || h <= 0) {
        lastSizeRef.current = { w: 0, h: 0 };
        return;
      }
      if (w !== lastSizeRef.current.w || h !== lastSizeRef.current.h) {
        const widthChanged = w !== lastSizeRef.current.w;
        lastSizeRef.current = { w, h };
        ch.resize({ width: w, height: h });
        if (widthChanged) resizeWidthCbRef.current?.(w);
      }
    });
  };

  useEffect(() => {
    const el = hostRef.current;
    if (!el) return;
    const chart = echarts.init(el, undefined, { renderer: 'canvas' });
    chartRef.current = chart;
    const initW = Math.round(el.clientWidth);
    const initH = Math.round(el.clientHeight);
    lastSizeRef.current = { w: initW, h: initH };
    if (initW > 0) resizeWidthCbRef.current?.(initW);

    chart.on('updateAxisPointer', (ev: any) => {
      if (!hoverRef.current) return;
      const val = ev?.axesInfo?.[0]?.value;
      if (typeof val === 'number' && val > 1_000_000_000_000) {
        hoverRef.current(val);
      }
    });
    chart.on('globalout', () => {
      hoverRef.current?.(null);
    });

    const ro = new ResizeObserver(() => {
      scheduleResize();
    });
    ro.observe(el);

    return () => {
      if (resizeRafRef.current != null) {
        cancelAnimationFrame(resizeRafRef.current);
        resizeRafRef.current = null;
      }
      ro.disconnect();
      chartRef.current?.dispose();
      chartRef.current = null;
      lastSizeRef.current = { w: 0, h: 0 };
    };
  }, []);

  useEffect(() => {
    const chart = chartRef.current;
    if (!chart) return;
    const nextOpt = withThemeTooltip(option, isDark, surface, border, text);
    try {
      chart.setOption(nextOpt, true);
    } catch (err) {
      const el = hostRef.current;
      if (!el) {
        console.error('EChart setOption error:', err);
        return;
      }
      try {
        chart.dispose();
        const rebuilt = echarts.init(el, undefined, { renderer: 'canvas' });
        chartRef.current = rebuilt;
        lastSizeRef.current = {
          w: Math.round(el.clientWidth),
          h: Math.round(el.clientHeight),
        };
        rebuilt.on('updateAxisPointer', (ev: any) => {
          if (!hoverRef.current) return;
          const val = ev?.axesInfo?.[0]?.value;
          if (typeof val === 'number' && val > 1_000_000_000_000) {
            hoverRef.current(val);
          }
        });
        rebuilt.on('globalout', () => {
          hoverRef.current?.(null);
        });
        rebuilt.setOption(nextOpt, true);
      } catch (retryErr) {
        console.error('EChart setOption retry failed:', retryErr);
      }
    }
  }, [option, isDark, surface, border, text]);

  useEffect(() => {
    if (chartRef.current) {
      scheduleResize();
    }
  }, [height]);

  return <div ref={hostRef} style={{ width: '100%', height: `${height}px`, minHeight: 0 }} />;
}
