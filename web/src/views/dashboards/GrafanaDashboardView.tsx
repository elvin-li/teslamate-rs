import { useEffect, useMemo, useState } from 'preact/hooks';
import {
  api,
  GlobalSettings,
  grafanaApi,
  GrafanaQueryResponse,
  NormalizedDashboard,
  NormalizedPanel,
  TimeRangeQuery,
} from '../../lib/api';
import { Lang, t, translateGrafanaLabel, translateGrafanaOption } from '../../lib/i18n';
import { GrafanaPanelRenderer } from '../../components/GrafanaPanelRenderer';

interface Props {
  uid: string;
  carId: number;
  carName: string;
  settings: GlobalSettings;
  timeRange: TimeRangeQuery;
  lang: Lang;
  onDashLoaded?: (defaultTimeFrom: string) => void;
  onOpenDrive: (id: number) => void;
  onOpenCharge: (id: number) => void;
  onOpenDashboard: (uid: string) => void;
  onOpenGeofenceLink?: (href: string) => void;
}

function resolveRangeMs(tr: TimeRangeQuery, defaultFrom: string): { from_ms?: number; to_ms?: number } {
  const now = Date.now();
  if (tr.from || tr.to) {
    const fMs = tr.from ? new Date(`${tr.from}T00:00:00`).getTime() : undefined;
    const tMs = tr.to ? new Date(`${tr.to}T23:59:59.999`).getTime() : now;
    return {
      from_ms: fMs != null && Number.isFinite(fMs) ? fMs : undefined,
      to_ms: tMs != null && Number.isFinite(tMs) ? tMs : now,
    };
  }
  const r = (tr.range || defaultFrom.replace(/^now-/, '')).trim();
  if (r === 'all') {
    return { from_ms: now - 10 * 365 * 86400_000, to_ms: now };
  }
  const m = /^(\d+)([hdMy])$/.exec(r);
  if (m) {
    const n = Number(m[1]);
    const u = m[2];
    const mult =
      u === 'h'
        ? 3600_000
        : u === 'd'
        ? 86400_000
        : u === 'M'
        ? 30 * 86400_000
        : 365 * 86400_000;
    return { from_ms: now - n * mult, to_ms: now };
  }
  return {};
}

interface PositionedPanel {
  panel: NormalizedPanel;
  gridStyle: Record<string, string>;
  heightPx: number;
}

interface VisualSection {
  key: string;
  rowPanel?: NormalizedPanel;
  collapsed: boolean;
  hideHeader: boolean;
  panels: PositionedPanel[];
}

function computeNormalizedPositions(panels: NormalizedPanel[]): PositionedPanel[] {
  if (!panels.length) return [];
  const raw = panels.map((p) => {
    const x = Math.max(0, Math.min(23, p.grid_pos?.x ?? 0));
    const w = Math.min(24 - x, Math.max(1, p.grid_pos?.w ?? 12));
    const y = Math.max(0, p.grid_pos?.y ?? 0);
    const h = Math.max(2, p.grid_pos?.h ?? 6);
    return { p, x, w, y, h };
  });

  const bounds = Array.from(new Set(raw.flatMap((r) => [r.y, r.y + r.h]))).sort((a, b) => a - b);
  const yMap = new Map<number, number>();
  let cur = 0;
  yMap.set(bounds[0], 0);
  for (let i = 0; i < bounds.length - 1; i++) {
    const a = bounds[i];
    const b = bounds[i + 1];
    const occupied = raw.some((r) => r.y < b && r.y + r.h > a);
    cur += occupied ? b - a : 0;
    yMap.set(b, cur);
  }

  return raw.map((r) => {
    const startRow = (yMap.get(r.y) ?? 0) + 1;
    const endRow = (yMap.get(r.y + r.h) ?? startRow + r.h) + 1;
    const span = Math.max(2, endRow - startRow);
    const heightPx = span * 28 + Math.max(0, span - 1) * 12;
    return {
      panel: r.p,
      gridStyle: {
        gridColumn: `${r.x + 1} / span ${r.w}`,
        gridRow: `${startRow} / span ${span}`,
      },
      heightPx,
    };
  });
}

export function GrafanaDashboardView({
  uid,
  carId,
  carName,
  settings,
  timeRange,
  lang,
  onDashLoaded,
  onOpenDrive,
  onOpenCharge,
  onOpenDashboard,
  onOpenGeofenceLink,
}: Props) {
  const [dash, setDash] = useState<NormalizedDashboard | null>(null);
  const [vars, setVars] = useState<Record<string, string>>({});
  const [qres, setQres] = useState<GrafanaQueryResponse | null>(null);
  const [collapsedRows, setCollapsedRows] = useState<Record<number, boolean>>({});
  const [loading, setLoading] = useState(true);
  const [err, setErr] = useState<string | null>(null);
  const isDriveDetail = uid === 'zm7wN6Zgz';
  const isChargeDetail = uid === 'BHhxFeZRz';
  const isDetailDash = isDriveDetail || isChargeDetail;
  const [detailOptions, setDetailOptions] = useState<{ id: string; label: string }[]>([]);
  const [detailLoading, setDetailLoading] = useState(false);
  const [detailLoaded, setDetailLoaded] = useState(!isDetailDash);

  useEffect(() => {
    let alive = true;
    setLoading(true);
    setErr(null);
    setQres(null);
    setDetailOptions([]);
    setDetailLoaded(!(uid === 'zm7wN6Zgz' || uid === 'BHhxFeZRz'));
    grafanaApi
      .get(uid)
      .then((d) => {
        if (!alive) return;
        setDash(d);
        onDashLoaded?.(d.time_from);
        const initCollapsed: Record<number, boolean> = {};
        const initVars: Record<string, string> = { car_id: String(carId) };
        for (const p of d.panels) {
          if (p.panel_type === 'row') {
            initCollapsed[p.id] = p.collapsed;
          }
        }
        for (const tv of d.templating) {
          if (tv.hide !== 2 && tv.name !== 'car_id' && tv.current != null) {
            initVars[tv.name] = tv.current;
          }
        }
        setCollapsedRows(initCollapsed);
        setVars(initVars);
      })
      .catch((e) => alive && setErr(String(e)))
      .finally(() => alive && setLoading(false));
    return () => {
      alive = false;
    };
  }, [uid]);

  useEffect(() => {
    setVars((prev) => (prev.car_id === String(carId) ? prev : { ...prev, car_id: String(carId) }));
  }, [carId]);

  useEffect(() => {
    if (!isDetailDash) {
      setDetailOptions([]);
      setDetailLoaded(true);
      return;
    }
    let alive = true;
    setDetailLoading(true);
    setDetailLoaded(false);
    const varKey = isDriveDetail ? 'drive_id' : 'charging_process_id';
    const rangeArg = timeRange.from || timeRange.to ? undefined : (timeRange.range || '30d');

    const loader = isDriveDetail
      ? api
          .drives(carId, {
            from: timeRange.from,
            to: timeRange.to,
            range: rangeArg,
          })
          .then((rows) =>
            rows.slice(0, 300).map((d) => {
              const dt = (d.start_date || '').slice(0, 16).replace('T', ' ');
              const distNum = d.distance != null ? Number(d.distance) : NaN;
              const dist = Number.isFinite(distNum)
                ? `${distNum.toFixed(1)} ${settings.unit_of_length}`
                : '—';
              const route =
                d.start_address || d.end_address
                  ? ` · ${(d.start_address || '').slice(0, 14)} → ${(d.end_address || '').slice(0, 14)}`
                  : '';
              return { id: String(d.drive_id), label: `#${d.drive_id} · ${dt} · ${dist}${route}` };
            })
          )
      : api
          .charges(carId, timeRange.from, timeRange.to, rangeArg)
          .then((res) =>
            (res.items || []).slice(0, 300).map((c) => {
              const dt = (c.start_date || '').slice(0, 16).replace('T', ' ');
              const kwhNum = c.charge_energy_added != null ? Number(c.charge_energy_added) : NaN;
              const kwh = Number.isFinite(kwhNum) ? `+${kwhNum.toFixed(1)} kWh` : '—';
              const loc = c.location ? ` · ${c.location.slice(0, 18)}` : '';
              return { id: String(c.id), label: `#${c.id} · ${dt} · ${kwh}${loc}` };
            })
          );

    loader
      .then((items) => {
        if (!alive) return;
        setDetailOptions(items);
        setVars((prev) => {
          const next = { ...prev };
          if (items.length > 0) {
            if (!next[varKey] || !items.some((it) => it.id === next[varKey])) {
              next[varKey] = items[0].id;
            }
          } else {
            delete next[varKey];
          }
          return next;
        });
        if (items.length === 0) {
          setQres(null);
        }
        setDetailLoaded(true);
      })
      .catch(() => {
        if (alive) {
          setDetailOptions([]);
          setDetailLoaded(true);
        }
      })
      .finally(() => {
        if (alive) setDetailLoading(false);
      });

    return () => {
      alive = false;
    };
  }, [uid, carId, timeRange.range, timeRange.from, timeRange.to, settings.unit_of_length]);

  useEffect(() => {
    if (!dash) return;
    if (isDetailDash && (!detailLoaded || detailOptions.length === 0)) return;
    let alive = true;
    const { from_ms, to_ms } = resolveRangeMs(timeRange, dash.time_from);
    const mergedVars: Record<string, string> = { ...vars, car_id: String(carId) };
    if (isDetailDash) {
      const varKey = isDriveDetail ? 'drive_id' : 'charging_process_id';
      if (!mergedVars[varKey] && detailOptions[0]) {
        mergedVars[varKey] = detailOptions[0].id;
      }
    }
    grafanaApi
      .query(uid, { from_ms, to_ms, vars: mergedVars })
      .then((r) => {
        if (alive) {
          setErr(null);
          setQres(r);
        }
      })
      .catch((e) => alive && setErr(String(e)));
    return () => {
      alive = false;
    };
  }, [
    dash,
    uid,
    carId,
    timeRange.range,
    timeRange.from,
    timeRange.to,
    detailLoaded,
    detailOptions.length,
    JSON.stringify(vars),
  ]);

  const sections = useMemo<VisualSection[]>(() => {
    if (!dash) return [];
    const out: {
      key: string;
      rowPanel?: NormalizedPanel;
      collapsed: boolean;
      hideHeader: boolean;
      rawPanels: NormalizedPanel[];
    }[] = [];

    let curSection: (typeof out)[number] = {
      key: 'sec-top',
      collapsed: false,
      hideHeader: true,
      rawPanels: [],
    };
    let currentRowCollapsed = false;

    for (const p of dash.panels) {
      if (p.panel_type === 'row') {
        if (curSection.rawPanels.length > 0 || !curSection.hideHeader) {
          out.push(curSection);
        }
        const isCollapsed = collapsedRows[p.id] ?? p.collapsed;
        currentRowCollapsed = isCollapsed;
        const rawRow = (p.title || '').trim();
        const hideHeader = !isCollapsed && (rawRow === '' || rawRow === '$car_id' || rawRow === '${car_id}');
        curSection = {
          key: `row-${p.id}`,
          rowPanel: p,
          collapsed: isCollapsed,
          hideHeader,
          rawPanels: [],
        };
      } else {
        const hiddenByParent =
          p.parent_row_id != null && (collapsedRows[p.parent_row_id] ?? currentRowCollapsed);
        if (!hiddenByParent) {
          curSection.rawPanels.push(p);
        }
      }
    }
    if (curSection.rawPanels.length > 0 || !curSection.hideHeader) {
      out.push(curSection);
    }

    return out.map((s) => ({
      key: s.key,
      rowPanel: s.rowPanel,
      collapsed: s.collapsed,
      hideHeader: s.hideHeader,
      panels: s.collapsed ? [] : computeNormalizedPositions(s.rawPanels),
    }));
  }, [dash, collapsedRows]);

  if (loading && !dash) {
    return <div class="box has-text-centered py-6 is-size-7 has-text-grey">{t(lang, 'common.loading')}</div>;
  }
  if (err && !dash) {
    return <div class="notification is-danger is-light">{err}</div>;
  }
  if (!dash) return null;

  const visibleTemplateVars = dash.templating.filter(
    (v) => v.hide !== 2 && v.name !== 'car_id'
  );
  const visiblePanelCount = sections.reduce((acc, s) => acc + s.panels.length, 0);
  const detailVarKey = isDriveDetail ? 'drive_id' : 'charging_process_id';
  const curDetailIdx = detailOptions.findIndex((o) => o.id === vars[detailVarKey]);

  return (
    <div style={{ display: 'flex', flexDirection: 'column', gap: '0.75rem' }}>
      {(visibleTemplateVars.length > 0 || isDetailDash) ? (
        <div
          class="box py-2 px-3 is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center"
          style={{ gap: '0.5rem', marginBottom: 0 }}
        >
          <div class="is-flex is-flex-wrap-wrap is-align-items-center" style={{ gap: '0.65rem' }}>
            {isDetailDash && (
              <div class="field is-grouped is-align-items-center mb-0">
                <label class="label is-small mb-0 mr-1">
                  {lang === 'zh'
                    ? isDriveDetail
                      ? `选择行程 (${detailOptions.length}):`
                      : `选择充电 (${detailOptions.length}):`
                    : isDriveDetail
                    ? `Drive (${detailOptions.length}):`
                    : `Charge (${detailOptions.length}):`}
                </label>
                <button
                  type="button"
                  class="button is-small mr-1"
                  disabled={detailLoading || curDetailIdx <= 0}
                  onClick={() => {
                    if (curDetailIdx > 0) {
                      setVars((prev) => ({ ...prev, [detailVarKey]: detailOptions[curDetailIdx - 1].id }));
                    }
                  }}
                >
                  ‹
                </button>
                <div class="select is-small">
                  <select
                    disabled={detailLoading || detailOptions.length === 0}
                    value={vars[detailVarKey] || detailOptions[0]?.id || ''}
                    onChange={(e) =>
                      setVars((prev) => ({
                        ...prev,
                        [detailVarKey]: (e.target as HTMLSelectElement).value,
                      }))
                    }
                  >
                    {detailOptions.length === 0 ? (
                      <option value="">
                        {detailLoading
                          ? t(lang, 'common.loading')
                          : lang === 'zh'
                          ? '该时间段无记录'
                          : 'No records'}
                      </option>
                    ) : (
                      detailOptions.map((o) => (
                        <option key={o.id} value={o.id}>
                          {o.label}
                        </option>
                      ))
                    )}
                  </select>
                </div>
                <button
                  type="button"
                  class="button is-small ml-1"
                  disabled={detailLoading || curDetailIdx < 0 || curDetailIdx >= detailOptions.length - 1}
                  onClick={() => {
                    if (curDetailIdx >= 0 && curDetailIdx < detailOptions.length - 1) {
                      setVars((prev) => ({ ...prev, [detailVarKey]: detailOptions[curDetailIdx + 1].id }));
                    }
                  }}
                >
                  ›
                </button>
              </div>
            )}
            {visibleTemplateVars.map((tv) => {
              const lbl = translateGrafanaLabel(lang, tv.label || tv.name);
              const needsColon = !/[><=]$/.test(lbl.trim());
              const useSelect = tv.kind !== 'textbox' && tv.options.length > 0;
              const allOptVal = tv.all_value ?? '$__all';
              const joinedAll = tv.options.map((o) => o.value).join(',');
              const rawCur =
                vars[tv.name] ??
                tv.current ??
                (tv.include_all ? allOptVal : tv.options[0]?.value ?? '');
              const curVal =
                tv.include_all &&
                !tv.options.some((o) => o.value === rawCur) &&
                (rawCur === '$__all' || rawCur === tv.all_value || (joinedAll && rawCur === joinedAll))
                  ? allOptVal
                  : rawCur;
              return (
                <div key={tv.name} class="field is-grouped is-align-items-center mb-0">
                  <label class="label is-small mb-0 mr-1">
                    {lbl}
                    {needsColon ? ':' : ''}
                  </label>
                  {useSelect ? (
                    <div class="select is-small">
                      <select
                        value={curVal}
                        onChange={(e) =>
                          setVars((prev) => ({
                            ...prev,
                            [tv.name]: (e.target as HTMLSelectElement).value,
                          }))
                        }
                      >
                        {tv.include_all && (
                          <option value={allOptVal}>{t(lang, 'common.all')}</option>
                        )}
                        {tv.options.map((o) => (
                          <option key={o.value} value={o.value}>
                            {translateGrafanaOption(lang, o.text)}
                          </option>
                        ))}
                      </select>
                    </div>
                  ) : (
                    <input
                      type="text"
                      class="input is-small"
                      style={{ width: '110px' }}
                      value={vars[tv.name] ?? tv.current ?? ''}
                      onBlur={(e) =>
                        setVars((prev) => ({
                          ...prev,
                          [tv.name]: (e.target as HTMLInputElement).value,
                        }))
                      }
                      onKeyDown={(e) => {
                        if (e.key === 'Enter') {
                          setVars((prev) => ({
                            ...prev,
                            [tv.name]: (e.target as HTMLInputElement).value,
                          }));
                        }
                      }}
                    />
                  )}
                </div>
              );
            })}
          </div>

          <div class="is-size-7 has-text-grey is-tabular">
            {qres ? (
              <span>
                {visiblePanelCount} {t(lang, 'common.panels')} · {qres.elapsed_ms} ms
                {qres.cached ? ` · ${t(lang, 'common.cached')}` : ''}
              </span>
            ) : (
              <span>{t(lang, 'common.querying')}</span>
            )}
          </div>
        </div>
      ) : (
        <div class="is-flex is-justify-content-flex-end is-size-7 has-text-grey is-tabular px-1">
          {qres ? (
            <span>
              {visiblePanelCount} {t(lang, 'common.panels')} · {qres.elapsed_ms} ms
              {qres.cached ? ` · ${t(lang, 'common.cached')}` : ''}
            </span>
          ) : (
            <span>{t(lang, 'common.querying')}</span>
          )}
        </div>
      )}

      {err && <div class="notification is-warning is-light is-size-7 py-2">{err}</div>}

      {isDetailDash && detailLoaded && detailOptions.length === 0 ? (
        <div class="notification is-info is-light is-size-7 py-3">
          {lang === 'zh'
            ? isDriveDetail
              ? '所选时间范围内暂无行程记录，请尝试切换更长的时间范围。'
              : '所选时间范围内暂无充电记录，请尝试切换更长的时间范围。'
            : isDriveDetail
            ? 'No drives in the selected time range.'
            : 'No charges in the selected time range.'}
        </div>
      ) : null}

      {!(isDetailDash && detailLoaded && detailOptions.length === 0) &&
        sections.map((sec) => {
          const rawRow = (sec.rowPanel?.title || '').trim();
          const rowTitle = translateGrafanaLabel(lang, rawRow.replace(/\$\{?car_id\}?/g, carName));
          return (
            <div key={sec.key} style={{ display: 'flex', flexDirection: 'column', gap: '0.65rem' }}>
              {sec.rowPanel && !sec.hideHeader && (
                <button
                  type="button"
                  class="gf-row-header"
                  onClick={() =>
                    setCollapsedRows((prev) => ({ ...prev, [sec.rowPanel!.id]: !sec.collapsed }))
                  }
                >
                  <span>{sec.collapsed ? '▸' : '▾'} {rowTitle || carName || t(lang, 'common.section')}</span>
                  <span class="is-size-7 has-text-grey">{sec.collapsed ? t(lang, 'common.collapsed') : ''}</span>
                </button>
              )}

              {!sec.collapsed && sec.panels.length > 0 && (
                <div class="gf-grid">
                  {sec.panels.map(({ panel, gridStyle, heightPx }) => (
                    <GrafanaPanelRenderer
                      key={`panel-${panel.id}`}
                      panel={panel}
                      result={qres?.panels[String(panel.id)]}
                      settings={settings}
                      vars={qres?.resolved_vars || vars}
                      dashUid={uid}
                      lang={lang}
                      gridStyle={gridStyle}
                      panelHeightPx={heightPx}
                      onOpenDrive={onOpenDrive}
                      onOpenCharge={onOpenCharge}
                      onOpenDashboard={onOpenDashboard}
                      onOpenGeofenceLink={onOpenGeofenceLink}
                    />
                  ))}
                </div>
              )}
            </div>
          );
        })}
    </div>
  );
}
