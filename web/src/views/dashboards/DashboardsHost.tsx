import { useEffect, useState } from 'preact/hooks';
import {
  api,
  BatteryHealthReport,
  CarInfo,
  DEFAULT_FEATURE_PREFS,
  FeaturePrefs,
  fmtLen,
  GlobalSettings,
  GrafanaDashboardListItem,
  TimeRangeQuery,
} from '../../lib/api';
import { Lang, t, translateDashboardTitle } from '../../lib/i18n';
import { TimeRangeBar } from '../../components/GrafanaWidgets';
import { GrafanaDashboardView } from './GrafanaDashboardView';
import { JourneysView } from './JourneysView';
import { YearReviewView } from './YearReviewView';
import {
  ChargeDetailPanel,
  DriveDetailPanel,
  MonthlyReportDashboardView,
} from './DetailAndReportViews';

interface Props {
  uid: string;
  dashboards: GrafanaDashboardListItem[];
  carId: number;
  cars: CarInfo[];
  settings: GlobalSettings;
  prefs?: FeaturePrefs;
  lang: Lang;
  showDashboardSelect?: boolean;
  initialVars?: Record<string, string>;
  initialTimeRange?: TimeRangeQuery;
  initNonce?: number;
  onNavigateHome: () => void;
  onSelectDashboard: (
    uid: string,
    opts?: { vars?: Record<string, string>; timeRange?: TimeRangeQuery }
  ) => void;
  onSelectCarId: (carId: number) => void;
  onOpenGeofenceLink?: (href: string) => void;
}

const STATIC_LIFETIME_UIDS = new Set([
  'monthly-report',
  'journeys',
  'year-review',
  'jchmRiqUfXgTM',
  'jchmDbInfo',
]);

function mapTimeFromToPresetKey(timeFrom?: string): string | undefined {
  if (!timeFrom) return undefined;
  const r = timeFrom.replace(/^now-/, '').trim();
  if (r === '6h' || r === '24h' || r === '7d' || r === '30d' || r === '90d' || r === '6M' || r === '1y' || r === 'all') {
    return r;
  }
  if (r === '3M') return '90d';
  if (/^\d+y$/.test(r)) {
    const yrs = parseInt(r, 10);
    return yrs <= 1 ? '1y' : 'all';
  }
  return undefined;
}

export function DashboardsHost({
  uid,
  dashboards,
  carId,
  cars,
  settings,
  prefs = DEFAULT_FEATURE_PREFS,
  lang,
  showDashboardSelect = false,
  initialVars,
  initialTimeRange,
  initNonce = 0,
  onNavigateHome,
  onSelectDashboard,
  onSelectCarId,
  onOpenGeofenceLink,
}: Props) {
  const [timeRange, setTimeRange] = useState<TimeRangeQuery>(() => initialTimeRange || {});
  const [defaultRangeKey, setDefaultRangeKey] = useState<string | undefined>(undefined);
  const [driveDetail, setDriveDetail] = useState<{ id: number; carId: number } | null>(null);
  const [chargeDetail, setChargeDetail] = useState<{ id: number; carId: number } | null>(null);
  const [batForecast, setBatForecast] = useState<BatteryHealthReport | null>(null);

  useEffect(() => {
    if (uid !== 'jchmRiqUfXgTM') {
      setBatForecast(null);
      return;
    }
    let alive = true;
    api
      .batteryHealth(carId)
      .then((res) => {
        if (alive) setBatForecast(res);
      })
      .catch(() => {
        if (alive) setBatForecast(null);
      });
    return () => {
      alive = false;
    };
  }, [uid, carId]);

  useEffect(() => {
    setDriveDetail(null);
    setChargeDetail(null);
    setTimeRange(initialTimeRange || {});
    setDefaultRangeKey(undefined);
  }, [uid, initNonce]);

  useEffect(() => {
    setDriveDetail(null);
    setChargeDetail(null);
  }, [carId]);

  const driveDetailId = driveDetail && driveDetail.carId === carId ? driveDetail.id : null;
  const chargeDetailId = chargeDetail && chargeDetail.carId === carId ? chargeDetail.id : null;

  const currentItem = dashboards.find((d) => d.uid === uid);
  const currentCar = cars.find((c) => c.car.id === carId);
  const carName = currentCar?.car.name || currentCar?.car.vin || `#${carId}`;
  const title =
    driveDetailId != null
      ? t(lang, 'detail.drive_title', { id: driveDetailId })
      : chargeDetailId != null
      ? t(lang, 'detail.charge_title', { id: chargeDetailId })
      : uid === 'monthly-report'
      ? t(lang, 'nav.monthly_report')
      : uid === 'journeys'
      ? t(lang, 'nav.journeys')
      : uid === 'year-review'
      ? t(lang, 'nav.year_review')
      : translateDashboardTitle(lang, currentItem?.title || uid);

  return (
    <div>
      {driveDetailId == null && chargeDetailId == null && (
        <div
          class="box py-2 px-3 is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center mb-3 tm-dash-header"
          style={{ gap: '0.5rem' }}
        >
          <div class="is-flex is-flex-wrap-wrap is-align-items-center" style={{ gap: '0.6rem' }}>
            <nav class="breadcrumb mb-0 is-size-7 tm-dash-breadcrumb" aria-label="breadcrumbs">
              <ul>
                <li><a onClick={onNavigateHome}>{t(lang, 'nav.home')}</a></li>
                <li class="is-active"><a aria-current="page">{title}</a></li>
              </ul>
            </nav>

            {showDashboardSelect && (
              <div class="select is-small">
                <select
                  aria-label="Select dashboard"
                  value={uid}
                  onChange={(e) => onSelectDashboard((e.target as HTMLSelectElement).value)}
                >
                  <option value="monthly-report">{t(lang, 'nav.monthly_report')}</option>
                  {prefs.year_review_enabled && (
                    <option value="year-review">{t(lang, 'nav.year_review')}</option>
                  )}
                  {dashboards.map((d) => (
                    <option key={d.uid} value={d.uid}>
                      {translateDashboardTitle(lang, d.title)}
                    </option>
                  ))}
                </select>
              </div>
            )}

            {cars.length > 1 && (
              <div class="select is-small">
                <select
                  aria-label="Select vehicle"
                  value={carId}
                  onChange={(e) => onSelectCarId(Number((e.target as HTMLSelectElement).value))}
                >
                  {[...cars]
                    .sort((a, b) => Number(b.settings.enabled) - Number(a.settings.enabled) || a.car.id - b.car.id)
                    .map((c) => (
                      <option key={c.car.id} value={c.car.id}>
                        {c.car.name || c.car.vin}
                        {!c.settings.enabled ? ` (${t(lang, 'common.disabled')})` : ''}
                      </option>
                    ))}
                </select>
              </div>
            )}
          </div>

          {!STATIC_LIFETIME_UIDS.has(uid) && (
            <TimeRangeBar
              value={timeRange}
              defaultRangeKey={defaultRangeKey}
              onChange={setTimeRange}
              lang={lang}
            />
          )}
        </div>
      )}

      {driveDetailId != null ? (
        <DriveDetailPanel
          key={`${carId}-${driveDetailId}`}
          driveId={driveDetailId}
          settings={settings}
          prefs={prefs}
          carName={carName}
          lang={lang}
          onClose={() => setDriveDetail(null)}
        />
      ) : chargeDetailId != null ? (
        <ChargeDetailPanel
          key={`${carId}-${chargeDetailId}`}
          chargeId={chargeDetailId}
          settings={settings}
          lang={lang}
          onClose={() => setChargeDetail(null)}
          onCostSaved={() =>
            setTimeRange((prev) => ({ ...prev, nonce: (prev.nonce || 0) + 1 }))
          }
        />
      ) : uid === 'monthly-report' ? (
        <MonthlyReportDashboardView
          carId={carId}
          carName={carName}
          settings={settings}
          prefs={prefs}
          lang={lang}
        />
      ) : uid === 'journeys' ? (
        <JourneysView
          carId={carId}
          carName={carName}
          settings={settings}
          prefs={prefs}
          lang={lang}
          onOpenDrive={(id) => setDriveDetail({ id, carId })}
        />
      ) : uid === 'year-review' ? (
        <YearReviewView
          carId={carId}
          carName={carName}
          settings={settings}
          prefs={prefs}
          lang={lang}
          onOpenDrive={(id) => setDriveDetail({ id, carId })}
        />
      ) : (
        <>
          {uid === 'jchmRiqUfXgTM' && batForecast && (
            <div class="box py-3 px-4 mb-3">
              <div class="is-size-7 has-text-weight-semibold mb-2">{t(lang, 'bat.forecast_title')}</div>
              <div class="tm-forecast-grid is-tabular">
                <div class="tm-forecast-item">
                  <span class="is-size-7 has-text-grey">{t(lang, 'bat.loss_yr')}</span>
                  <strong>{batForecast.loss_pct_per_year != null ? `${batForecast.loss_pct_per_year.toFixed(2)}%` : '—'}</strong>
                </div>
                <div class="tm-forecast-item">
                  <span class="is-size-7 has-text-grey">{t(lang, 'bat.loss_10k')}</span>
                  <strong>{batForecast.loss_pct_per_10k_km != null ? `${batForecast.loss_pct_per_10k_km.toFixed(2)}%` : '—'}</strong>
                </div>
                <div class="tm-forecast-item">
                  <span class="is-size-7 has-text-grey">{t(lang, 'bat.est_100k')}</span>
                  <strong>
                    {batForecast.projected_100k_km_pct != null
                      ? `${batForecast.projected_100k_km_pct.toFixed(1)}%${batForecast.projected_100k_km_kwh != null ? ` (${batForecast.projected_100k_km_kwh.toFixed(1)} kWh)` : ''}`
                      : '—'}
                  </strong>
                </div>
                <div class="tm-forecast-item">
                  <span class="is-size-7 has-text-grey">{t(lang, 'bat.est_200k')}</span>
                  <strong>
                    {batForecast.projected_200k_km_pct != null
                      ? `${batForecast.projected_200k_km_pct.toFixed(1)}%${batForecast.projected_200k_km_kwh != null ? ` (${batForecast.projected_200k_km_kwh.toFixed(1)} kWh)` : ''}`
                      : '—'}
                  </strong>
                </div>
                <div class="tm-forecast-item">
                  <span class="is-size-7 has-text-grey">{t(lang, 'bat.est_80pct')}</span>
                  <strong>
                    {batForecast.projected_80pct_km != null
                      ? fmtLen(batForecast.projected_80pct_km, settings.unit_of_length, 0)
                      : '—'}
                  </strong>
                </div>
              </div>
            </div>
          )}
          <GrafanaDashboardView
            key={uid}
            uid={uid}
            carId={carId}
            carName={carName}
            settings={settings}
            timeRange={timeRange}
            initialVars={initialVars}
            lang={lang}
            onDashLoaded={(tf) => setDefaultRangeKey(mapTimeFromToPresetKey(tf))}
            onOpenDrive={(id) => setDriveDetail({ id, carId })}
            onOpenCharge={(id) => setChargeDetail({ id, carId })}
            onOpenDashboard={(u, opts) => onSelectDashboard(u, opts)}
            onOpenGeofenceLink={onOpenGeofenceLink}
          />
        </>
      )}
    </div>
  );
}
