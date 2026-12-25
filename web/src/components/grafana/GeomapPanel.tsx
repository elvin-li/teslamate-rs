import { useMemo } from 'preact/hooks';
import { simplifyTrackPolyline } from '../../lib/downsample';
import { OsmMap, OsmPin } from '../GrafanaWidgets';
import {
  GrafanaPanelBaseContext,
  haversineMeters,
  PanelHeader,
  trimTrailingComma,
} from './utils';

const MAX_GAP_SECONDS_MS = 180_000;
const MAX_JUMP_METERS = 2000;
const MAX_TOTAL_TRACK_POINTS = 6000;

export function GeomapPanel({ ctx }: { ctx: GrafanaPanelBaseContext }) {
  const {
    panel,
    title,
    dataFrames,
    lang,
    chartPalette,
    chartHeight,
    panelCls,
    gridStyle,
    infoOpen,
    popoverAlignLeft,
    onToggleInfo,
  } = ctx;

  const { polylines, pins, firstCenter } = useMemo(() => {
    const builtPolylines: [number, number][][] = [];
    const builtPins: OsmPin[] = [];
    const layers = Array.isArray(panel.options?.layers) ? panel.options.layers : [];

    let rawTrackPointCount = 0;
    const rawSegments: [number, number][][] = [];

    dataFrames.forEach((f, fi) => {
      const latIdx = f.columns.findIndex((c) => c.name.toLowerCase().includes('lat'));
      const lonIdx = f.columns.findIndex((c) => c.name.toLowerCase().includes('lon'));
      if (latIdx < 0 || lonIdx < 0) return;

      const timeIdx = f.columns.findIndex(
        (c) => c.kind === 'time' || /^(time|ts|date)$/i.test(c.name)
      );
      const driveIdIdx = f.columns.findIndex((c) => /^drive_id$/i.test(c.name));
      const lblIdx = (() => {
        const pref = f.columns.findIndex(
          (c, idx) =>
            idx !== latIdx &&
            idx !== lonIdx &&
            c.kind === 'string' &&
            /^(city|loc_nm|location|name|address)$/i.test(c.name)
        );
        if (pref >= 0) return pref;
        const nonIso = f.columns.findIndex(
          (c, idx) =>
            idx !== latIdx &&
            idx !== lonIdx &&
            c.kind === 'string' &&
            !/^country_code$/i.test(c.name)
        );
        if (nonIso >= 0) return nonIso;
        return f.columns.findIndex((c, idx) => idx !== latIdx && idx !== lonIdx && c.kind === 'string');
      })();
      const sizeIdx = f.columns.findIndex(
        (c, idx) =>
          idx !== latIdx &&
          idx !== lonIdx &&
          c.kind === 'number' &&
          !/^drive_id$/i.test(c.name) &&
          /count|energy|kwh|added|used|total|days/i.test(c.name)
      );

      let maxMetric = 1;
      if (sizeIdx >= 0) {
        for (let r = 0; r < f.row_count; r++) {
          const v = Number(f.cols[sizeIdx]?.[r]);
          if (Number.isFinite(v) && v > maxMetric) maxMetric = v;
        }
      }

      const matchedLayer =
        layers.find((ly: any) =>
          typeof ly?.filterData?.options === 'string'
            ? ly.filterData.options === f.ref_id
            : ly?.filterData?.options?.refId === f.ref_id
        ) || layers[fi];
      const layerType = matchedLayer?.type || '';
      const isTrack =
        layerType === 'route' ||
        layerType === 'geojson' ||
        driveIdIdx >= 0 ||
        (lblIdx < 0 && f.row_count > 60) ||
        f.row_count > 500;

      if (isTrack) {
        let currentSeg: [number, number][] = [];
        let prevLat = NaN;
        let prevLon = NaN;
        let prevTs = NaN;
        let prevDid: any = null;

        for (let r = 0; r < f.row_count; r++) {
          const lat = Number(f.cols[latIdx]?.[r]);
          const lon = Number(f.cols[lonIdx]?.[r]);
          if (
            !Number.isFinite(lat) ||
            !Number.isFinite(lon) ||
            Math.abs(lat) > 90 ||
            Math.abs(lon) > 180 ||
            (Math.abs(lat) < 0.01 && Math.abs(lon) < 0.01)
          ) {
            continue;
          }
          const ts = timeIdx >= 0 ? Number(f.cols[timeIdx]?.[r]) : NaN;
          const curDid = driveIdIdx >= 0 ? f.cols[driveIdIdx]?.[r] : null;
          if (currentSeg.length > 0) {
            const driveChanged = driveIdIdx >= 0 && curDid != null && prevDid != null && curDid !== prevDid;
            const dtOver =
              Number.isFinite(ts) &&
              Number.isFinite(prevTs) &&
              Math.abs(ts - prevTs) > MAX_GAP_SECONDS_MS;
            const jumpOver =
              Number.isFinite(prevLat) &&
              Number.isFinite(prevLon) &&
              haversineMeters(prevLat, prevLon, lat, lon) > MAX_JUMP_METERS;
            if (driveChanged || dtOver || jumpOver) {
              if (currentSeg.length > 1) {
                rawSegments.push(currentSeg);
                rawTrackPointCount += currentSeg.length;
              }
              currentSeg = [];
            }
          }
          currentSeg.push([lat, lon]);
          prevLat = lat;
          prevLon = lon;
          prevTs = ts;
          prevDid = curDid;
        }
        if (currentSeg.length > 0) {
          rawSegments.push(currentSeg);
          rawTrackPointCount += currentSeg.length;
        }
      } else {
        for (let r = 0; r < f.row_count; r++) {
          const lat = Number(f.cols[latIdx]?.[r]);
          const lon = Number(f.cols[lonIdx]?.[r]);
          if (
            !Number.isFinite(lat) ||
            !Number.isFinite(lon) ||
            Math.abs(lat) > 90 ||
            Math.abs(lon) > 180 ||
            (Math.abs(lat) < 0.01 && Math.abs(lon) < 0.01)
          ) {
            continue;
          }
          const rawLbl = lblIdx >= 0 ? String(f.cols[lblIdx]?.[r] ?? '') : '';
          const mVal = sizeIdx >= 0 ? Number(f.cols[sizeIdx]?.[r]) : NaN;
          const radiusPx =
            Number.isFinite(mVal) && mVal > 0
              ? Math.round(5 + Math.sqrt(mVal / maxMetric) * 11)
              : 6;
          const isChargeStop = rawLbl.startsWith('⚡');
          builtPins.push({
            lat,
            lon,
            label: trimTrailingComma(rawLbl) || `${lat.toFixed(4)}, ${lon.toFixed(4)}`,
            color: isChargeStop ? '#059669' : chartPalette[fi % chartPalette.length],
            radiusPx,
          });
        }
      }
    });

    if (rawTrackPointCount <= MAX_TOTAL_TRACK_POINTS) {
      for (const seg of rawSegments) {
        builtPolylines.push(seg);
      }
    } else {
      const ratio = MAX_TOTAL_TRACK_POINTS / rawTrackPointCount;
      for (const seg of rawSegments) {
        if (seg.length <= 2) {
          builtPolylines.push(seg);
        } else {
          const segBudget = Math.max(2, Math.round(seg.length * ratio));
          builtPolylines.push(simplifyTrackPolyline(seg, segBudget));
        }
      }
    }

    const center: [number, number] | undefined = builtPins[0]
      ? [builtPins[0].lat, builtPins[0].lon]
      : builtPolylines[0]?.[0];

    return { polylines: builtPolylines, pins: builtPins, firstCenter: center };
  }, [dataFrames, panel.options?.layers, chartPalette]);

  return (
    <div class={panelCls} style={gridStyle}>
      <PanelHeader
        title={title}
        description={panel.description}
        timeFrom={panel.time_from}
        lang={lang}
        infoOpen={infoOpen}
        alignLeft={popoverAlignLeft}
        onToggleInfo={onToggleInfo}
        warning={ctx.partialError}
        warningRefs={ctx.partialRefs}
      />
      <OsmMap
        pins={pins}
        polylines={polylines}
        center={firstCenter}
        height={chartHeight}
        fillParent
        showGcjToggle
      />
    </div>
  );
}
