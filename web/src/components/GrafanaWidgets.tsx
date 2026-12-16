import { useEffect, useRef, useState } from 'preact/hooks';
import L from 'leaflet';
import type { OverviewStateSpan, TimeRangeQuery, VehicleSummary } from '../lib/api';
import { gcj02ToWgs84, wgs84ToGcj02 } from '../lib/coords';
import { addBaseTileLayer } from '../lib/tiles';
import { Lang, t, translateVehicleState } from '../lib/i18n';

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

function StatusIcon({
  title,
  colorClass,
  path,
}: {
  title: string;
  colorClass?: string;
  path: string;
}) {
  return (
    <span class={`icon has-tooltip-top ${colorClass || ''}`} data-tooltip={title} title={title}>
      <svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor" aria-label={title}>
        <path d={path} />
      </svg>
    </span>
  );
}

export function CarStatusIcons({ car, lang = 'en' }: { car: VehicleSummary; lang?: Lang }) {
  return (
    <div class="icons is-flex is-align-items-center" style={{ gap: '0.25rem', flexWrap: 'wrap' }}>
      {car.is_climate_on && (
        <StatusIcon
          title={car.is_preconditioning ? t(lang, 'icon.preconditioning') : t(lang, 'icon.climate')}
          colorClass="has-text-info"
          path="M12 2a3 3 0 0 1 3 3c0 1.4-1 2.6-2.3 2.9l-.2 2.4l2.1-1.2a3 3 0 1 1 3 5.2c-1.2.7-2.7.4-3.6-.6l-2-1.2v2.4a3 3 0 1 1-2 0v-2.4l-2 1.2a3 3 0 1 1-3-5.2l2.1 1.2-.2-2.4A3 3 0 0 1 12 2Z"
        />
      )}
      {car.sentry_mode && (
        <StatusIcon
          title={t(lang, 'icon.sentry')}
          colorClass="has-text-danger"
          path="M12 4.5C7 4.5 2.73 7.61 1 12c1.73 4.39 6 7.5 11 7.5s9.27-3.11 11-7.5c-1.73-4.39-6-7.5-11-7.5M12 17a5 5 0 1 1 0-10a5 5 0 0 1 0 10m0-8a3 3 0 1 0 0 6a3 3 0 0 0 0-6Z"
        />
      )}
      {car.plugged_in && (
        <StatusIcon
          title={car.charge_port_door_open ? t(lang, 'icon.plugged_open') : t(lang, 'icon.plugged')}
          colorClass="has-text-success"
          path="M16 7V3h-2v4h-4V3H8v4C6.9 7 6 7.9 6 9v5.5L9.5 18v3h5v-3l3.5-3.5V9c0-1.1-.9-2-2-2Z"
        />
      )}
      {car.doors_open && (
        <StatusIcon
          title={t(lang, 'icon.doors_open')}
          colorClass="has-text-warning"
          path="M19 19V5a2 2 0 0 0-2-2H7a2 2 0 0 0-2 2v14H3v2h18v-2h-2m-4-6h-2v-2h2v2Z"
        />
      )}
      {car.windows_open && (
        <StatusIcon
          title={t(lang, 'icon.windows_open')}
          colorClass="has-text-warning"
          path="M19 3H5a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2V5a2 2 0 0 0-2-2m0 16H5v-6h14v6m0-8H5V5h14v6Z"
        />
      )}
      {(car.trunk_open || car.frunk_open) && (
        <StatusIcon
          title={car.trunk_open ? t(lang, 'icon.trunk_open') : t(lang, 'icon.frunk_open')}
          colorClass="has-text-warning"
          path="M18.92 6.01C18.72 5.42 18.16 5 17.5 5h-11c-.66 0-1.21.42-1.42 1.01L3 12v8a1 1 0 0 0 1 1h1a1 1 0 0 0 1-1v-1h12v1a1 1 0 0 0 1 1h1a1 1 0 0 0 1-1v-8l-2.08-5.99M6.5 16a1.5 1.5 0 1 1 0-3a1.5 1.5 0 0 1 0 3m11 0a1.5 1.5 0 1 1 0-3a1.5 1.5 0 0 1 0 3M5 11l1.5-4.5h11L19 11H5Z"
        />
      )}
      {car.locked !== null && (
        <StatusIcon
          title={car.locked ? t(lang, 'icon.locked') : t(lang, 'icon.unlocked')}
          colorClass={car.locked ? '' : 'has-text-warning'}
          path={
            car.locked
              ? 'M12 1a5 5 0 0 1 5 5v3h1a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2v-9a2 2 0 0 1 2-2h1V6a5 5 0 0 1 5-5m0 2a3 3 0 0 0-3 3v3h6V6a3 3 0 0 0-3-3Z'
              : 'M18 1a5 5 0 0 1 5 5v3h-2V6a3 3 0 0 0-6 0v3h1a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2v-9a2 2 0 0 1 2-2h9V6a5 5 0 0 1 5-5Z'
          }
        />
      )}
      {car.update_available && (
        <StatusIcon
          title={`${t(lang, 'icon.update')}${car.update_version ? `: ${car.update_version}` : ''}`}
          colorClass="has-text-success"
          path="M12 2a10 10 0 1 0 0 20a10 10 0 0 0 0-20m1 10h3l-4 4l-4-4h3V8h2v4Z"
        />
      )}
      {!car.healthy && (
        <StatusIcon
          title={t(lang, 'icon.unhealthy')}
          colorClass="has-text-danger"
          path="M13 13h-2V7h2m0 10h-2v-2h2M12 2L1 21h22L12 2Z"
        />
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
    <div class="gf-panel is-justify-content-space-between">
      <div class="gf-panel-title">{title}</div>
      <div class="has-text-centered py-2">
        <div class="is-size-4 gf-stat-value" style={color ? { color } : undefined}>
          {value}
        </div>
        {sub && <div class="is-size-7 has-text-grey mt-1">{sub}</div>}
      </div>
    </div>
  );
}

const STATE_COLORS: Record<string, string> = {
  online: '#73bf69',
  asleep: '#3274d9',
  suspended: '#fade2a',
  offline: '#8e8e9e',
  driving: '#ff9830',
  charging: '#f2495c',
  updating: '#b877d9',
};

export function StateTimelinePanel({
  title = 'States',
  spans,
  lang = 'en',
}: {
  title?: string;
  spans: OverviewStateSpan[];
  lang?: Lang;
}) {
  if (!spans.length) {
    return (
      <div class="gf-panel">
        <div class="gf-panel-title">{title}</div>
        <div class="is-size-7 has-text-centered py-4 has-text-grey">{t(lang, 'common.no_data')}</div>
      </div>
    );
  }
  const minMs = spans[0].start_ms;
  const maxMs = Math.max(...spans.map((s) => s.end_ms), minMs + 1);
  const total = maxMs - minMs;

  return (
    <div class="gf-panel">
      <div class="gf-panel-title">{title}</div>
      <div class="gf-state-ribbon">
        {spans.map((s, idx) => {
          const pct = Math.max(0.25, ((s.end_ms - s.start_ms) / total) * 100);
          return (
            <div
              key={`${s.start_ms}-${idx}`}
              style={{
                width: `${pct}%`,
                backgroundColor: STATE_COLORS[s.state] || '#5794f2',
              }}
              title={`${translateVehicleState(lang, s.state).label}: ${new Date(s.start_ms).toLocaleString()} → ${new Date(s.end_ms).toLocaleString()}`}
            />
          );
        })}
      </div>
      <div class="is-flex is-flex-wrap-wrap mt-2 is-size-7" style={{ gap: '0.75rem' }}>
        {Object.entries(STATE_COLORS).map(([k, col]) => (
          <span key={k} class="is-inline-flex is-align-items-center" style={{ gap: '0.3rem' }}>
            <span style={{ width: '9px', height: '9px', background: col, borderRadius: '2px', display: 'inline-block' }} />
            <span>{translateVehicleState(lang, k).label}</span>
          </span>
        ))}
      </div>
    </div>
  );
}

export function TimeRangeBar({
  value,
  onChange,
  lang = 'en',
}: {
  value: TimeRangeQuery;
  onChange: (next: TimeRangeQuery) => void;
  lang?: Lang;
}) {
  const presets = [
    { key: '6h', label: t(lang, 'range.6h') },
    { key: '24h', label: t(lang, 'range.24h') },
    { key: '7d', label: t(lang, 'range.7d') },
    { key: '30d', label: t(lang, 'range.30d') },
    { key: '90d', label: t(lang, 'range.90d') },
    { key: '1y', label: t(lang, 'range.1y') },
    { key: 'all', label: t(lang, 'range.all') },
  ];
  const [fromIn, setFromIn] = useState(value.from || '');
  const [toIn, setToIn] = useState(value.to || '');

  return (
    <div class="is-flex is-flex-wrap-wrap is-align-items-center" style={{ gap: '0.5rem' }}>
      <div class="buttons has-addons mb-0">
        {presets.map((p) => {
          const active = (value.range || '90d') === p.key && !value.from;
          return (
            <button
              key={p.key}
              type="button"
              class={`button is-small mb-0 ${active ? 'is-link is-selected' : ''}`}
              onClick={() => onChange({ range: p.key })}
            >
              {p.label}
            </button>
          );
        })}
      </div>
      <div class="field has-addons mb-0">
        <div class="control">
          <input
            type="date"
            class="input is-small"
            value={fromIn}
            onInput={(e) => setFromIn((e.target as HTMLInputElement).value)}
          />
        </div>
        <div class="control">
          <input
            type="date"
            class="input is-small"
            value={toIn}
            onInput={(e) => setToIn((e.target as HTMLInputElement).value)}
          />
        </div>
        <div class="control">
          <button
            type="button"
            class="button is-small"
            onClick={() => {
              if (fromIn || toIn) {
                onChange({ from: fromIn || undefined, to: toIn || undefined });
              }
            }}
          >
            {t(lang, 'common.apply')}
          </button>
        </div>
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
  const cursorMarkerRef = useRef<L.CircleMarker | null>(null);
  const [gcj02, setGcj02] = useState(initialGcj02);
  const [expanded, setExpanded] = useState(false);

  const gcjRef = useRef(gcj02);
  gcjRef.current = gcj02;
  const clickRef = useRef(onClickCoord);
  clickRef.current = onClickCoord;

  const toMapCoord = (lat: number, lon: number): [number, number] =>
    gcj02 ? wgs84ToGcj02(lat, lon) : [lat, lon];

  useEffect(() => {
    const el = hostRef.current;
    if (!el || mapRef.current) return;
    const initCenter = center ? toMapCoord(center[0], center[1]) : ([31.23, 121.47] as [number, number]);
    const map = L.map(el, {
      center: initCenter,
      zoom,
      preferCanvas: true,
      attributionControl: true,
    });
    tileRef.current = addBaseTileLayer(map, gcj02);
    layerGroupRef.current = L.layerGroup().addTo(map);
    mapRef.current = map;

    if (clickable) {
      map.on('click', (ev: L.LeafletMouseEvent) => {
        if (!clickRef.current) return;
        const [lat, lon] = gcjRef.current
          ? gcj02ToWgs84(ev.latlng.lat, ev.latlng.lng)
          : [ev.latlng.lat, ev.latlng.lng];
        clickRef.current(lat, lon);
      });
    }

    let alive = true;
    const ro = new ResizeObserver(() => {
      if (!alive || !mapRef.current) return;
      try {
        map.invalidateSize({ animate: false });
      } catch {
        // ignore torn-down map
      }
    });
    ro.observe(el);

    return () => {
      alive = false;
      ro.disconnect();
      mapRef.current = null;
      tileRef.current = null;
      layerGroupRef.current = null;
      cursorMarkerRef.current = null;
      try {
        map.stop();
        map.off();
        map.remove();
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
      L.polyline(pts, { color: '#5794f2', weight: 3.5, opacity: 0.9 }).addTo(lg);
      L.circleMarker(pts[0], { radius: 5, color: '#73bf69', fillColor: '#73bf69', fillOpacity: 1 }).addTo(lg);
      L.circleMarker(pts[pts.length - 1], { radius: 5, color: '#f2495c', fillColor: '#f2495c', fillOpacity: 1 }).addTo(lg);
    }

    if (polylines && polylines.length > 0) {
      for (const seg of polylines) {
        if (seg.length < 2) continue;
        const pts = seg.map(([la, lo]) => toMapCoord(la, lo));
        pts.forEach((p) => boundsPts.push(p));
        L.polyline(pts, { color: '#5794f2', weight: 2.5, opacity: 0.78 }).addTo(lg);
      }
    }

    if (pins && pins.length > 0) {
      for (const pin of pins) {
        const pt = toMapCoord(pin.lat, pin.lon);
        boundsPts.push(pt);
        L.circleMarker(pt, {
          radius: pin.radiusPx ?? 6,
          color: pin.color || '#6e9fff',
          fillColor: pin.color || '#6e9fff',
          fillOpacity: 0.85,
          weight: 2,
        })
          .bindTooltip(pin.label)
          .addTo(lg);
      }
    }

    if (center) {
      const pt = toMapCoord(center[0], center[1]);
      if (circleMeters && circleMeters > 0) {
        L.circle(pt, {
          radius: circleMeters,
          color: '#6e9fff',
          fillColor: '#6e9fff',
          fillOpacity: 0.16,
          weight: 1.5,
        }).addTo(lg);
      }
      if (heading != null && !Number.isNaN(heading)) {
        const icon = L.divIcon({
          className: '',
          iconSize: [22, 22],
          iconAnchor: [11, 11],
          html: `<div style="transform:rotate(${heading}deg);width:22px;height:22px;display:flex;align-items:center;justify-content:center;"><svg width="20" height="20" viewBox="0 0 24 24"><path d="M12 2L19 21L12 17L5 21Z" fill="#5794f2" stroke="#ffffff" stroke-width="1.5"/></svg></div>`,
        });
        L.marker(pt, { icon }).addTo(lg);
      } else if (!polyline?.length && !polylines?.length && !pins?.length) {
        L.circleMarker(pt, {
          radius: 7,
          color: '#ffffff',
          fillColor: '#5794f2',
          fillOpacity: 1,
          weight: 2,
        }).addTo(lg);
      }
      if (boundsPts.length === 0) {
        map.setView(pt, zoom, { animate: false });
      }
    }

    if (boundsPts.length >= 2) {
      map.fitBounds(L.latLngBounds(boundsPts), { padding: [20, 20], maxZoom: 15, animate: false });
    } else if (boundsPts.length === 1) {
      map.setView(boundsPts[0], zoom, { animate: false });
    }

    const t = window.setTimeout(() => {
      if (mapRef.current === map) {
        try {
          map.invalidateSize({ animate: false });
        } catch {
          // ignore
        }
      }
    }, 60);
    return () => window.clearTimeout(t);
  }, [center?.[0], center?.[1], heading, circleMeters, polyline, polylines, pins, gcj02, zoom, expanded]);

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
          ? { minHeight: `${height}px`, height: '100%' }
          : { height: `${height}px` }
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
            title="Switch between free OpenStreetMap (WGS-84) and AutoNavi (GCJ-02)"
          >
            {gcj02 ? 'GCJ-02' : 'OSM'}
          </button>
        )}
        <button
          type="button"
          class="button is-small map-fullscreen-button"
          style={{ position: 'static', width: '2rem' }}
          onClick={() => setExpanded((e) => !e)}
          title={expanded ? 'Minimize map' : 'Maximize map'}
        >
          {expanded ? '✕' : '⛶'}
        </button>
      </div>
    </div>
  );
}
