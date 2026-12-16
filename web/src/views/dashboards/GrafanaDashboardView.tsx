import { useEffect, useState } from 'preact/hooks';
import {
  GlobalSettings,
  grafanaApi,
  GrafanaQueryResponse,
  NormalizedDashboard,
  TimeRangeQuery,
} from '../../lib/api';
import { Lang, t, translateGrafanaLabel } from '../../lib/i18n';
import { GrafanaPanelRenderer } from '../../components/GrafanaPanelRenderer';

interface Props {
  uid: string;
  carId: number;
  carName: string;
  settings: GlobalSettings;
  timeRange: TimeRangeQuery;
  lang: Lang;
  onOpenDrive: (id: number) => void;
  onOpenCharge: (id: number) => void;
  onOpenDashboard: (uid: string) => void;
}

function resolveRangeMs(tr: TimeRangeQuery, defaultFrom: string): { from_ms?: number; to_ms?: number } {
  const now = Date.now();
  if (tr.from || tr.to) {
    return {
      from_ms: tr.from ? Date.parse(`${tr.from}T00:00:00Z`) : undefined,
      to_ms: tr.to ? Date.parse(`${tr.to}T23:59:59Z`) : now,
    };
  }
  const r = tr.range || defaultFrom.replace('now-', '');
  const map: Record<string, number> = {
    '6h': 6 * 3600_000,
    '24h': 24 * 3600_000,
    '7d': 7 * 86400_000,
    '30d': 30 * 86400_000,
    '90d': 90 * 86400_000,
    '1y': 365 * 86400_000,
    all: 10 * 365 * 86400_000,
  };
  const span = map[r];
  return span ? { from_ms: now - span, to_ms: now } : {};
}

export function GrafanaDashboardView({
  uid,
  carId,
  carName,
  settings,
  timeRange,
  lang,
  onOpenDrive,
  onOpenCharge,
  onOpenDashboard,
}: Props) {
  const [dash, setDash] = useState<NormalizedDashboard | null>(null);
  const [vars, setVars] = useState<Record<string, string>>({});
  const [qres, setQres] = useState<GrafanaQueryResponse | null>(null);
  const [collapsedRows, setCollapsedRows] = useState<Record<number, boolean>>({});
  const [loading, setLoading] = useState(true);
  const [err, setErr] = useState<string | null>(null);

  useEffect(() => {
    let alive = true;
    setLoading(true);
    setErr(null);
    setQres(null);
    grafanaApi
      .get(uid)
      .then((d) => {
        if (!alive) return;
        setDash(d);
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
    if (!dash) return;
    let alive = true;
    const { from_ms, to_ms } = resolveRangeMs(timeRange, dash.time_from);
    const mergedVars = { ...vars, car_id: String(carId) };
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
  }, [dash, uid, carId, timeRange.range, timeRange.from, timeRange.to, JSON.stringify(vars)]);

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

  // Track active row section while iterating panels in layout order
  let currentRowCollapsed = false;

  return (
    <div style={{ display: 'flex', flexDirection: 'column', gap: '0.85rem' }}>
      {(visibleTemplateVars.length > 0 || qres) && (
        <div class="box py-2 px-3 is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center" style={{ gap: '0.5rem', marginBottom: 0 }}>
          <div class="is-flex is-flex-wrap-wrap is-align-items-center" style={{ gap: '0.65rem' }}>
            {visibleTemplateVars.map((tv) => {
              const lbl = translateGrafanaLabel(lang, tv.label || tv.name);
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
                  <label class="label is-small mb-0 mr-1">{lbl}:</label>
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
                            {o.text}
                          </option>
                        ))}
                      </select>
                    </div>
                  ) : (
                    <input
                      type="text"
                      class="input is-small"
                      style={{ width: '120px' }}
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
                {dash.panels.length} {t(lang, 'common.panels')} · {qres.elapsed_ms} ms
                {qres.cached ? ` · ${t(lang, 'common.cached')}` : ''}
              </span>
            ) : (
              <span>{t(lang, 'common.querying')}</span>
            )}
          </div>
        </div>
      )}

      {err && <div class="notification is-warning is-light is-size-7 py-2">{err}</div>}

      <div class="gf-grid">
        {dash.panels.map((p) => {
          if (p.panel_type === 'row') {
            const isCollapsed = collapsedRows[p.id] ?? p.collapsed;
            currentRowCollapsed = isCollapsed;
            const rawRow = (p.title || '').trim();
            // Hide redundant default '$car_id' row header unless it is collapsed or has a real section title
            if (!isCollapsed && (rawRow === '' || rawRow === '$car_id' || rawRow === '${car_id}')) {
              return null;
            }
            const rowTitle = translateGrafanaLabel(lang, rawRow.replace(/\$\{?car_id\}?/g, carName));
            return (
              <button
                key={`row-${p.id}`}
                type="button"
                class="gf-row-header"
                onClick={() =>
                  setCollapsedRows((prev) => ({ ...prev, [p.id]: !isCollapsed }))
                }
              >
                <span>{isCollapsed ? '▸' : '▾'} {rowTitle || carName || t(lang, 'common.section')}</span>
                <span class="is-size-7 has-text-grey">{isCollapsed ? t(lang, 'common.collapsed') : ''}</span>
              </button>
            );
          }

          if (p.parent_row_id != null && (collapsedRows[p.parent_row_id] ?? currentRowCollapsed)) {
            return null;
          }

          return (
            <GrafanaPanelRenderer
              key={`panel-${p.id}`}
              panel={p}
              result={qres?.panels[String(p.id)]}
              settings={settings}
              vars={qres?.resolved_vars || vars}
              dashUid={uid}
              lang={lang}
              onOpenDrive={onOpenDrive}
              onOpenCharge={onOpenCharge}
              onOpenDashboard={onOpenDashboard}
            />
          );
        })}
      </div>
    </div>
  );
}
