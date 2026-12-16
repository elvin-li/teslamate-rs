import { useEffect, useRef } from 'preact/hooks';
import uPlot from 'uplot';

interface Props {
  options: Omit<uPlot.Options, 'width' | 'height'>;
  data: uPlot.AlignedData;
  height?: number;
  onCursorIdx?: (idx: number | null) => void;
}

export function UPlotChart({ options, data, height = 260, onCursorIdx }: Props) {
  const hostRef = useRef<HTMLDivElement>(null);
  const plotRef = useRef<uPlot | null>(null);
  const cbRef = useRef(onCursorIdx);
  cbRef.current = onCursorIdx;

  useEffect(() => {
    const el = hostRef.current;
    if (!el) return;

    const width = Math.max(el.clientWidth || 320, 280);
    const merged: uPlot.Options = {
      ...options,
      width,
      height,
      hooks: {
        ...options.hooks,
        setCursor: [
          (u) => {
            if (cbRef.current) cbRef.current(u.cursor.idx ?? null);
          },
        ],
      },
    };

    const u = new uPlot(merged, data, el);
    plotRef.current = u;

    const ro = new ResizeObserver((entries) => {
      const w = entries[0]?.contentRect.width;
      if (w && w > 60 && plotRef.current) {
        plotRef.current.setSize({ width: Math.floor(w), height });
      }
    });
    ro.observe(el);

    return () => {
      ro.disconnect();
      u.destroy();
      plotRef.current = null;
    };
  }, [options, data, height]);

  return <div ref={hostRef} style={{ width: '100%', overflow: 'hidden' }} />;
}
