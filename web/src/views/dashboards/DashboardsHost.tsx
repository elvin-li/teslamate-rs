import { useEffect, useState } from 'preact/hooks';
import {
  CarInfo,
  GlobalSettings,
  GrafanaDashboardListItem,
  TimeRangeQuery,
} from '../../lib/api';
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
  const title =
    driveDetailId != null
      ? `Drive #${driveDetailId}`
      : chargeDetailId != null
      ? `Charge #${chargeDetailId}`
      : uid === 'monthly-report'
      ? 'Monthly Report'
      : currentItem?.title || uid;

  return (
    <div>
      <nav class="breadcrumb mb-3" aria-label="breadcrumbs">
        <ul>
          <li><a onClick={onNavigateHome}>Home</a></li>
          <li><a onClick={() => onSelectDashboard('kOuP_Fggz')}>Dashboards</a></li>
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
                    {d.title}{d.folder === 'Internal' ? ' (Internal)' : ''}
                  </option>
                ))}
                <option value="monthly-report">Monthly Report (Footprint)</option>
              </select>
            </div>

            {cars.length > 1 && (
              <div class="select is-small">
                <select
                  aria-label="Select vehicle"
                  value={carId}
                  onChange={(e) => onSelectCarId(Number((e.target as HTMLSelectElement).value))}
                >
                  {cars.map((c) => (
                    <option key={c.car.id} value={c.car.id}>
                      {c.car.name || c.car.vin}
                    </option>
                  ))}
                </select>
              </div>
            )}
          </div>

          {uid !== 'monthly-report' && (
            <TimeRangeBar value={timeRange} onChange={setTimeRange} />
          )}
        </div>
      )}

      {driveDetailId != null ? (
        <DriveDetailPanel
          driveId={driveDetailId}
          settings={settings}
          onClose={() => setDriveDetailId(null)}
        />
      ) : chargeDetailId != null ? (
        <ChargeDetailPanel
          chargeId={chargeDetailId}
          settings={settings}
          onClose={() => setChargeDetailId(null)}
        />
      ) : uid === 'monthly-report' ? (
        <MonthlyReportDashboardView carId={carId} settings={settings} />
      ) : (
        <GrafanaDashboardView
          uid={uid}
          carId={carId}
          settings={settings}
          timeRange={timeRange}
          onOpenDrive={(id) => setDriveDetailId(id)}
          onOpenCharge={(id) => setChargeDetailId(id)}
        />
      )}
    </div>
  );
}
