import { useEffect, useId, useMemo, useRef, useState } from 'preact/hooks';
import L from 'leaflet';
import type { OverviewStateSpan, TimeRangeQuery, VehicleSummary } from '../lib/api';
import { gcj02ToWgs84, wgs84ToGcj02 } from '../lib/coords';
import { addBaseTileLayer } from '../lib/tiles';
import { Lang, t, translateVehicleState } from '../lib/i18n';
import { useThemeColors } from '../lib/themeStore';
import { NavIcon, StatusPill } from './TeslaIcons';
import { escHtml } from './grafana/utils';

/** Official TeslaMate wordmark SVG from elixir/priv/static/images/logo.svg */
export function TmLogoSvg({ height = 16 }: { height?: number }) {
  return (
    <svg
      viewBox="0 0 300 37.13786316"
      xmlns="http://www.w3.org/2000/svg"
      style={{ height: `${height}px`, width: 'auto', display: 'block' }}
      aria-label="TeslaMate"
    >
      <path
        d="m-144.72-43.71h-32.1l-.96 7.74h11.16l-4.38 35.97h9.72l4.44-35.97h11.1zm34.74 7.53.96-7.53h-26.04l-5.4 43.71h26.1l.96-7.53h-16.29l1.32-10.83h12.33l.96-7.26h-12.39l1.32-10.56zm33.54 1.23 2.94-4.02c-.58-.74-1.29-1.42-2.13-2.05s-1.77-1.18-2.79-1.64-2.11-.82-3.28-1.08-2.38-.39-3.62-.39c-2.42 0-4.6.41-6.54 1.23s-3.59 1.92-4.95 3.3-2.41 2.97-3.13 4.76c-.73 1.78-1.1 3.65-1.1 5.59 0 1.68.23 3.1.68 4.25.45 1.14 1.04 2.12 1.77 2.91.72.78 1.56 1.43 2.5 1.92.94.48 1.9.91 2.88 1.27s1.94.7 2.88 1.01c.94.3 1.78.66 2.51 1.06.72.4 1.31.89 1.77 1.47.45.58.67 1.32.67 2.22 0 1.94-.49 3.41-1.48 4.4s-2.4 1.48-4.22 1.48c-1.24 0-2.28-.19-3.13-.58s-1.6-.83-2.24-1.29c-.64-.47-1.22-.9-1.75-1.29s-1.08-.59-1.64-.59c-.42 0-.84.11-1.26.33s-.76.5-1.02.84l-3.48 4.56c.7.86 1.55 1.64 2.55 2.34s2.08 1.3 3.26 1.82c1.17.51 2.39.9 3.66 1.18s2.53.42 3.79.42c2.54 0 4.82-.43 6.86-1.27 2.03-.85 3.75-2 5.17-3.45s2.51-3.15 3.27-5.09 1.14-4.01 1.14-6.21c0-1.54-.22-2.86-.67-3.96-.46-1.1-1.05-2.04-1.8-2.82s-1.6-1.43-2.55-1.95c-.96-.52-1.92-.98-2.91-1.38s-1.96-.77-2.9-1.11-1.78-.71-2.53-1.12c-.75-.42-1.35-.89-1.8-1.43s-.68-1.21-.68-2.01c0-.74.12-1.42.35-2.04.22-.62.57-1.16 1.03-1.62s1.04-.82 1.73-1.08 1.49-.39 2.41-.39c1 0 1.87.15 2.61.45s1.4.63 1.96.99c.58.36 1.09.69 1.55.99s.92.45 1.38.45c.48 0 .89-.11 1.24-.33.36-.22.7-.57 1.04-1.05zm19.8 27.15 4.44-35.91h-9.78l-5.4 43.71h24.48l.96-7.8zm61.26 7.8-10.14-43.71h-10.02l-20.88 43.71h7.68c.78 0 1.49-.22 2.13-.64.64-.43 1.07-.93 1.29-1.49l3.24-7.86h14.85l1.35 7.86c.1.64.41 1.16.92 1.55s1.18.58 2.02.58zm-23.97-16.65 5.13-12.42c.1-.24.26-.61.5-1.11.23-.5.47-1.04.72-1.62.24-.58.5-1.17.76-1.78.26-.62.47-1.16.63-1.64.14.88.32 1.86.53 2.93.21 1.06.4 2.12.58 3.16l2.13 12.48zm56.01-2.55-7.68-23.01c-.12-.38-.27-.67-.45-.87s-.4-.34-.64-.43c-.25-.09-.54-.15-.86-.17s-.69-.03-1.11-.03h-7.44l-5.4 43.71h8.64l3-25.59c.06-.52.11-1.1.14-1.74s.06-1.3.1-1.98l7.68 22.62c.22.66.62 1.16 1.19 1.5s1.23.51 1.99.51h1.32c.76 0 1.46-.16 2.1-.49s1.16-.84 1.56-1.52l13.14-22.56c-.16.7-.3 1.37-.43 2.03-.14.65-.23 1.24-.29 1.78l-3.06 25.44h8.58l5.4-43.71h-7.68c-.56 0-1.14.08-1.74.24s-1.1.58-1.5 1.26l-13.38 23.01c-.38.64-.74 1.28-1.09 1.92s-.69 1.29-1.01 1.95c-.3-1.32-.66-2.61-1.08-3.87zm71.7 19.2-10.14-43.71h-10.02l-20.88 43.71h7.68c.78 0 1.49-.22 2.13-.64.64-.43 1.07-.93 1.29-1.49l3.24-7.86h14.85l1.35 7.86c.1.64.4 1.16.92 1.55.51.39 1.18.58 2.02.58zm-23.97-16.65 5.13-12.42c.1-.24.26-.61.49-1.11.24-.5.48-1.04.73-1.62.24-.58.5-1.17.76-1.78.26-.62.47-1.16.63-1.64.14.88.32 1.86.52 2.93.22 1.06.41 2.12.59 3.16l2.13 12.48zm62.49-27.06h-32.1l-.96 7.74h11.16l-4.38 35.97h9.72l4.44-35.97h11.1zm34.74 7.53.96-7.53h-26.04l-5.4 43.71h26.1l.96-7.53h-16.29l1.32-10.83h12.33l.96-7.26h-12.39l1.32-10.56z"
        fill="currentColor"
        transform="matrix(.8325 0 0 .8325 148.00185 36.738225)"
      />
    </svg>
  );
}

export function CarStatusIcons({ car, lang = 'en' }: { car: VehicleSummary; lang?: Lang }) {
  return (
    <div class="icons is-flex is-align-items-center" style={{ gap: '0.32rem', flexWrap: 'wrap' }}>
      {car.is_climate_on && (
        <StatusPill
          title={car.is_preconditioning ? t(lang, 'icon.preconditioning') : t(lang, 'icon.climate')}
          tone="info"
        >
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round">
            <path d="M12 2v20M5.2 6l13.6 12M18.8 6L5.2 18" />
          </svg>
        </StatusPill>
      )}
      {car.sentry_mode && (
        <StatusPill title={t(lang, 'icon.sentry')} tone="danger">
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none">
            <circle cx="12" cy="12" r="9" stroke="currentColor" stroke-width="2" />
            <circle cx="12" cy="12" r="4" fill="#ef4444" />
            <circle cx="13.2" cy="10.8" r="1.2" fill="#ffffff" />
          </svg>
        </StatusPill>
      )}
      {car.plugged_in && (
        <StatusPill
          title={car.charge_port_door_open ? t(lang, 'icon.plugged_open') : t(lang, 'icon.plugged')}
          tone="success"
        >
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
            <path d="M9 3v4m6-4v4M7 7h10v3.5a5 5 0 0 1-10 0V7Zm5 8.5V21" />
          </svg>
        </StatusPill>
      )}
      {car.doors_open && (
        <StatusPill title={t(lang, 'icon.doors_open')} tone="warning">
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
            <path d="M6 20V5a2 2 0 0 1 2-2h6l4 4v13H6Zm10-7h.01" />
          </svg>
        </StatusPill>
      )}
      {car.windows_open && (
        <StatusPill title={t(lang, 'icon.windows_open')} tone="warning">
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
            <rect x="4" y="4" width="16" height="16" rx="2" />
            <path d="M4 12h16M12 4v8" />
          </svg>
        </StatusPill>
      )}
      {(car.trunk_open || car.frunk_open) && (
        <StatusPill
          title={car.trunk_open ? t(lang, 'icon.trunk_open') : t(lang, 'icon.frunk_open')}
          tone="warning"
        >
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
            <path d="M4 15h16l-2-5H6l-2 5Zm0 0v3m16-3v3M8 10V6l6-2" />
          </svg>
        </StatusPill>
      )}
      {car.locked !== null && (
        <StatusPill
          title={car.locked ? t(lang, 'icon.locked') : t(lang, 'icon.unlocked')}
          tone={car.locked ? 'neutral' : 'warning'}
        >
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
            {car.locked ? (
              <path d="M7 11V7a5 5 0 0 1 10 0v4M5 11h14v9H5v-9Z" />
            ) : (
              <path d="M7 11V7a5 5 0 0 1 9.5-2M5 11h14v9H5v-9Z" />
            )}
          </svg>
        </StatusPill>
      )}
      {car.update_available && (
        <StatusPill
          title={`${t(lang, 'icon.update')}${car.update_version ? `: ${car.update_version}` : ''}`}
          tone="success"
        >
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
            <path d="M12 4v10m0 0-4-4m4 4 4-4M5 18h14" />
          </svg>
        </StatusPill>
      )}
      {!car.healthy && (
        <StatusPill title={t(lang, 'icon.unhealthy')} tone="danger">
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
            <path d="M12 9v4m0 4h.01M10.3 3.9 2.2 18a2 2 0 0 0 1.7 3h16.2a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0Z" />
          </svg>
        </StatusPill>
      )}
    </div>
  );
}

export function StatPanel({
  title,
  value,
  sub,
  color,
}: {
  title: string;
  value: string;
  sub?: string;
  color?: string;
}) {
  return (
    <div class="gf-panel" style={{ height: '100%' }}>
      <div class="gf-panel-title">{title}</div>
      <div
        class="has-text-centered py-2"
        style={{
          flex: 1,
          display: 'flex',
          flexDirection: 'column',
          alignItems: 'center',
          justifyContent: 'center',
        }}
      >
        <div class="gf-stat-value" style={color ? { color } : undefined}>
          {value}
        </div>
        {sub && <div class="is-size-7 has-text-grey mt-1">{sub}</div>}
      </div>
    </div>
  );
}

const STATE_COLORS: Record<string, string> = {
  online: '#38bdf8',
  asleep: '#64748b',
  suspended: '#eab308',
  offline: '#94a3b8',
  driving: '#3b82f6',
  charging: '#10b981',
  updating: '#818cf8',
};

export function StateTimelinePanel({
  title = 'States',
  spans,
  lang = 'en',
  height = 104,
  warning,
  warningRefs,
}: {
  title?: string;
  spans: OverviewStateSpan[];
  lang?: Lang;
  height?: number;
  warning?: string | null;
  warningRefs?: string[];
}) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [hoverInfo, setHoverInfo] = useState<string | null>(null);
  const { accent } = useThemeColors();

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || !spans.length) return;

    const draw = () => {
      const parent = canvas.parentElement;
      const cssW = Math.max(240, parent?.clientWidth || canvas.clientWidth || 600);
      const cssH = 22;
      const dpr = Math.min(2, window.devicePixelRatio || 1);
      canvas.width = Math.floor(cssW * dpr);
      canvas.height = Math.floor(cssH * dpr);
      canvas.style.width = `${cssW}px`;
      canvas.style.height = `${cssH}px`;
      const ctx = canvas.getContext('2d');
      if (!ctx) return;
      ctx.scale(dpr, dpr);
      ctx.clearRect(0, 0, cssW, cssH);

      const minMs = spans[0].start_ms;
      let maxMs = minMs + 1;
      for (let i = 0; i < spans.length; i++) {
        if (spans[i].end_ms > maxMs) maxMs = spans[i].end_ms;
      }
      const total = Math.max(1, maxMs - minMs);

      for (const s of spans) {
        const x0 = ((s.start_ms - minMs) / total) * cssW;
        const x1 = ((s.end_ms - minMs) / total) * cssW;
        const w = Math.max(1.2, x1 - x0);
        ctx.fillStyle = (s as any).color || STATE_COLORS[s.state] || accent;
        ctx.fillRect(x0, 0, w, cssH);
      }
    };

    draw();
    const ro = new ResizeObserver(draw);
    if (canvas.parentElement) ro.observe(canvas.parentElement);
    return () => ro.disconnect();
  }, [spans, accent]);

  const { minMs, maxMs, legendKeys } = useMemo(() => {
    if (!spans.length) {
      return { minMs: 0, maxMs: 1, legendKeys: Object.keys(STATE_COLORS) };
    }
    const min = spans[0].start_ms;
    let max = min + 1;
    for (let i = 0; i < spans.length; i++) {
      if (spans[i].end_ms > max) max = spans[i].end_ms;
    }
    const presentStates = Array.from(new Set(spans.map((s) => s.state)));
    return {
      minMs: min,
      maxMs: max,
      legendKeys: presentStates.length ? presentStates : Object.keys(STATE_COLORS),
    };
  }, [spans]);

  if (!spans.length) {
    return (
      <div class="gf-panel" style={{ height: '100%' }}>
        {title && <div class="gf-panel-head"><div class="gf-panel-title">{title}</div></div>}
        <div class="is-size-7 has-text-centered py-4 has-text-grey">{t(lang, 'common.no_data')}</div>
      </div>
    );
  }

  function onMouseMove(e: MouseEvent) {
    const canvas = canvasRef.current;
    if (!canvas || !spans.length) return;
    const rect = canvas.getBoundingClientRect();
    if (rect.width <= 0) return;
    const ratio = Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width));
    const ts = minMs + ratio * (maxMs - minMs);
    // Binary search or scan last span starting <= ts
    let lo = 0;
    let hi = spans.length - 1;
    let hit = spans[0];
    while (lo <= hi) {
      const mid = (lo + hi) >> 1;
      if (spans[mid].start_ms <= ts) {
        hit = spans[mid];
        lo = mid + 1;
      } else {
        hi = mid - 1;
      }
    }
    const mins = Math.max(1, Math.round((hit.end_ms - hit.start_ms) / 60_000));
    const stLbl = translateVehicleState(lang, hit.state).label;
    const minUnit = lang === 'zh' ? '分钟' : 'min';
    setHoverInfo(`${stLbl} · ${new Date(hit.start_ms).toLocaleString()} (${mins} ${minUnit})`);
  }

  return (
    <div class="gf-panel" style={{ height: '100%', minHeight: `${Math.min(96, height)}px`, justifyContent: 'space-between' }}>
      {(title || warning) && (
        <div class="gf-panel-head">
          <div class="gf-panel-title">{title}</div>
          {warning && (
            <span class="gf-panel-warn-badge" title={warning} role="status">
              {warningRefs?.length
                ? `${t(lang, 'common.partial_data')} (${warningRefs.join(', ')})`
                : t(lang, 'common.partial_data')}
            </span>
          )}
        </div>
      )}
      <div style={{ width: '100%' }}>
        <div class="gf-state-ribbon" style={{ position: 'relative', borderRadius: '4px', overflow: 'hidden' }}>
          <canvas
            ref={canvasRef}
            onMouseMove={onMouseMove}
            onMouseLeave={() => setHoverInfo(null)}
            style={{ display: 'block', cursor: 'crosshair' }}
          />
        </div>
        <div class="is-flex is-justify-content-space-between is-size-7 has-text-grey mt-1 is-tabular" style={{ fontSize: '0.68rem' }}>
          <span>{new Date(minMs).toLocaleDateString()} {new Date(minMs).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })}</span>
          <span class="has-text-weight-medium" style={{ color: 'var(--bulma-text-strong)' }}>{hoverInfo || ''}</span>
          <span>{new Date(maxMs).toLocaleDateString()} {new Date(maxMs).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })}</span>
        </div>
      </div>
      <div class="is-flex is-flex-wrap-wrap mt-1 is-size-7" style={{ gap: '0.65rem' }}>
        {legendKeys.map((k) => {
          const hitColor = (spans.find((sp) => sp.state === k) as any)?.color;
          return (
            <span key={k} class="is-inline-flex is-align-items-center" style={{ gap: '0.3rem' }}>
              <span style={{ width: '9px', height: '9px', background: hitColor || STATE_COLORS[k] || accent, borderRadius: '2px', display: 'inline-block' }} />
              <span>{translateVehicleState(lang, k).label}</span>
            </span>
          );
        })}
      </div>
    </div>
  );
}

function toLocalDatetimeInputValue(raw: string | undefined, endOfDay: boolean): string {
  if (!raw) return '';
  const s = raw.trim();
  if (/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}$/.test(s)) return s;
  if (/^\d{4}-\d{2}-\d{2}$/.test(s)) return `${s}T${endOfDay ? '23:59' : '00:00'}`;
  const d = /^\d{10,13}$/.test(s)
    ? new Date(s.length <= 10 ? Number(s) * 1000 : Number(s))
    : new Date(s);
  if (Number.isNaN(d.getTime())) return s.slice(0, 16);
  const yyyy = d.getFullYear();
  const mm = String(d.getMonth() + 1).padStart(2, '0');
  const dd = String(d.getDate()).padStart(2, '0');
  const hh = String(d.getHours()).padStart(2, '0');
  const mi = String(d.getMinutes()).padStart(2, '0');
  return `${yyyy}-${mm}-${dd}T${hh}:${mi}`;
}

function isReversedRange(fromStr: string, toStr: string): boolean {
  const f = fromStr.trim();
  const t0 = toStr.trim();
  if (!f || !t0) return false;
  const fMs = new Date(f).getTime();
  const tMs = new Date(t0).getTime();
  return Number.isFinite(fMs) && Number.isFinite(tMs) && fMs > tMs;
}

export function TimeRangeBar({
  value,
  defaultRangeKey,
  onChange,
  lang = 'en',
}: {
  value: TimeRangeQuery;
  defaultRangeKey?: string;
  onChange: (next: TimeRangeQuery) => void;
  lang?: Lang;
}) {
  const presets = [
    { key: '6h', label: t(lang, 'range.6h') },
    { key: '24h', label: t(lang, 'range.24h') },
    { key: '7d', label: t(lang, 'range.7d') },
    { key: '30d', label: t(lang, 'range.30d') },
    { key: '90d', label: t(lang, 'range.90d') },
    { key: '6M', label: t(lang, 'range.6M') },
    { key: '1y', label: t(lang, 'range.1y') },
    { key: 'all', label: t(lang, 'range.all') },
  ];
  const [fromIn, setFromIn] = useState(() => toLocalDatetimeInputValue(value.from, false));
  const [toIn, setToIn] = useState(() => toLocalDatetimeInputValue(value.to, true));
  const hasAppliedCustom = Boolean(value.from || value.to);
  const [customOpen, setCustomOpen] = useState(() => hasAppliedCustom);
  const [rangeErr, setRangeErr] = useState<string | null>(null);
  const errId = useId();
  const panelId = useId();
  const fromRef = useRef<HTMLInputElement>(null);
  const presetsRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    setFromIn(toLocalDatetimeInputValue(value.from, false));
    setToIn(toLocalDatetimeInputValue(value.to, true));
    setRangeErr(null);
  }, [value.from, value.to]);

  const activeKey = value.range || defaultRangeKey;

  useEffect(() => {
    if (hasAppliedCustom) return;
    const container = presetsRef.current;
    if (!container || container.scrollWidth <= container.clientWidth) return;
    const selected = container.querySelector('.is-selected') as HTMLElement | null;
    if (!selected) return;
    const leftEdge = selected.offsetLeft;
    const rightEdge = leftEdge + selected.offsetWidth;
    if (leftEdge < container.scrollLeft + 8) {
      container.scrollLeft = Math.max(0, leftEdge - 8);
    } else if (rightEdge > container.scrollLeft + container.clientWidth - 8) {
      container.scrollLeft = Math.max(0, rightEdge - container.clientWidth + 8);
    }
  }, [activeKey, hasAppliedCustom]);

  const reversedMsg =
    lang === 'zh'
      ? '开始时间不能晚于结束时间'
      : 'Start time must be before end time';

  const validatePair = (nextFrom: string, nextTo: string, showIfInvalid: boolean) => {
    if (isReversedRange(nextFrom, nextTo)) {
      if (showIfInvalid) setRangeErr(reversedMsg);
      return false;
    }
    setRangeErr(null);
    return true;
  };

  const applyCustom = () => {
    if (!fromIn && !toIn) return;
    if (!validatePair(fromIn, toIn, true)) {
      fromRef.current?.focus();
      return;
    }
    onChange({ from: fromIn || undefined, to: toIn || undefined, nonce: Date.now() });
  };

  const showReset = hasAppliedCustom || Boolean(fromIn || toIn);

  return (
    <div class="is-flex is-flex-wrap-wrap is-align-items-center tm-range-bar" style={{ gap: '0.45rem' }}>
      <div class="tm-range-presets-row">
        <div ref={presetsRef} class="buttons has-addons mb-0 tm-range-presets">
          {presets.map((p) => {
            const active = activeKey === p.key && !hasAppliedCustom;
            return (
              <button
                key={p.key}
                type="button"
                class={`button is-small mb-0 ${active ? 'is-link is-selected' : ''}`}
                onClick={() => {
                  setFromIn('');
                  setToIn('');
                  setRangeErr(null);
                  setCustomOpen(false);
                  onChange({ range: p.key, nonce: Date.now() });
                }}
              >
                {p.label}
              </button>
            );
          })}
        </div>
        <button
          type="button"
          class={`button is-small mb-0 tm-range-custom-toggle ${customOpen || hasAppliedCustom ? 'is-link is-light' : ''}`}
          aria-pressed={customOpen}
          aria-expanded={customOpen}
          aria-controls={panelId}
          onClick={() => setCustomOpen((v) => !v)}
        >
          <NavIcon name="calendar" size={13} />
          <span>{lang === 'zh' ? '自定义' : 'Custom'}</span>
        </button>
      </div>
      <div id={panelId} class={`field has-addons mb-0 tm-range-custom ${customOpen ? 'is-open' : ''}`}>
        <div class="control">
          <input
            ref={fromRef}
            type="datetime-local"
            step={60}
            class={`input is-small tm-range-dt ${rangeErr ? 'is-danger' : ''}`}
            aria-label={lang === 'zh' ? '开始时间' : 'Start time'}
            aria-invalid={rangeErr ? 'true' : 'false'}
            aria-describedby={rangeErr ? errId : undefined}
            value={fromIn}
            onInput={(e) => {
              const v = (e.target as HTMLInputElement).value;
              setFromIn(v);
              if (!isReversedRange(v, toIn)) setRangeErr(null);
            }}
            onChange={(e) => {
              const v = (e.target as HTMLInputElement).value;
              setFromIn(v);
              if (!isReversedRange(v, toIn)) setRangeErr(null);
            }}
            onBlur={() => {
              if (fromIn && toIn) validatePair(fromIn, toIn, true);
            }}
            onKeyDown={(e) => {
              if (e.key === 'Enter' && !e.isComposing) applyCustom();
            }}
          />
        </div>
        <div class="control">
          <input
            type="datetime-local"
            step={60}
            class={`input is-small tm-range-dt ${rangeErr ? 'is-danger' : ''}`}
            aria-label={lang === 'zh' ? '结束时间' : 'End time'}
            aria-invalid={rangeErr ? 'true' : 'false'}
            aria-describedby={rangeErr ? errId : undefined}
            value={toIn}
            onInput={(e) => {
              const v = (e.target as HTMLInputElement).value;
              setToIn(v);
              if (!isReversedRange(fromIn, v)) setRangeErr(null);
            }}
            onChange={(e) => {
              const v = (e.target as HTMLInputElement).value;
              setToIn(v);
              if (!isReversedRange(fromIn, v)) setRangeErr(null);
            }}
            onBlur={() => {
              if (fromIn && toIn) validatePair(fromIn, toIn, true);
            }}
            onKeyDown={(e) => {
              if (e.key === 'Enter' && !e.isComposing) applyCustom();
            }}
          />
        </div>
        <div class="tm-range-actions">
          <div class="control">
            <button
              type="button"
              disabled={!fromIn && !toIn}
              class={`button is-small ${fromIn || toIn ? 'is-link' : ''}`}
              onClick={applyCustom}
            >
              {t(lang, 'common.apply')}
            </button>
          </div>
          {showReset && (
            <div class="control">
              <button
                type="button"
                class="button is-small"
                title={lang === 'zh' ? '重置时间范围' : 'Reset range'}
                onClick={() => {
                  setFromIn('');
                  setToIn('');
                  setRangeErr(null);
                  setCustomOpen(false);
                  onChange({ range: defaultRangeKey || '30d', nonce: Date.now() });
                }}
              >
                ×
              </button>
            </div>
          )}
        </div>
        {rangeErr && (
          <div id={errId} class="tm-range-error is-size-7 has-text-danger" role="alert">
            {rangeErr}
          </div>
        )}
      </div>
    </div>
  );
}

export interface OsmPin {
  lat: number;
  lon: number;
  label: string;
  color?: string;
  radiusPx?: number;
}

export function OsmMap({
  center,
  zoom = 13,
  height = 175,
  fillParent = false,
  heading,
  polyline,
  polylines,
  pins,
  cursorCoord,
  circleMeters,
  clickable = false,
  gcj02: initialGcj02 = false,
  showGcjToggle = false,
  onClickCoord,
}: {
  center?: [number, number] | null;
  zoom?: number;
  height?: number;
  fillParent?: boolean;
  heading?: number | null;
  polyline?: [number, number][];
  polylines?: [number, number][][];
  pins?: OsmPin[];
  cursorCoord?: [number, number] | null;
  circleMeters?: number;
  clickable?: boolean;
  gcj02?: boolean;
  showGcjToggle?: boolean;
  onClickCoord?: (lat: number, lon: number) => void;
}) {
  const hostRef = useRef<HTMLDivElement>(null);
  const mapRef = useRef<L.Map | null>(null);
  const tileRef = useRef<L.TileLayer | null>(null);
  const layerGroupRef = useRef<L.LayerGroup | null>(null);
  const centerCircleRef = useRef<L.Circle | null>(null);
  const centerHeadingMarkerRef = useRef<L.Marker | null>(null);
  const centerDotMarkerRef = useRef<L.CircleMarker | null>(null);
  const cursorMarkerRef = useRef<L.CircleMarker | null>(null);
  const canvasRendererRef = useRef<L.Canvas | null>(null);
  const lastZoomPropRef = useRef(zoom);
  const hasPositionedRef = useRef(false);
  const userMovedRef = useRef(false);
  const prevCenterRef = useRef<[number, number] | null>(null);
  const [gcj02, setGcj02] = useState(
    () =>
      initialGcj02 ||
      (typeof localStorage !== 'undefined' && localStorage.getItem('tm-map-gcj') === '1')
  );
  const [expanded, setExpanded] = useState(false);
  const { accent } = useThemeColors();

  useEffect(() => {
    const syncPref = () => {
      if (typeof localStorage !== 'undefined') {
        setGcj02(localStorage.getItem('tm-map-gcj') === '1');
      }
    };
    window.addEventListener('tm-map-gcj-change', syncPref);
    return () => window.removeEventListener('tm-map-gcj-change', syncPref);
  }, []);

  const gcjRef = useRef(gcj02);
  gcjRef.current = gcj02;
  const clickableRef = useRef(clickable);
  clickableRef.current = clickable;
  const clickRef = useRef(onClickCoord);
  clickRef.current = onClickCoord;

  const toMapCoord = (lat: number, lon: number): [number, number] =>
    gcj02 ? wgs84ToGcj02(lat, lon) : [lat, lon];

  useEffect(() => {
    const el = hostRef.current;
    if (!el || mapRef.current) return;
    const initCenter = center ? toMapCoord(center[0], center[1]) : ([31.23, 121.47] as [number, number]);
    const canvasRenderer = L.canvas({ padding: 0.5 });
    canvasRendererRef.current = canvasRenderer;
    const map = L.map(el, {
      center: initCenter,
      zoom,
      preferCanvas: true,
      renderer: canvasRenderer,
      zoomAnimation: false,
      fadeAnimation: false,
      attributionControl: true,
    });
    tileRef.current = addBaseTileLayer(map, gcj02);
    layerGroupRef.current = L.layerGroup().addTo(map);
    mapRef.current = map;

    map.on('dragstart', () => {
      userMovedRef.current = true;
    });

    map.on('click', (ev: L.LeafletMouseEvent) => {
      if (!clickableRef.current || !clickRef.current) return;
      const [lat, lon] = gcjRef.current
        ? gcj02ToWgs84(ev.latlng.lat, ev.latlng.lng)
        : [ev.latlng.lat, ev.latlng.lng];
      clickRef.current(lat, lon);
    });

    let alive = true;
    const kickSize = () => {
      if (!alive || !mapRef.current) return;
      try {
        map.invalidateSize({ animate: false });
      } catch {
        // ignore torn-down map
      }
    };
    const ro = new ResizeObserver(kickSize);
    ro.observe(el);
    const raf = requestAnimationFrame(kickSize);
    const mountTimer = window.setTimeout(kickSize, 180);

    return () => {
      alive = false;
      cancelAnimationFrame(raf);
      window.clearTimeout(mountTimer);
      ro.disconnect();
      const lg = layerGroupRef.current;
      const cc = centerCircleRef.current;
      const chm = centerHeadingMarkerRef.current;
      const cdm = centerDotMarkerRef.current;
      const cm = cursorMarkerRef.current;
      const tl = tileRef.current;
      const cr = canvasRendererRef.current as any;
      mapRef.current = null;
      tileRef.current = null;
      layerGroupRef.current = null;
      centerCircleRef.current = null;
      centerHeadingMarkerRef.current = null;
      centerDotMarkerRef.current = null;
      cursorMarkerRef.current = null;
      canvasRendererRef.current = null;
      try {
        if (cr?._redrawRequest) {
          L.Util.cancelAnimFrame(cr._redrawRequest);
          cr._redrawRequest = null;
        }
        if (cr) cr._redrawBounds = null;
        cc?.remove();
        chm?.remove();
        cdm?.remove();
        cm?.remove();
        lg?.clearLayers();
        tl?.remove();
        map.stop();
        map.off();
        map.remove();
        if (cr?._redrawRequest) {
          L.Util.cancelAnimFrame(cr._redrawRequest);
          cr._redrawRequest = null;
        }
        if (cr && typeof cr._redraw === 'function') {
          cr._redraw = () => {};
        }
      } catch {
        // ignore Leaflet animation frame teardown
      }
    };
  }, []);

  useEffect(() => {
    const map = mapRef.current;
    if (!map) return;
    if (tileRef.current) {
      map.removeLayer(tileRef.current);
    }
    tileRef.current = addBaseTileLayer(map, gcj02);
  }, [gcj02]);

  useEffect(() => {
    const map = mapRef.current;
    const lg = layerGroupRef.current;
    if (!map || !lg) return;
    lg.clearLayers();

    const boundsPts: [number, number][] = [];

    if (polyline && polyline.length > 0) {
      const pts = polyline.map(([la, lo]) => toMapCoord(la, lo));
      pts.forEach((p) => boundsPts.push(p));
      L.polyline(pts, { color: accent, weight: 3.5, opacity: 0.9 }).addTo(lg);
      L.circleMarker(pts[0], { radius: 5, color: '#059669', fillColor: '#10b981', fillOpacity: 1 }).addTo(lg);
      L.circleMarker(pts[pts.length - 1], { radius: 5, color: '#dc2626', fillColor: '#ef4444', fillOpacity: 1 }).addTo(lg);
    }

    if (polylines && polylines.length > 0) {
      for (const seg of polylines) {
        if (seg.length < 2) continue;
        const pts = seg.map(([la, lo]) => toMapCoord(la, lo));
        pts.forEach((p) => boundsPts.push(p));
        L.polyline(pts, { color: accent, weight: 2.5, opacity: 0.78 }).addTo(lg);
      }
    }

    if (pins && pins.length > 0) {
      for (const pin of pins) {
        const pt = toMapCoord(pin.lat, pin.lon);
        boundsPts.push(pt);
        L.circleMarker(pt, {
          radius: pin.radiusPx ?? 6,
          color: pin.color || accent,
          fillColor: pin.color || accent,
          fillOpacity: 0.85,
          weight: 2,
        })
          .bindTooltip(escHtml(pin.label))
          .addTo(lg);
      }
    }

    if (boundsPts.length >= 2) {
      map.invalidateSize({ animate: false });
      map.fitBounds(L.latLngBounds(boundsPts), { padding: [20, 20], maxZoom: 15, animate: false });
      hasPositionedRef.current = true;
      userMovedRef.current = false;
      lastZoomPropRef.current = zoom;
    } else if (boundsPts.length === 1) {
      const targetZoom =
        hasPositionedRef.current && lastZoomPropRef.current === zoom ? map.getZoom() : zoom;
      map.setView(boundsPts[0], targetZoom, { animate: false });
      hasPositionedRef.current = true;
      userMovedRef.current = false;
      lastZoomPropRef.current = zoom;
    }
  }, [polyline, polylines, pins, gcj02, accent]);

  const hasOverlays = Boolean(polyline?.length || polylines?.length || pins?.length);

  useEffect(() => {
    const map = mapRef.current;
    if (!map) return;

    if (!center) {
      centerCircleRef.current?.remove();
      centerCircleRef.current = null;
      centerHeadingMarkerRef.current?.remove();
      centerHeadingMarkerRef.current = null;
      centerDotMarkerRef.current?.remove();
      centerDotMarkerRef.current = null;
      prevCenterRef.current = null;
      return;
    }

    const pt = toMapCoord(center[0], center[1]);
    if (circleMeters && circleMeters > 0) {
      if (!centerCircleRef.current) {
        centerCircleRef.current = L.circle(pt, {
          radius: circleMeters,
          color: accent,
          fillColor: accent,
          fillOpacity: 0.16,
          weight: 1.5,
        }).addTo(map);
      } else {
        centerCircleRef.current.setLatLng(pt);
        centerCircleRef.current.setRadius(circleMeters);
        centerCircleRef.current.setStyle({ color: accent, fillColor: accent });
      }
    } else if (centerCircleRef.current) {
      centerCircleRef.current.remove();
      centerCircleRef.current = null;
    }

    if (heading != null && !Number.isNaN(heading)) {
      centerDotMarkerRef.current?.remove();
      centerDotMarkerRef.current = null;
      const icon = L.divIcon({
        className: '',
        iconSize: [22, 22],
        iconAnchor: [11, 11],
        html: `<div style="transform:rotate(${heading}deg);width:22px;height:22px;display:flex;align-items:center;justify-content:center;"><svg width="20" height="20" viewBox="0 0 24 24"><path d="M12 2L19 21L12 17L5 21Z" fill="${accent}" stroke="#ffffff" stroke-width="1.5"/></svg></div>`,
      });
      if (!centerHeadingMarkerRef.current) {
        centerHeadingMarkerRef.current = L.marker(pt, { icon }).addTo(map);
      } else {
        centerHeadingMarkerRef.current.setLatLng(pt);
        centerHeadingMarkerRef.current.setIcon(icon);
      }
    } else {
      centerHeadingMarkerRef.current?.remove();
      centerHeadingMarkerRef.current = null;
      if (!hasOverlays) {
        if (!centerDotMarkerRef.current) {
          centerDotMarkerRef.current = L.circleMarker(pt, {
            radius: 7,
            color: '#ffffff',
            fillColor: accent,
            fillOpacity: 1,
            weight: 2,
          }).addTo(map);
        } else {
          centerDotMarkerRef.current.setLatLng(pt);
          centerDotMarkerRef.current.setStyle({ fillColor: accent });
        }
      } else if (centerDotMarkerRef.current) {
        centerDotMarkerRef.current.remove();
        centerDotMarkerRef.current = null;
      }
    }

    if (!hasOverlays) {
      const prev = prevCenterRef.current;
      const jumped =
        prev != null &&
        (Math.abs(prev[0] - center[0]) > 0.05 || Math.abs(prev[1] - center[1]) > 0.05);
      prevCenterRef.current = [center[0], center[1]];

      if (!hasPositionedRef.current || lastZoomPropRef.current !== zoom) {
        map.setView(pt, zoom, { animate: false });
        hasPositionedRef.current = true;
        lastZoomPropRef.current = zoom;
        userMovedRef.current = false;
      } else if (jumped) {
        userMovedRef.current = false;
        map.setView(pt, map.getZoom(), { animate: false });
      } else if (!userMovedRef.current && !map.getBounds().pad(-0.15).contains(pt)) {
        map.panTo(pt, { animate: false });
      }
    }
  }, [center?.[0], center?.[1], heading, circleMeters, gcj02, zoom, accent, hasOverlays]);

  useEffect(() => {
    const map = mapRef.current;
    if (!map) return;
    const t = window.setTimeout(() => {
      if (mapRef.current !== map) return;
      try {
        map.invalidateSize({ animate: false });
      } catch {
        // ignore
      }
    }, 80);
    return () => window.clearTimeout(t);
  }, [height, expanded]);

  useEffect(() => {
    const map = mapRef.current;
    if (!map) return;
    if (!cursorCoord) {
      if (cursorMarkerRef.current) {
        cursorMarkerRef.current.remove();
        cursorMarkerRef.current = null;
      }
      return;
    }
    const pt = toMapCoord(cursorCoord[0], cursorCoord[1]);
    if (!cursorMarkerRef.current) {
      cursorMarkerRef.current = L.circleMarker(pt, {
        radius: 7,
        color: '#ffffff',
        fillColor: '#fade2a',
        fillOpacity: 1,
        weight: 2,
      }).addTo(map);
    } else {
      cursorMarkerRef.current.setLatLng(pt);
    }
  }, [cursorCoord?.[0], cursorCoord?.[1], gcj02]);

  return (
    <div
      class={`tm-osm-map-wrap ${expanded ? 'is-map-fullscreen' : ''}`}
      style={
        expanded
          ? undefined
          : fillParent
          ? { minHeight: `${height}px`, height: '100%', flex: 1 }
          : { height: `${height}px`, flex: 1 }
      }
    >
      <div
        ref={hostRef}
        class={`tm-osm-map ${!gcj02 ? 'tm-osm-apply-dark' : ''}`}
      />
      <div
        style={{
          position: 'absolute',
          top: '0.5rem',
          right: '0.5rem',
          zIndex: 1000,
          display: 'flex',
          gap: '0.3rem',
        }}
      >
        {showGcjToggle && (
          <button
            type="button"
            class={`button is-small ${gcj02 ? 'is-link' : 'map-fullscreen-button'}`}
            style={{ position: 'static', width: 'auto' }}
            onClick={() => setGcj02((v) => !v)}
            title={gcj02 ? '高德火星坐标系 (GCJ-02)' : 'WGS-84 原始坐标 (OSM)'}
          >
            {gcj02 ? 'GCJ-02' : 'OSM'}
          </button>
        )}
        <button
          type="button"
          class="button is-small map-fullscreen-button"
          style={{ position: 'static', width: '26px' }}
          onClick={() => setExpanded((e) => !e)}
          aria-label={expanded ? '退出全屏' : '全屏查看'}
          title={expanded ? '退出全屏' : '全屏查看'}
        >
          {expanded ? (
            <svg width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
              <path d="M6 2v4H2M10 2v4h4M6 14v-4H2M10 14v-4h4" />
            </svg>
          ) : (
            <svg width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
              <path d="M2 6V2h4M10 2h4v4M2 10v4h4M14 10v4h-4" />
            </svg>
          )}
        </button>
      </div>
    </div>
  );
}
