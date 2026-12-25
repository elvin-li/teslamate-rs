import { useEffect, useRef, useState } from 'preact/hooks';
import L from 'leaflet';
import 'leaflet/dist/leaflet.css';
import { gcj02ToWgs84, wgs84ToGcj02 } from '../lib/coords';
import { addBaseTileLayer } from '../lib/tiles';
import { useThemeColors } from '../lib/themeStore';
import { escHtml } from './grafana/utils';

export interface OsmPin {
  lat: number;
  lon: number;
  label: string;
  color?: string;
  radiusPx?: number;
}

export interface OsmMapProps {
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
}

export default function OsmMapImpl({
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
}: OsmMapProps) {
  const hostRef = useRef<HTMLDivElement>(null);
  const mapRef = useRef<L.Map | null>(null);
  const tileRef = useRef<L.TileLayer | null>(null);
  const layerGroupRef = useRef<L.LayerGroup | null>(null);
  const centerCircleRef = useRef<L.Circle | null>(null);
  const centerHeadingMarkerRef = useRef<L.Marker | null>(null);
  const centerDotMarkerRef = useRef<L.CircleMarker | null>(null);
  const cursorMarkerRef = useRef<L.CircleMarker | null>(null);
  const canvasRendererRef = useRef<L.Canvas | null>(null);
  const themedLayersRef = useRef<{ layer: L.Path; customColor?: string }[]>([]);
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
  const accentRef = useRef(accent);
  accentRef.current = accent;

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
    const tracked: { layer: L.Path; customColor?: string }[] = [];
    const curAccent = accentRef.current;

    const boundsPts: [number, number][] = [];

    if (polyline && polyline.length > 0) {
      const pts = polyline.map(([la, lo]) => toMapCoord(la, lo));
      pts.forEach((p) => boundsPts.push(p));
      const pl = L.polyline(pts, { color: curAccent, weight: 3.5, opacity: 0.9 }).addTo(lg);
      tracked.push({ layer: pl });
      L.circleMarker(pts[0], { radius: 5, color: '#059669', fillColor: '#10b981', fillOpacity: 1 }).addTo(lg);
      L.circleMarker(pts[pts.length - 1], { radius: 5, color: '#dc2626', fillColor: '#ef4444', fillOpacity: 1 }).addTo(lg);
    }

    if (polylines && polylines.length > 0) {
      for (const seg of polylines) {
        if (seg.length < 2) continue;
        const pts = seg.map(([la, lo]) => toMapCoord(la, lo));
        pts.forEach((p) => boundsPts.push(p));
        const pl = L.polyline(pts, { color: curAccent, weight: 2.5, opacity: 0.78 }).addTo(lg);
        tracked.push({ layer: pl });
      }
    }

    if (pins && pins.length > 0) {
      for (const pin of pins) {
        const pt = toMapCoord(pin.lat, pin.lon);
        boundsPts.push(pt);
        const c = pin.color || curAccent;
        const cm = L.circleMarker(pt, {
          radius: pin.radiusPx ?? 6,
          color: c,
          fillColor: c,
          fillOpacity: 0.85,
          weight: 2,
        })
          .bindTooltip(escHtml(pin.label))
          .addTo(lg);
        tracked.push({ layer: cm, customColor: pin.color });
      }
    }
    themedLayersRef.current = tracked;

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
  }, [polyline, polylines, pins, gcj02]);

  useEffect(() => {
    for (const item of themedLayersRef.current) {
      if (!item.customColor) {
        item.layer.setStyle({ color: accent, fillColor: accent });
      }
    }
  }, [accent]);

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
      const jumpThresh = 0.05;
      const jumped =
        prev != null &&
        (Math.abs(prev[0] - center[0]) > jumpThresh || Math.abs(prev[1] - center[1]) > jumpThresh);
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
  }, [center?.[0], center?.[1], heading, circleMeters, gcj02, zoom, accent, hasOverlays, clickable]);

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
