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
  TooltipComponent,
  GridComponent,
  LegendComponent,
  VisualMapComponent,
  DataZoomComponent,
  MarkLineComponent,
} from 'echarts/components';
import { CanvasRenderer } from 'echarts/renderers';

echarts.use([
  LineChart,
  BarChart,
  ScatterChart,
  PieChart,
  GaugeChart,
  HeatmapChart,
  CandlestickChart,
  TooltipComponent,
  GridComponent,
  LegendComponent,
  VisualMapComponent,
  DataZoomComponent,
  MarkLineComponent,
  CanvasRenderer,
]);

export function useThemeColors() {
  const isDark =
    typeof document !== 'undefined' &&
    document.documentElement.getAttribute('data-theme') !== 'light';
  return {
    isDark,
    text: isDark ? '#ccccdc' : '#2a2e33',
    muted: isDark ? '#8e8e9e' : '#6b7280',
    grid: isDark ? 'rgba(204,204,220,0.1)' : 'rgba(36,41,46,0.1)',
    surface: isDark ? '#181b1f' : '#ffffff',
  };
}

interface Props {
  option: EChartsCoreOption;
  height?: number;
  className?: string;
}

export function EChart({ option, height = 240, className = '' }: Props) {
  const hostRef = useRef<HTMLDivElement>(null);
  const chartRef = useRef<echarts.ECharts | null>(null);

  useEffect(() => {
    const el = hostRef.current;
    if (!el) return;
    const chart = echarts.init(el, undefined, { renderer: 'canvas' });
    chartRef.current = chart;
    chart.setOption(option, true);

    const ro = new ResizeObserver(() => {
      chartRef.current?.resize();
    });
    ro.observe(el);

    return () => {
      ro.disconnect();
      chart.dispose();
      chartRef.current = null;
    };
  }, []);

  useEffect(() => {
    if (chartRef.current) {
      chartRef.current.setOption(option, true);
    }
  }, [option]);

  return (
    <div
      ref={hostRef}
      class={className}
      style={{ width: '100%', height: `${height}px` }}
    />
  );
}
