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
  CanvasRenderer,
]);

interface Props {
  option: EChartsCoreOption;
  height?: number;
  onHoverTimeMs?: (tsMs: number | null) => void;
}

function withThemeTooltip(option: EChartsCoreOption, isDark: boolean): EChartsCoreOption {
  const tip = (option as any)?.tooltip;
  if (tip === false || tip?.show === false) {
    return { ...(option as any), animation: false };
  }
  const mergedTip = {
    appendToBody: true,
    confine: true,
    backgroundColor: isDark ? 'rgba(19, 23, 32, 0.96)' : 'rgba(255, 255, 255, 0.97)',
    borderColor: isDark ? 'rgba(148, 163, 184, 0.28)' : 'rgba(15, 23, 42, 0.14)',
    borderWidth: 1,
    padding: [8, 10],
    extraCssText: isDark
      ? 'box-shadow: 0 8px 24px rgba(0,0,0,0.45); border-radius: 8px; max-width: 360px;'
      : 'box-shadow: 0 8px 24px rgba(15,23,42,0.14); border-radius: 8px; max-width: 360px;',
    textStyle: {
      color: isDark ? '#e2e8f0' : '#1e293b',
      fontSize: 12,
      ...(tip?.textStyle || {}),
    },
    ...(tip && typeof tip === 'object' ? tip : {}),
  };
  return { ...(option as any), animation: false, tooltip: mergedTip };
}

export function EChart({ option, height = 240, onHoverTimeMs }: Props) {
  const hostRef = useRef<HTMLDivElement>(null);
  const chartRef = useRef<echarts.ECharts | null>(null);
  const hoverRef = useRef(onHoverTimeMs);
  hoverRef.current = onHoverTimeMs;
  const { isDark } = useThemeColors();

  useEffect(() => {
    const el = hostRef.current;
    if (!el) return;
    const chart = echarts.init(el, undefined, { renderer: 'canvas' });
    chartRef.current = chart;
    const raf = requestAnimationFrame(() => {
      if (chartRef.current === chart) chart.resize();
    });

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
      chartRef.current?.resize();
    });
    ro.observe(el);

    return () => {
      cancelAnimationFrame(raf);
      ro.disconnect();
      chart.dispose();
      chartRef.current = null;
    };
  }, []);

  useEffect(() => {
    const chart = chartRef.current;
    if (!chart) return;
    const nextOpt = withThemeTooltip(option, isDark);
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
  }, [option, isDark]);

  useEffect(() => {
    if (chartRef.current) {
      chartRef.current.resize();
    }
  }, [height]);

  return <div ref={hostRef} style={{ width: '100%', height: `${height}px`, minHeight: 0 }} />;
}
