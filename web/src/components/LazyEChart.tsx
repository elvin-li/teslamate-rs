import { useEffect, useState } from 'preact/hooks';
import type { EChartsCoreOption } from 'echarts/core';

export interface LazyEChartProps {
  option: EChartsCoreOption;
  height?: number;
  onHoverTimeMs?: (tsMs: number | null) => void;
}

let cachedEChart: ((props: LazyEChartProps) => any) | null = null;
let pendingLoad: Promise<(props: LazyEChartProps) => any> | null = null;

function loadEChart(): Promise<(props: LazyEChartProps) => any> {
  if (cachedEChart) return Promise.resolve(cachedEChart);
  if (!pendingLoad) {
    pendingLoad = import('./EChart')
      .then((m) => {
        cachedEChart = m.EChart;
        return cachedEChart;
      })
      .catch((err) => {
        pendingLoad = null;
        throw err;
      });
  }
  return pendingLoad;
}

export function LazyEChart({ option, height = 240, onHoverTimeMs }: LazyEChartProps) {
  const [Comp, setComp] = useState<((props: LazyEChartProps) => any) | null>(() => cachedEChart);

  useEffect(() => {
    if (Comp) return;
    let alive = true;
    loadEChart()
      .then((loaded) => {
        if (alive) setComp(() => loaded);
      })
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [Comp]);

  if (!Comp) {
    return (
      <div style={{ height: `${height}px` }} class="is-size-7 has-text-grey has-text-centered py-5">
        …
      </div>
    );
  }
  return <Comp option={option} height={height} onHoverTimeMs={onHoverTimeMs} />;
}
