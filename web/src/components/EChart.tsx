import { useEffect, useRef, useState } from 'preact/hooks';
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
    surface: isDark ? '#181b1f' : '#ffffff',
  };
}

interface Props {
  option: EChartsCoreOption;
  height?: number;
  onHoverTimeMs?: (tsMs: number | null) => void;
}

export function EChart({ option, height = 240, onHoverTimeMs }: Props) {
  const hostRef = useRef<HTMLDivElement>(null);
  const chartRef = useRef<echarts.ECharts | null>(null);
  const hoverRef = useRef(onHoverTimeMs);
  hoverRef.current = onHoverTimeMs;

  useEffect(() => {
    const el = hostRef.current;
    if (!el) return;
    const chart = echarts.init(el, undefined, { renderer: 'canvas' });
    chartRef.current = chart;
    chart.setOption(option, true);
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
    if (chartRef.current) {
      chartRef.current.setOption(option, true);
      chartRef.current.resize();
    }
  }, [option, height]);

  return <div ref={hostRef} style={{ width: '100%', height: `${height}px` }} />;
}
