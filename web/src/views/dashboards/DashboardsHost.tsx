import { useEffect, useState } from 'preact/hooks';
import {
  CarInfo,
  GlobalSettings,
  GrafanaDashboardListItem,
  TimeRangeQuery,
} from '../../lib/api';
import { Lang, t, translateDashboardTitle } from '../../lib/i18n';
import { TimeRangeBar } from '../../components/GrafanaWidgets';
import { GrafanaDashboardView } from './GrafanaDashboardView';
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
  lang: Lang;
  onNavigateHome: () => void;
  onSelectDashboard: (uid: string) => void;
  onSelectCarId: (carId: number) => void;
}

export function DashboardsHost({
  uid,
  dashboards,
  carId,
  cars,
  settings,
  lang,
  onNavigateHome,
  onSelectDashboard,
  onSelectCarId,
}: Props) {
  const [timeRange, setTimeRange] = useState<TimeRangeQuery>({ range: '30d' });
  const [driveDetailId, setDriveDetailId] = useState<number | null>(null);
  const [chargeDetailId, setChargeDetailId] = useState<number | null>(null);

  useEffect(() => {
    setDriveDetailId(null);
    setChargeDetailId(null);
  }, [uid]);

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
      : translateDashboardTitle(lang, currentItem?.title || uid);

  return (
    <div>
      <nav class="breadcrumb mb-3" aria-label="breadcrumbs">
        <ul>
          <li><a onClick={onNavigateHome}>{t(lang, 'nav.home')}</a></li>
          <li><a onClick={() => onSelectDashboard('kOuP_Fggz')}>{t(lang, 'nav.dashboards')}</a></li>
          <li class="is-active"><a aria-current="page">{title}</a></li>
        </ul>
      </nav>

      {driveDetailId == null && chargeDetailId == null && (
        <div class="box py-2 px-3 is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center mb-4" style={{ gap: '0.5rem' }}>
          <div class="is-flex is-flex-wrap-wrap is-align-items-center" style={{ gap: '0.5rem' }}>
            <div class="select is-small">
              <select
                aria-label="Select dashboard"
                value={uid}
                onChange={(e) => onSelectDashboard((e.target as HTMLSelectElement).value)}
              >
                {dashboards.map((d) => (
                  <option key={d.uid} value={d.uid}>
                    {translateDashboardTitle(lang, d.title)}
                    {d.folder === 'Internal' ? (lang === 'zh' ? ' (内置)' : ' (Internal)') : ''}
                  </option>
                ))}
                <option value="monthly-report">{t(lang, 'nav.monthly_report_full')}</option>
              </select>
            </div>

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

          {uid !== 'monthly-report' && (
            <TimeRangeBar value={timeRange} onChange={setTimeRange} lang={lang} />
          )}
        </div>
      )}

      {driveDetailId != null ? (
        <DriveDetailPanel
          driveId={driveDetailId}
          settings={settings}
          lang={lang}
          onClose={() => setDriveDetailId(null)}
        />
      ) : chargeDetailId != null ? (
        <ChargeDetailPanel
          chargeId={chargeDetailId}
          settings={settings}
          lang={lang}
          onClose={() => setChargeDetailId(null)}
        />
      ) : uid === 'monthly-report' ? (
        <MonthlyReportDashboardView carId={carId} settings={settings} lang={lang} />
      ) : (
        <GrafanaDashboardView
          uid={uid}
          carId={carId}
          carName={carName}
          settings={settings}
          timeRange={timeRange}
          lang={lang}
          onOpenDrive={(id) => setDriveDetailId(id)}
          onOpenCharge={(id) => setChargeDetailId(id)}
          onOpenDashboard={(u) => onSelectDashboard(u)}
        />
      )}
    </div>
  );
}
