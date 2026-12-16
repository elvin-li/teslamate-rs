import { useEffect, useState } from 'preact/hooks';
import {
  api,
  BootstrapData,
  CarSettings,
  fetchImportStatus,
  GlobalSettings,
  ImportStatusResponse,
  triggerImport,
} from '../lib/api';

interface Props {
  bootstrap: BootstrapData;
  selectedCarId: number;
  onSelectCarId: (carId: number) => void;
  onUpdated: () => Promise<void>;
}

export function SettingsView({
  bootstrap,
  selectedCarId,
  onSelectCarId,
  onUpdated,
}: Props) {
  const [gs, setGs] = useState<GlobalSettings>(bootstrap.settings);
  const currentCar = bootstrap.cars.find((c) => c.car.id === selectedCarId) || bootstrap.cars[0];
  const [cs, setCs] = useState<CarSettings | null>(currentCar?.settings || null);

  const [accessToken, setAccessToken] = useState('');
  const [refreshToken, setRefreshToken] = useState('');
  const [imp, setImp] = useState<ImportStatusResponse | null>(null);
  const [busy, setBusy] = useState(false);
  const [msg, setMsg] = useState<string | null>(null);

  useEffect(() => {
    setGs(bootstrap.settings);
  }, [bootstrap.settings]);

  useEffect(() => {
    const found = bootstrap.cars.find((c) => c.car.id === selectedCarId) || bootstrap.cars[0];
    setCs(found?.settings || null);
  }, [selectedCarId, bootstrap.cars]);

  useEffect(() => {
    fetchImportStatus().then(setImp).catch(() => {});
  }, []);

  async function saveGlobal(patch: Partial<GlobalSettings>) {
    const next = { ...gs, ...patch };
    setGs(next);
    setMsg(null);
    try {
      await api.updateSettings(patch);
      await onUpdated();
      setMsg('Global settings saved.');
    } catch (e: any) {
      setMsg(e?.message || String(e));
    }
  }

  async function saveCar(patch: Partial<CarSettings>) {
    if (!currentCar || !cs) return;
    setCs({ ...cs, ...patch });
    setMsg(null);
    try {
      await api.updateCarSettings(currentCar.car.id, patch);
      await onUpdated();
      setMsg('Vehicle settings saved.');
    } catch (e: any) {
      setMsg(e?.message || String(e));
    }
  }

  async function submitTokens(e: Event) {
    e.preventDefault();
    setBusy(true);
    setMsg(null);
    try {
      await api.saveTokens(accessToken.trim(), refreshToken.trim());
      setAccessToken('');
      setRefreshToken('');
      await onUpdated();
      setMsg('Tesla API tokens encrypted & saved.');
    } catch (er: any) {
      setMsg(er?.message || String(er));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div class="space-y-6">
      <h1 class="text-xl font-semibold" style={{ color: 'var(--tm-text-strong)' }}>
        Settings
      </h1>

      {msg && (
        <div class="tm-card px-4 py-2 text-xs" style={{ borderColor: 'var(--tm-link)' }}>
          {msg}
        </div>
      )}

      <div class="grid gap-5 lg:grid-cols-2">
        {/* Global Settings matching settings_live/index.html.heex */}
        <section class="tm-card p-5 space-y-4">
          <h2 class="text-base font-semibold border-b pb-2" style={{ borderColor: 'var(--tm-border)', color: 'var(--tm-text-strong)' }}>
            General Settings
          </h2>

          <div class="grid sm:grid-cols-2 gap-3 text-sm">
            <label class="block space-y-1">
              <span class="text-xs" style={{ color: 'var(--tm-text-muted)' }}>Units · Length</span>
              <select
                class="tm-select w-full"
                value={gs.unit_of_length}
                onChange={(e) => saveGlobal({ unit_of_length: (e.target as HTMLSelectElement).value as 'km' | 'mi' })}
              >
                <option value="km">km</option>
                <option value="mi">mi</option>
              </select>
            </label>

            <label class="block space-y-1">
              <span class="text-xs" style={{ color: 'var(--tm-text-muted)' }}>Units · Temperature</span>
              <select
                class="tm-select w-full"
                value={gs.unit_of_temperature}
                onChange={(e) => saveGlobal({ unit_of_temperature: (e.target as HTMLSelectElement).value as 'C' | 'F' })}
              >
                <option value="C">°C</option>
                <option value="F">°F</option>
              </select>
            </label>

            <label class="block space-y-1">
              <span class="text-xs" style={{ color: 'var(--tm-text-muted)' }}>Units · Tire Pressure</span>
              <select
                class="tm-select w-full"
                value={gs.unit_of_pressure}
                onChange={(e) => saveGlobal({ unit_of_pressure: (e.target as HTMLSelectElement).value as 'bar' | 'psi' })}
              >
                <option value="bar">bar</option>
                <option value="psi">psi</option>
              </select>
            </label>

            <label class="block space-y-1">
              <span class="text-xs" style={{ color: 'var(--tm-text-muted)' }}>Preferred Range</span>
              <select
                class="tm-select w-full"
                value={gs.preferred_range}
                onChange={(e) => saveGlobal({ preferred_range: (e.target as HTMLSelectElement).value as 'ideal' | 'rated' })}
              >
                <option value="ideal">ideal</option>
                <option value="rated">rated</option>
              </select>
            </label>

            <label class="block space-y-1">
              <span class="text-xs" style={{ color: 'var(--tm-text-muted)' }}>Theme</span>
              <select
                class="tm-select w-full"
                value={gs.theme_mode}
                onChange={(e) => saveGlobal({ theme_mode: (e.target as HTMLSelectElement).value })}
              >
                <option value="dark">Dark</option>
                <option value="light">Light</option>
                <option value="system">System</option>
              </select>
            </label>

            <label class="block space-y-1">
              <span class="text-xs" style={{ color: 'var(--tm-text-muted)' }}>Base URL</span>
              <input
                type="url"
                class="tm-input w-full"
                value={gs.base_url || ''}
                placeholder="https://teslamate.example.com"
                onBlur={(e) => {
                  const val = (e.target as HTMLInputElement).value.trim() || null;
                  if (val !== gs.base_url) saveGlobal({ base_url: val });
                }}
              />
            </label>
          </div>
        </section>

        {/* Vehicle Settings */}
        <section class="tm-card p-5 space-y-4">
          <div class="flex items-center justify-between border-b pb-2" style={{ borderColor: 'var(--tm-border)' }}>
            <h2 class="text-base font-semibold" style={{ color: 'var(--tm-text-strong)' }}>
              Vehicle Settings
            </h2>
            {bootstrap.cars.length > 1 && (
              <select
                class="tm-select text-xs py-1"
                value={selectedCarId}
                onChange={(e) => onSelectCarId(Number((e.target as HTMLSelectElement).value))}
              >
                {bootstrap.cars.map((c) => (
                  <option key={c.car.id} value={c.car.id}>
                    {c.car.name || c.car.vin}
                  </option>
                ))}
              </select>
            )}
          </div>

          {!cs ? (
            <div class="text-xs" style={{ color: 'var(--tm-text-muted)' }}>No vehicle configured</div>
          ) : (
            <div class="space-y-3 text-sm">
              <div class="grid grid-cols-2 gap-3">
                <label class="block space-y-1">
                  <span class="text-xs" style={{ color: 'var(--tm-text-muted)' }}>Time to Try Sleeping (min)</span>
                  <input
                    type="number"
                    min="1"
                    class="tm-input w-full"
                    value={cs.suspend_min}
                    onBlur={(e) => saveCar({ suspend_min: Number((e.target as HTMLInputElement).value) || 12 })}
                  />
                </label>

                <label class="block space-y-1">
                  <span class="text-xs" style={{ color: 'var(--tm-text-muted)' }}>Idle Time Before Trying to Sleep (min)</span>
                  <input
                    type="number"
                    min="1"
                    class="tm-input w-full"
                    value={cs.suspend_after_idle_min}
                    onBlur={(e) =>
                      saveCar({ suspend_after_idle_min: Number((e.target as HTMLInputElement).value) || 15 })
                    }
                  />
                </label>

                <label class="block space-y-1">
                  <span class="text-xs" style={{ color: 'var(--tm-text-muted)' }}>Pack Usable Capacity New (kWh override)</span>
                  <input
                    type="number"
                    step="0.1"
                    class="tm-input w-full"
                    value={cs.usable_kwh_new ?? ''}
                    placeholder="Auto-estimate"
                    onBlur={(e) => {
                      const raw = (e.target as HTMLInputElement).value.trim();
                      saveCar({ usable_kwh_new: raw === '' ? null : Number(raw) });
                    }}
                  />
                </label>
              </div>

              <div class="grid sm:grid-cols-2 gap-2 pt-1 text-xs">
                <label class="flex items-center gap-2 cursor-pointer">
                  <input
                    type="checkbox"
                    checked={cs.req_not_unlocked}
                    onChange={(e) => saveCar({ req_not_unlocked: (e.target as HTMLInputElement).checked })}
                  />
                  <span>Sleep Requirement: Vehicle must be locked</span>
                </label>
                <label class="flex items-center gap-2 cursor-pointer">
                  <input
                    type="checkbox"
                    checked={cs.free_supercharging}
                    onChange={(e) => saveCar({ free_supercharging: (e.target as HTMLInputElement).checked })}
                  />
                  <span>Free Supercharging</span>
                </label>
                <label class="flex items-center gap-2 cursor-pointer">
                  <input
                    type="checkbox"
                    checked={cs.use_streaming_api}
                    onChange={(e) => saveCar({ use_streaming_api: (e.target as HTMLInputElement).checked })}
                  />
                  <span>Use Streaming API</span>
                </label>
                <label class="flex items-center gap-2 cursor-pointer">
                  <input
                    type="checkbox"
                    checked={cs.enabled}
                    onChange={(e) => saveCar({ enabled: (e.target as HTMLInputElement).checked })}
                  />
                  <span>Logging Enabled</span>
                </label>
                <label class="flex items-center gap-2 cursor-pointer">
                  <input
                    type="checkbox"
                    checked={cs.lfp_battery}
                    onChange={(e) => saveCar({ lfp_battery: (e.target as HTMLInputElement).checked })}
                  />
                  <span>LFP Battery Chemistry</span>
                </label>
              </div>
            </div>
          )}
        </section>

        {/* Tesla API Tokens (Cloak AES.GCM.V1 Vault compatible) */}
        <section class="tm-card p-5 space-y-3">
          <h2 class="text-base font-semibold border-b pb-2" style={{ borderColor: 'var(--tm-border)', color: 'var(--tm-text-strong)' }}>
            Tesla Account Tokens (AES.GCM.V1)
          </h2>
          <div class="text-xs flex flex-wrap gap-3" style={{ color: 'var(--tm-text-muted)' }}>
            <span>
              Status:{' '}
              <strong style={{ color: bootstrap.token_status.has_tokens ? 'var(--tm-green)' : 'var(--tm-red)' }}>
                {bootstrap.token_status.has_tokens ? 'Signed in' : 'No tokens'}
              </strong>
            </span>
            <span>
              Vault Key:{' '}
              <strong style={{ color: bootstrap.token_status.encryption_configured ? 'var(--tm-green)' : 'var(--tm-orange)' }}>
                {bootstrap.token_status.encryption_configured ? 'Configured' : 'ENCRYPTION_KEY unset'}
              </strong>
            </span>
            {bootstrap.token_status.access_expires_unix && (
              <span>
                Expires: {new Date(bootstrap.token_status.access_expires_unix * 1000).toLocaleString()}
              </span>
            )}
          </div>

          <form class="space-y-2 text-xs" onSubmit={submitTokens}>
            <input
              type="password"
              required
              class="tm-input w-full font-mono"
              placeholder="Tesla OAuth Access Token"
              value={accessToken}
              onInput={(e) => setAccessToken((e.target as HTMLInputElement).value)}
            />
            <input
              type="password"
              required
              class="tm-input w-full font-mono"
              placeholder="Tesla OAuth Refresh Token"
              value={refreshToken}
              onInput={(e) => setRefreshToken((e.target as HTMLInputElement).value)}
            />
            <div class="flex flex-wrap gap-2 pt-1">
              <button type="submit" disabled={busy} class="tm-btn tm-btn-primary text-xs">
                Save Tokens
              </button>
              <button
                type="button"
                disabled={busy || !bootstrap.token_status.has_tokens}
                class="tm-btn text-xs"
                onClick={async () => {
                  setBusy(true);
                  try {
                    await api.refreshTokens();
                    await onUpdated();
                    setMsg('Access token refreshed.');
                  } catch (e: any) {
                    setMsg(e?.message || String(e));
                  } finally {
                    setBusy(false);
                  }
                }}
              >
                Refresh Token Now
              </button>
              <button
                type="button"
                disabled={busy || !bootstrap.token_status.has_tokens}
                class="tm-btn tm-btn-danger text-xs"
                onClick={async () => {
                  if (!confirm('Sign out and clear stored Tesla tokens?')) return;
                  setBusy(true);
                  try {
                    await api.clearTokens();
                    await onUpdated();
                    setMsg('Tokens cleared.');
                  } finally {
                    setBusy(false);
                  }
                }}
              >
                Sign Out
              </button>
            </div>
          </form>
        </section>

        {/* TeslaFi / CSV Import */}
        <section class="tm-card p-5 space-y-3">
          <h2 class="text-base font-semibold border-b pb-2" style={{ borderColor: 'var(--tm-border)', color: 'var(--tm-text-strong)' }}>
            TeslaFi CSV Import
          </h2>
          {!imp ? (
            <div class="text-xs" style={{ color: 'var(--tm-text-muted)' }}>Checking import directory…</div>
          ) : (
            <div class="space-y-2 text-xs">
              <div>
                Directory: <code class="font-mono">{imp.import_dir || 'Disabled (set IMPORT_DIR)'}</code>
              </div>
              <div style={{ color: 'var(--tm-text-muted)' }}>
                Status: {imp.status || 'idle'} · Available: {imp.available_files ?? 0} · Completed:{' '}
                {imp.completed_files ?? 0} · Pending: {imp.pending_files ?? 0}
              </div>
              {imp.message && <div style={{ color: 'var(--tm-text-muted)' }}>{imp.message}</div>}
              <button
                type="button"
                disabled={busy || !imp.enabled || imp.running}
                class="tm-btn text-xs"
                onClick={async () => {
                  setBusy(true);
                  try {
                    const next = await triggerImport();
                    setImp(next);
                  } catch (e: any) {
                    setMsg(e?.message || String(e));
                  } finally {
                    setBusy(false);
                  }
                }}
              >
                {imp.running ? 'Importing…' : 'Run CSV Import'}
              </button>
            </div>
          )}
        </section>
      </div>
    </div>
  );
}
