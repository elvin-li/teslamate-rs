import { useEffect, useState } from 'preact/hooks';
import { api, BootstrapData, VehicleSummary } from './lib/api';
import { LiveView } from './views/LiveView';
import { DrivesView } from './views/DrivesView';
import { ChargesView } from './views/ChargesView';
import { BatteryEfficiencyView } from './views/BatteryEfficiencyView';
import { DataManagementView } from './views/DataManagementView';
import { GeofencesSettingsView } from './views/GeofencesSettingsView';

type Tab = 'live' | 'drives' | 'charges' | 'battery' | 'data' | 'settings';

const TABS: [Tab, string][] = [
  ['live', '实时座舱'],
  ['drives', '行程回放'],
  ['charges', '充电账单'],
  ['battery', '电池能耗'],
  ['data', '数据管理'],
  ['settings', '围栏设置'],
];

export function App() {
  const [tab, setTab] = useState<Tab>('live');
  const [boot, setBoot] = useState<BootstrapData | null>(null);
  const [carId, setCarId] = useState<number>(1);
  const [summaries, setSummaries] = useState<Record<string, VehicleSummary>>({});
  const [wsConnected, setWsConnected] = useState(false);

  async function refreshBootstrap() {
    const data = await api.bootstrap();
    setBoot(data);
    setSummaries((prev) => ({ ...prev, ...data.summaries }));
    if (data.cars.length > 0) {
      const preferred =
        data.cars.find((c) => c.settings.enabled)?.car.id ?? data.cars[0].car.id;
      setCarId((prev) => (boot && data.cars.some((c) => c.car.id === prev) ? prev : preferred));
    }
  }

  useEffect(() => {
    refreshBootstrap();
  }, []);

  useEffect(() => {
    let closed = false;
    let timer: number | undefined;
    function connect() {
      const wsUrl = new URL('ws/live', document.baseURI);
      wsUrl.protocol = wsUrl.protocol === 'https:' ? 'wss:' : 'ws:';
      const ws = new WebSocket(wsUrl.toString());
      ws.onopen = () => setWsConnected(true);
      ws.onmessage = (ev) => {
        try {
          const sum = JSON.parse(ev.data) as VehicleSummary;
          setSummaries((prev) => ({ ...prev, [String(sum.car_id)]: sum }));
        } catch {
          // ignore
        }
      };
      ws.onclose = () => {
        setWsConnected(false);
        if (!closed) timer = window.setTimeout(connect, 3000);
      };
    }
    connect();
    return () => {
      closed = true;
      if (timer) clearTimeout(timer);
    };
  }, []);

  if (!boot) {
    return (
      <div class="min-h-screen flex items-center justify-center text-slate-400 text-sm">
        正在加载 TeslaMate-RS…
      </div>
    );
  }

  const activeCar = boot.cars.find((c) => c.car.id === carId) || boot.cars[0] || null;
  const activeSummary = summaries[String(carId)] || null;

  return (
    <div class="min-h-screen flex flex-col">
      <header class="sticky top-0 z-50 border-b border-slate-800/80 bg-[#090c12]/95 backdrop-blur">
        <div class="max-w-7xl mx-auto px-3 sm:px-5 py-2.5 flex flex-wrap items-center justify-between gap-2">
          <div class="flex items-center gap-3">
            <span class="font-bold tracking-tight text-white text-base">
              TeslaMate<span class="text-sky-400">-RS</span>
            </span>
            <span
              class={`inline-block h-2 w-2 rounded-full ${wsConnected ? 'bg-emerald-400' : 'bg-slate-600'}`}
              title={wsConnected ? 'WebSocket 已连接' : 'WebSocket 重连中'}
            />
            {boot.cars.length > 0 && (
              <select
                aria-label="选择车辆"
                value={carId}
                onChange={(e) => setCarId(Number(e.currentTarget.value))}
                class="rounded-md bg-slate-900 border border-slate-700 px-2 py-1 text-xs text-slate-100"
              >
                {boot.cars.map((c) => (
                  <option key={c.car.id} value={c.car.id}>
                    {c.car.name || c.car.vin}
                  </option>
                ))}
              </select>
            )}
          </div>
          <nav class="flex gap-1 overflow-x-auto" aria-label="主导航">
            {TABS.map(([id, label]) => (
              <button
                key={id}
                type="button"
                onClick={() => setTab(id)}
                class={`px-3 py-1.5 rounded-lg text-xs font-medium whitespace-nowrap cursor-pointer transition-colors ${
                  tab === id
                    ? 'bg-sky-500/20 text-sky-300 border border-sky-500/40'
                    : 'text-slate-400 hover:text-slate-200 hover:bg-slate-800/50 border border-transparent'
                }`}
              >
                {label}
              </button>
            ))}
          </nav>
        </div>
      </header>

      <main class="flex-1 max-w-7xl w-full mx-auto px-3 sm:px-5 py-4">
        {tab === 'live' && (
          <LiveView
            carId={carId}
            summary={activeSummary}
            settings={boot.settings}
            onRefresh={refreshBootstrap}
          />
        )}
        {tab === 'drives' && (
          <DrivesView
            carId={carId}
            settings={boot.settings}
            geofences={boot.geofences}
          />
        )}
        {tab === 'charges' && (
          <ChargesView carId={carId} settings={boot.settings} />
        )}
        {tab === 'battery' && (
          <BatteryEfficiencyView carId={carId} settings={boot.settings} />
        )}
        {tab === 'data' && (
          <DataManagementView
            carId={carId}
            cars={boot.cars}
            onCarsChanged={refreshBootstrap}
          />
        )}
        {tab === 'settings' && (
          <GeofencesSettingsView
            carId={carId}
            carSettings={activeCar?.settings ?? null}
            settings={boot.settings}
            geofences={boot.geofences}
            tokenStatus={boot.token_status}
            onUpdated={refreshBootstrap}
          />
        )}
      </main>
    </div>
  );
}
