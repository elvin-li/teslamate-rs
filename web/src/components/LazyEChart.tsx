import { useEffect, useRef, useState } from 'preact/hooks';
import type { EChartsCoreOption } from 'echarts/core';
import { Lang, t } from '../lib/i18n';

export interface LazyEChartProps {
  option: EChartsCoreOption;
  height?: number;
  onHoverTimeMs?: (tsMs: number | null) => void;
  onResizeWidth?: (widthPx: number) => void;
  eager?: boolean;
  lang?: Lang;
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

export function preloadEChart() {
  loadEChart().catch(() => {});
}

export function LazyEChart({
  option,
  height = 240,
  onHoverTimeMs,
  onResizeWidth,
  eager = false,
  lang = 'en',
}: LazyEChartProps) {
  const boxRef = useRef<HTMLDivElement>(null);
  const [nearView, setNearView] = useState(
    () => Boolean(eager) || typeof IntersectionObserver === 'undefined'
  );
  const [Comp, setComp] = useState<((props: LazyEChartProps) => any) | null>(() => cachedEChart);
  const [loadErr, setLoadErr] = useState<string | null>(null);
  const [retryNonce, setRetryNonce] = useState(0);

  useEffect(() => {
    if (nearView) return;
    const el = boxRef.current;
    if (!el || typeof IntersectionObserver === 'undefined') {
      setNearView(true);
      return;
    }
    const io = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) {
          setNearView(true);
          io.disconnect();
        }
      },
      { rootMargin: '100% 0px' }
    );
    io.observe(el);
    return () => io.disconnect();
  }, [nearView]);

  useEffect(() => {
    if (!nearView || Comp || loadErr) return;
    let alive = true;
    loadEChart()
      .then((loaded) => {
        if (alive) {
          setLoadErr(null);
          setComp(() => loaded);
        }
      })
      .catch((err) => {
        if (alive) {
          setLoadErr(err?.message || String(err || 'load error'));
        }
      });
    return () => {
      alive = false;
    };
  }, [nearView, Comp, loadErr, retryNonce]);

  if (loadErr) {
    return (
      <div
        ref={boxRef}
        style={{ height: `${height}px` }}
        class="is-size-7 has-text-danger is-flex is-flex-direction-column is-justify-content-center is-align-items-center"
      >
        <span>{lang === 'zh' ? '图表脚本加载失败' : 'Failed to load chart module'}</span>
        <button
          type="button"
          class="button is-small is-light mt-2"
          onClick={() => {
            setLoadErr(null);
            setRetryNonce((n) => n + 1);
          }}
        >
          {t(lang, 'common.retry')}
        </button>
      </div>
    );
  }

  if (!nearView || !Comp) {
    return (
      <div
        ref={boxRef}
        style={{ height: `${height}px` }}
        class="is-size-7 has-text-grey has-text-centered py-5"
      >
        …
      </div>
    );
  }
  return <Comp option={option} height={height} onHoverTimeMs={onHoverTimeMs} onResizeWidth={onResizeWidth} />;
}
