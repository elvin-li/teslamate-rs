import { useEffect, useState } from 'preact/hooks';
import {
  api,
  BootstrapData,
  CarSettings,
  cloudBackupApi,
  CloudBackupProgress,
  CloudProvider,
  CloudSnapshotManifest,
  fetchImportStatus,
  GlobalSettings,
  grafanaApi,
  GrafanaDashboardListItem,
  ImportStatusResponse,
  MaskedCloudBackupConfig,
  triggerImport,
} from '../lib/api';
import { DataManagementView } from './DataManagementView';
import { Lang, t, translateDashboardTitle } from '../lib/i18n';

interface Props {
  bootstrap: BootstrapData;
  selectedCarId: number;
  styleTheme: string;
  lang: Lang;
  onChangeLang: (lang: Lang) => Promise<void>;
  onChangeStyleTheme: (style: string) => void;
  onSelectCarId: (carId: number) => void;
  onNavigateHome: () => void;
  onUpdated: () => Promise<void>;
}

type SettingsTab = 'general' | 'account' | 'advanced';

function fmtBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

export function SettingsView({
  bootstrap,
  selectedCarId,
  styleTheme,
  lang,
  onChangeLang,
  onChangeStyleTheme,
  onSelectCarId,
  onNavigateHome,
  onUpdated,
}: Props) {
  const [tab, setTab] = useState<SettingsTab>('general');
  const [gs, setGs] = useState<GlobalSettings>(bootstrap.settings);
  const currentCar = bootstrap.cars.find((c) => c.car.id === selectedCarId) || bootstrap.cars[0];
  const [cs, setCs] = useState<CarSettings | null>(currentCar?.settings || null);

  // Account & Import
  const [accessToken, setAccessToken] = useState('');
  const [refreshToken, setRefreshToken] = useState('');
  const [imp, setImp] = useState<ImportStatusResponse | null>(null);

  // Advanced: Grafana Engine
  const [gfList, setGfList] = useState<GrafanaDashboardListItem[]>([]);
  const [customJson, setCustomJson] = useState('');

  // Advanced: Incremental Cloud Backup
  const [cloudCfg, setCloudCfg] = useState<MaskedCloudBackupConfig | null>(null);
  const [cloudForm, setCloudForm] = useState<Record<string, any>>({});
  const [cloudProg, setCloudProg] = useState<CloudBackupProgress | null>(null);
  const [cloudSnaps, setCloudSnaps] = useState<CloudSnapshotManifest[]>([]);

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

  async function refreshAdvanced() {
    const [gl, cc, csStatus] = await Promise.all([
      grafanaApi.list().catch(() => []),
      cloudBackupApi.getConfig().catch(() => null),
      cloudBackupApi.status().catch(() => null),
    ]);
    setGfList(gl);
    if (cc) {
      setCloudCfg(cc);
      setCloudForm({
        provider: cc.provider,
        enabled: cc.enabled,
        encrypt: cc.encrypt,
        prefix: cc.prefix,
        gcs_bucket: cc.gcs_bucket,
        gcs_service_account_json: '',
        gdrive_client_id: cc.gdrive_client_id,
        gdrive_client_secret: '',
        gdrive_refresh_token: '',
        gdrive_folder_id: cc.gdrive_folder_id,
        s3_endpoint: cc.s3_endpoint,
        s3_region: cc.s3_region,
        s3_bucket: cc.s3_bucket,
        s3_access_key_id: cc.s3_access_key_id,
        s3_secret_access_key: '',
        s3_force_path_style: cc.s3_force_path_style,
        webdav_url: cc.webdav_url,
        webdav_username: cc.webdav_username,
        webdav_password: '',
      });
    }
    if (csStatus) setCloudProg(csStatus);
    cloudBackupApi.snapshots().then(setCloudSnaps).catch(() => {});
  }

  useEffect(() => {
    if (tab === 'advanced') {
      refreshAdvanced();
    }
  }, [tab]);

  useEffect(() => {
    if (!cloudProg?.running) return;
    const t = window.setInterval(() => {
      cloudBackupApi
        .status()
        .then((st) => {
          setCloudProg(st);
          if (!st.running) {
            cloudBackupApi.snapshots().then(setCloudSnaps).catch(() => {});
          }
        })
        .catch(() => {});
    }, 1500);
    return () => clearInterval(t);
  }, [cloudProg?.running]);

  async function saveGlobal(patch: Partial<GlobalSettings>) {
    const next = { ...gs, ...patch };
    setGs(next);
    setMsg(null);
    try {
      await api.updateSettings(patch);
      await onUpdated();
      setMsg('Settings updated.');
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
      setMsg('Vehicle settings updated.');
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
      setMsg('Tesla API tokens encrypted & stored.');
    } catch (er: any) {
      setMsg(er?.message || String(er));
    } finally {
      setBusy(false);
    }
  }

  async function saveCloudConfig(e: Event) {
    e.preventDefault();
    setBusy(true);
    setMsg(null);
    try {
      const updated = await cloudBackupApi.putConfig(cloudForm);
      setCloudCfg(updated);
      setCloudForm((f) => ({
        ...f,
        gcs_service_account_json: '',
        gdrive_client_secret: '',
        gdrive_refresh_token: '',
        s3_secret_access_key: '',
        webdav_password: '',
      }));
      setMsg('Cloud backup configuration encrypted & saved.');
    } catch (er: any) {
      setMsg(er?.message || String(er));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div>
      <nav class="breadcrumb" aria-label="breadcrumbs">
        <ul>
          <li><a onClick={onNavigateHome}>{t(lang, 'nav.home')}</a></li>
          <li class="is-active"><a aria-current="page">{t(lang, 'nav.settings')}</a></li>
        </ul>
      </nav>

      <div class="tabs is-boxed mb-4" role="tablist">
        <ul>
          <li class={tab === 'general' ? 'is-active' : ''}>
            <a role="tab" aria-selected={tab === 'general'} onClick={() => setTab('general')}>
              {t(lang, 'set.tab_general')}
            </a>
          </li>
          <li class={tab === 'account' ? 'is-active' : ''}>
            <a role="tab" aria-selected={tab === 'account'} onClick={() => setTab('account')}>
              {t(lang, 'set.tab_auth')}
            </a>
          </li>
          <li class={tab === 'advanced' ? 'is-active' : ''}>
            <a role="tab" aria-selected={tab === 'advanced'} onClick={() => setTab('advanced')}>
              {t(lang, 'set.tab_advanced')}
            </a>
          </li>
        </ul>
      </div>

      {msg && (
        <div class="notification is-info is-light is-size-7 py-2">
          <button type="button" class="delete" onClick={() => setMsg(null)} />
          {msg}
        </div>
      )}

      {tab === 'general' && (
        <div>
          {bootstrap.cars.length > 1 && (
            <div class="tabs is-centered is-boxed">
              <ul>
                {[...bootstrap.cars]
                  .sort((a, b) => Number(b.settings.enabled) - Number(a.settings.enabled) || a.car.id - b.car.id)
                  .map((c) => (
                    <li key={c.car.id} class={c.car.id === selectedCarId ? 'is-active' : ''}>
                      <a onClick={() => onSelectCarId(c.car.id)}>
                        {c.car.name || c.car.vin}
                        {!c.settings.enabled && (
                          <span class="is-size-7 has-text-grey ml-1">({t(lang, 'common.disabled')})</span>
                        )}
                      </a>
                    </li>
                  ))}
              </ul>
            </div>
          )}

          {cs && (
            <div class="box">
              <h2 class="title is-5 mb-3">{t(lang, 'set.col_sleep')}</h2>
              <div class="field is-horizontal center-vertically">
                <div class="field-label is-normal is-paddingless">
                  <label class="label">{t(lang, 'set.enabled')}</label>
                </div>
                <div class="field-body">
                  <div class="field">
                    <input
                      id="car-enabled"
                      type="checkbox"
                      class="switch is-rounded is-success"
                      checked={cs.enabled}
                      onChange={(e) => saveCar({ enabled: (e.target as HTMLInputElement).checked })}
                    />
                    <label for="car-enabled" />
                  </div>
                </div>
              </div>

              {!cs.use_streaming_api && (
                <>
                  <div class="field is-horizontal center-vertically">
                    <div class="field-label is-normal">
                      <label class="label">{t(lang, 'set.sleep_try')}</label>
                    </div>
                    <div class="field-body">
                      <div class="field">
                        <div class="select is-fullwidth">
                          <select
                            value={cs.suspend_min}
                            onChange={(e) => saveCar({ suspend_min: Number((e.target as HTMLSelectElement).value) })}
                          >
                            {[12, 15, 18, 21, 24, 27, 30, 35, 40, 45, 50, 60, 75, 90].map((m) => (
                              <option key={m} value={m}>{m} min</option>
                            ))}
                          </select>
                        </div>
                      </div>
                    </div>
                  </div>

                  <div class="field is-horizontal center-vertically">
                    <div class="field-label is-normal">
                      <label class="label">{t(lang, 'set.sleep_idle')}</label>
                    </div>
                    <div class="field-body">
                      <div class="field">
                        <div class="select is-fullwidth">
                          <select
                            value={cs.suspend_after_idle_min}
                            onChange={(e) =>
                              saveCar({ suspend_after_idle_min: Number((e.target as HTMLSelectElement).value) })
                            }
                          >
                            {[3, 5, 10, 15, 20, 25, 30, 45, 60].map((m) => (
                              <option key={m} value={m}>{m} min</option>
                            ))}
                          </select>
                        </div>
                      </div>
                    </div>
                  </div>
                </>
              )}

              <div class="field is-horizontal">
                <div class="field-label is-normal is-paddingless">
                  <label class="label">{t(lang, 'set.req')}</label>
                </div>
                <div class="field-body">
                  <div class="field">
                    <label class="checkbox mr-4">
                      <input
                        type="checkbox"
                        class="mr-1"
                        checked={cs.req_not_unlocked}
                        onChange={(e) => saveCar({ req_not_unlocked: (e.target as HTMLInputElement).checked })}
                      />
                      {t(lang, 'set.req_locked')}
                    </label>
                    <label class="checkbox mr-4">
                      <input
                        type="checkbox"
                        class="mr-1"
                        checked={cs.free_supercharging}
                        onChange={(e) => saveCar({ free_supercharging: (e.target as HTMLInputElement).checked })}
                      />
                      {t(lang, 'set.req_free_suc')}
                    </label>
                    <label class="checkbox mr-4">
                      <input
                        type="checkbox"
                        class="mr-1"
                        checked={cs.use_streaming_api}
                        onChange={(e) => saveCar({ use_streaming_api: (e.target as HTMLInputElement).checked })}
                      />
                      {t(lang, 'set.req_stream')}
                    </label>
                    <label class="checkbox">
                      <input
                        type="checkbox"
                        class="mr-1"
                        checked={cs.lfp_battery}
                        onChange={(e) => saveCar({ lfp_battery: (e.target as HTMLInputElement).checked })}
                      />
                      {t(lang, 'set.req_lfp')}
                    </label>
                  </div>
                </div>
              </div>

              <div class="field is-horizontal center-vertically">
                <div class="field-label is-normal">
                  <label class="label">{t(lang, 'set.usable_kwh')}</label>
                </div>
                <div class="field-body">
                  <div class="field">
                    <input
                      type="number"
                      step="0.1"
                      class="input"
                      value={cs.usable_kwh_new ?? ''}
                      placeholder={t(lang, 'set.auto_est')}
                      onBlur={(e) => {
                        const raw = (e.target as HTMLInputElement).value.trim();
                        saveCar({ usable_kwh_new: raw === '' ? null : Number(raw) });
                      }}
                    />
                  </div>
                </div>
              </div>
            </div>
          )}

          <div class="box">
            <h2 class="title is-5 mb-3">{t(lang, 'set.general')}</h2>

            <div class="field is-horizontal center-vertically">
              <div class="field-label is-normal">
                <label class="label">{t(lang, 'set.lang_theme')}</label>
              </div>
              <div class="field-body">
                <div class="field is-grouped is-grouped-multiline">
                  <div class="control">
                    <div class="select">
                      <select
                        aria-label={t(lang, 'set.lang_label')}
                        value={lang}
                        onChange={(e) => onChangeLang((e.target as HTMLSelectElement).value as Lang)}
                      >
                        <option value="en">Language: English</option>
                        <option value="zh">语言：简体中文</option>
                      </select>
                    </div>
                  </div>
                  <div class="control">
                    <div class="select">
                      <select
                        value={gs.theme_mode}
                        onChange={(e) => saveGlobal({ theme_mode: (e.target as HTMLSelectElement).value })}
                      >
                        <option value="system">{t(lang, 'set.theme_sys')}</option>
                        <option value="dark">{t(lang, 'set.theme_dark')}</option>
                        <option value="light">{t(lang, 'set.theme_light')}</option>
                      </select>
                    </div>
                  </div>
                  <div class="control">
                    <div class="select">
                      <select
                        value={styleTheme}
                        onChange={(e) => onChangeStyleTheme((e.target as HTMLSelectElement).value)}
                      >
                        <option value="default">{t(lang, 'set.style_default')}</option>
                        <option value="midnight">{t(lang, 'set.style_midnight')}</option>
                        <option value="nord">{t(lang, 'set.style_nord')}</option>
                        <option value="amber">{t(lang, 'set.style_amber')}</option>
                      </select>
                    </div>
                  </div>
                </div>
              </div>
            </div>

            <div class="field is-horizontal center-vertically">
              <div class="field-label is-normal">
                <label class="label">{t(lang, 'set.pref_range')}</label>
              </div>
              <div class="field-body">
                <div class="select">
                  <select
                    value={gs.preferred_range}
                    onChange={(e) =>
                      saveGlobal({ preferred_range: (e.target as HTMLSelectElement).value as 'ideal' | 'rated' })
                    }
                  >
                    <option value="ideal">{t(lang, 'set.range_ideal')}</option>
                    <option value="rated">{t(lang, 'set.range_rated')}</option>
                  </select>
                </div>
              </div>
            </div>

            <div class="field is-horizontal center-vertically">
              <div class="field-label is-normal">
                <label class="label">{t(lang, 'set.units')}</label>
              </div>
              <div class="field-body">
                <div class="field is-grouped is-grouped-multiline">
                  <div class="control">
                    <div class="select">
                      <select
                        value={gs.unit_of_length}
                        onChange={(e) =>
                          saveGlobal({ unit_of_length: (e.target as HTMLSelectElement).value as 'km' | 'mi' })
                        }
                      >
                        <option value="km">km</option>
                        <option value="mi">mi</option>
                      </select>
                    </div>
                  </div>
                  <div class="control">
                    <div class="select">
                      <select
                        value={gs.unit_of_temperature}
                        onChange={(e) =>
                          saveGlobal({ unit_of_temperature: (e.target as HTMLSelectElement).value as 'C' | 'F' })
                        }
                      >
                        <option value="C">°C</option>
                        <option value="F">°F</option>
                      </select>
                    </div>
                  </div>
                  <div class="control">
                    <div class="select">
                      <select
                        value={gs.unit_of_pressure}
                        onChange={(e) =>
                          saveGlobal({ unit_of_pressure: (e.target as HTMLSelectElement).value as 'bar' | 'psi' })
                        }
                      >
                        <option value="bar">bar</option>
                        <option value="psi">psi</option>
                      </select>
                    </div>
                  </div>
                </div>
              </div>
            </div>

            <div class="field is-horizontal center-vertically">
              <div class="field-label is-normal">
                <label class="label">Base URL</label>
              </div>
              <div class="field-body">
                <input
                  type="url"
                  class="input"
                  value={gs.base_url || ''}
                  placeholder="https://teslamate.example.com"
                  onBlur={(e) => {
                    const val = (e.target as HTMLInputElement).value.trim() || null;
                    if (val !== gs.base_url) saveGlobal({ base_url: val });
                  }}
                />
              </div>
            </div>
          </div>
        </div>
      )}

      {tab === 'account' && (
        <div class="columns">
          <div class="column is-6">
            <div class="box">
              <h2 class="title is-5 mb-2">Tesla Account Tokens (Cloak AES.GCM.V1)</h2>
              <p class="is-size-7 mb-3">
                Status:{' '}
                <strong class={bootstrap.token_status.has_tokens ? 'has-text-success' : 'has-text-danger'}>
                  {bootstrap.token_status.has_tokens ? 'Signed in' : 'No tokens'}
                </strong>{' '}
                · Vault:{' '}
                <strong class={bootstrap.token_status.encryption_configured ? 'has-text-success' : 'has-text-warning'}>
                  {bootstrap.token_status.encryption_configured ? 'Encrypted' : 'ENCRYPTION_KEY unset'}
                </strong>
              </p>

              <form onSubmit={submitTokens}>
                <div class="field">
                  <input
                    type="password"
                    required
                    class="input is-small is-tabular"
                    placeholder="Tesla OAuth Access Token"
                    value={accessToken}
                    onInput={(e) => setAccessToken((e.target as HTMLInputElement).value)}
                  />
                </div>
                <div class="field">
                  <input
                    type="password"
                    required
                    class="input is-small is-tabular"
                    placeholder="Tesla OAuth Refresh Token"
                    value={refreshToken}
                    onInput={(e) => setRefreshToken((e.target as HTMLInputElement).value)}
                  />
                </div>
                <div class="buttons">
                  <button type="submit" disabled={busy} class="button is-small is-link">
                    Save Tokens
                  </button>
                  <button
                    type="button"
                    disabled={busy || !bootstrap.token_status.has_tokens}
                    class="button is-small"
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
                    Refresh Now
                  </button>
                  <button
                    type="button"
                    disabled={busy || !bootstrap.token_status.has_tokens}
                    class="button is-small is-danger is-light"
                    onClick={async () => {
                      if (!confirm('Sign out and clear stored tokens?')) return;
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
            </div>
          </div>

          <div class="column is-6">
            <div class="box">
              <h2 class="title is-5 mb-2">TeslaFi CSV Import</h2>
              {!imp ? (
                <p class="is-size-7 has-text-grey">Checking import directory…</p>
              ) : (
                <div>
                  <p class="is-size-7 mb-2">
                    Directory: <code>{imp.import_dir || 'Disabled (set IMPORT_DIR)'}</code>
                  </p>
                  <p class="is-size-7 has-text-grey mb-3">
                    Status: {imp.status || 'idle'} · Available: {imp.available_files ?? 0} · Completed:{' '}
                    {imp.completed_files ?? 0} · Pending: {imp.pending_files ?? 0}
                  </p>
                  <button
                    type="button"
                    disabled={busy || !imp.enabled || imp.running}
                    class="button is-small is-link"
                    onClick={async () => {
                      setBusy(true);
                      try {
                        setImp(await triggerImport());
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
            </div>
          </div>
        </div>
      )}

      {tab === 'advanced' && (
        <div>
          {/* 1. Incremental Cloud Backup (GCS / Google Drive / S3 / WebDAV) */}
          <div class="box">
            <div class="is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center mb-3" style={{ gap: '0.5rem' }}>
              <div>
                <h2 class="title is-5 mb-1">{t(lang, 'cloud.title')}</h2>
                <p class="is-size-7 has-text-grey">
                  {t(lang, 'cloud.desc')}
                </p>
              </div>
              <div class="buttons mb-0">
                <button
                  type="button"
                  disabled={busy}
                  class="button is-small mb-0"
                  onClick={async () => {
                    setBusy(true);
                    try {
                      const res = await cloudBackupApi.test();
                      setMsg(res.message);
                    } catch (e: any) {
                      setMsg(e?.message || String(e));
                    } finally {
                      setBusy(false);
                    }
                  }}
                >
                  {t(lang, 'cloud.test')}
                </button>
                <button
                  type="button"
                  disabled={busy || cloudProg?.running}
                  class={`button is-small is-success mb-0 ${cloudProg?.running ? 'is-loading' : ''}`}
                  onClick={async () => {
                    setBusy(true);
                    try {
                      const st = await cloudBackupApi.run();
                      setCloudProg(st);
                    } catch (e: any) {
                      setMsg(e?.message || String(e));
                    } finally {
                      setBusy(false);
                    }
                  }}
                >
                  {t(lang, 'cloud.run_now')}
                </button>
              </div>
            </div>

            {cloudProg && (cloudProg.running || cloudProg.message) && (
              <div class="notification is-light is-size-7 py-2">
                <div>
                  <strong>{cloudProg.phase || 'idle'}</strong>: {cloudProg.message || ''}
                </div>
                {cloudProg.chunks_total > 0 && (
                  <div class="mt-1 is-tabular">
                    Chunks: {cloudProg.chunks_total} ({cloudProg.chunks_reused} reused, {cloudProg.chunks_uploaded} uploaded) · Dedup:{' '}
                    <strong>{cloudProg.dedup_pct.toFixed(1)}%</strong> · Uploaded delta: {fmtBytes(cloudProg.bytes_uploaded)}
                  </div>
                )}
              </div>
            )}

            {cloudCfg && (
              <form onSubmit={saveCloudConfig} class="mb-4">
                <div class="columns is-multiline">
                  <div class="column is-4">
                    <label class="label is-small">{t(lang, 'cloud.provider')}</label>
                    <div class="select is-small is-fullwidth">
                      <select
                        value={cloudForm.provider}
                        onChange={(e) =>
                          setCloudForm({ ...cloudForm, provider: (e.target as HTMLSelectElement).value as CloudProvider })
                        }
                      >
                        <option value="gcs">Google Cloud Storage (GCS)</option>
                        <option value="gdrive">Google Drive (OAuth2)</option>
                        <option value="s3">S3 Compatible (AWS / R2 / OSS / MinIO)</option>
                        <option value="webdav">WebDAV (Nextcloud / Alist / NAS)</option>
                      </select>
                    </div>
                  </div>
                  <div class="column is-4">
                    <label class="label is-small">{t(lang, 'cloud.prefix')}</label>
                    <input
                      type="text"
                      class="input is-small"
                      value={cloudForm.prefix || ''}
                      onInput={(e) => setCloudForm({ ...cloudForm, prefix: (e.target as HTMLInputElement).value })}
                    />
                  </div>
                  <div class="column is-4 is-flex is-align-items-flex-end">
                    <label class="checkbox is-size-7">
                      <input
                        type="checkbox"
                        class="mr-1"
                        checked={!!cloudForm.encrypt}
                        onChange={(e) => setCloudForm({ ...cloudForm, encrypt: (e.target as HTMLInputElement).checked })}
                      />
                      {t(lang, 'cloud.encrypt')}
                    </label>
                  </div>

                  {cloudForm.provider === 'gcs' && (
                    <>
                      <div class="column is-4">
                        <label class="label is-small">GCS Bucket</label>
                        <input
                          type="text"
                          class="input is-small"
                          value={cloudForm.gcs_bucket || ''}
                          onInput={(e) => setCloudForm({ ...cloudForm, gcs_bucket: (e.target as HTMLInputElement).value })}
                        />
                      </div>
                      <div class="column is-8">
                        <label class="label is-small">
                          Service Account JSON{' '}
                          {cloudCfg.has_gcs_service_account_json && <span class="tag is-success is-light">Saved</span>}
                        </label>
                        <textarea
                          rows={2}
                          class="textarea is-small is-tabular"
                          placeholder={
                            cloudCfg.has_gcs_service_account_json
                              ? 'Leave blank to keep existing Service Account JSON'
                              : '{"type":"service_account","client_email":...}'
                          }
                          value={cloudForm.gcs_service_account_json || ''}
                          onInput={(e) =>
                            setCloudForm({ ...cloudForm, gcs_service_account_json: (e.target as HTMLTextAreaElement).value })
                          }
                        />
                      </div>
                    </>
                  )}

                  {cloudForm.provider === 'gdrive' && (
                    <>
                      <div class="column is-3">
                        <label class="label is-small">OAuth Client ID</label>
                        <input
                          type="text"
                          class="input is-small"
                          value={cloudForm.gdrive_client_id || ''}
                          onInput={(e) =>
                            setCloudForm({ ...cloudForm, gdrive_client_id: (e.target as HTMLInputElement).value })
                          }
                        />
                      </div>
                      <div class="column is-3">
                        <label class="label is-small">
                          Client Secret {cloudCfg.has_gdrive_client_secret && <span class="tag is-success is-light">Saved</span>}
                        </label>
                        <input
                          type="password"
                          class="input is-small"
                          placeholder={cloudCfg.has_gdrive_client_secret ? '•••• (kept)' : ''}
                          value={cloudForm.gdrive_client_secret || ''}
                          onInput={(e) =>
                            setCloudForm({ ...cloudForm, gdrive_client_secret: (e.target as HTMLInputElement).value })
                          }
                        />
                      </div>
                      <div class="column is-3">
                        <label class="label is-small">
                          Refresh Token {cloudCfg.has_gdrive_refresh_token && <span class="tag is-success is-light">Saved</span>}
                        </label>
                        <input
                          type="password"
                          class="input is-small"
                          placeholder={cloudCfg.has_gdrive_refresh_token ? '•••• (kept)' : ''}
                          value={cloudForm.gdrive_refresh_token || ''}
                          onInput={(e) =>
                            setCloudForm({ ...cloudForm, gdrive_refresh_token: (e.target as HTMLInputElement).value })
                          }
                        />
                      </div>
                      <div class="column is-3">
                        <label class="label is-small">Folder ID (optional)</label>
                        <input
                          type="text"
                          class="input is-small"
                          placeholder="root"
                          value={cloudForm.gdrive_folder_id || ''}
                          onInput={(e) =>
                            setCloudForm({ ...cloudForm, gdrive_folder_id: (e.target as HTMLInputElement).value })
                          }
                        />
                      </div>
                    </>
                  )}

                  {cloudForm.provider === 's3' && (
                    <>
                      <div class="column is-4">
                        <label class="label is-small">Endpoint URL</label>
                        <input
                          type="url"
                          class="input is-small"
                          placeholder="https://<account>.r2.cloudflarestorage.com"
                          value={cloudForm.s3_endpoint || ''}
                          onInput={(e) => setCloudForm({ ...cloudForm, s3_endpoint: (e.target as HTMLInputElement).value })}
                        />
                      </div>
                      <div class="column is-2">
                        <label class="label is-small">Region</label>
                        <input
                          type="text"
                          class="input is-small"
                          value={cloudForm.s3_region || 'auto'}
                          onInput={(e) => setCloudForm({ ...cloudForm, s3_region: (e.target as HTMLInputElement).value })}
                        />
                      </div>
                      <div class="column is-2">
                        <label class="label is-small">Bucket</label>
                        <input
                          type="text"
                          class="input is-small"
                          value={cloudForm.s3_bucket || ''}
                          onInput={(e) => setCloudForm({ ...cloudForm, s3_bucket: (e.target as HTMLInputElement).value })}
                        />
                      </div>
                      <div class="column is-2">
                        <label class="label is-small">Access Key</label>
                        <input
                          type="text"
                          class="input is-small"
                          value={cloudForm.s3_access_key_id || ''}
                          onInput={(e) =>
                            setCloudForm({ ...cloudForm, s3_access_key_id: (e.target as HTMLInputElement).value })
                          }
                        />
                      </div>
                      <div class="column is-2">
                        <label class="label is-small">
                          Secret {cloudCfg.has_s3_secret_access_key && <span class="tag is-success is-light">Saved</span>}
                        </label>
                        <input
                          type="password"
                          class="input is-small"
                          placeholder={cloudCfg.has_s3_secret_access_key ? '•••• (kept)' : ''}
                          value={cloudForm.s3_secret_access_key || ''}
                          onInput={(e) =>
                            setCloudForm({ ...cloudForm, s3_secret_access_key: (e.target as HTMLInputElement).value })
                          }
                        />
                      </div>
                    </>
                  )}

                  {cloudForm.provider === 'webdav' && (
                    <>
                      <div class="column is-6">
                        <label class="label is-small">WebDAV URL</label>
                        <input
                          type="url"
                          class="input is-small"
                          placeholder="https://nas.example.com/remote.php/dav/files/user/teslamate"
                          value={cloudForm.webdav_url || ''}
                          onInput={(e) => setCloudForm({ ...cloudForm, webdav_url: (e.target as HTMLInputElement).value })}
                        />
                      </div>
                      <div class="column is-3">
                        <label class="label is-small">Username</label>
                        <input
                          type="text"
                          class="input is-small"
                          value={cloudForm.webdav_username || ''}
                          onInput={(e) =>
                            setCloudForm({ ...cloudForm, webdav_username: (e.target as HTMLInputElement).value })
                          }
                        />
                      </div>
                      <div class="column is-3">
                        <label class="label is-small">
                          Password {cloudCfg.has_webdav_password && <span class="tag is-success is-light">Saved</span>}
                        </label>
                        <input
                          type="password"
                          class="input is-small"
                          placeholder={cloudCfg.has_webdav_password ? '•••• (kept)' : ''}
                          value={cloudForm.webdav_password || ''}
                          onInput={(e) =>
                            setCloudForm({ ...cloudForm, webdav_password: (e.target as HTMLInputElement).value })
                          }
                        />
                      </div>
                    </>
                  )}
                </div>

                <div class="buttons">
                  <button type="submit" disabled={busy} class="button is-small is-link">
                    Save Cloud Config
                  </button>
                  <button
                    type="button"
                    disabled={busy}
                    class="button is-small is-warning is-light"
                    onClick={async () => {
                      setBusy(true);
                      try {
                        const res = await cloudBackupApi.prune();
                        setMsg(`GC complete: pruned ${res.deleted_chunks} unreferenced chunks (${res.kept_chunks} active kept).`);
                      } catch (e: any) {
                        setMsg(e?.message || String(e));
                      } finally {
                        setBusy(false);
                      }
                    }}
                  >
                    Prune Orphan Chunks
                  </button>
                </div>
              </form>
            )}

            <div class="gf-table-wrap" tabIndex={0}>
              <table class="table is-striped is-hoverable is-fullwidth is-narrow is-size-7 tm-resp-table">
                <thead>
                  <tr>
                    <th>{t(lang, 'cloud.th_id')}</th>
                    <th>{t(lang, 'cloud.th_created')}</th>
                    <th>{t(lang, 'cloud.th_raw')}</th>
                    <th>{t(lang, 'cloud.th_delta')}</th>
                    <th>{t(lang, 'cloud.th_dedup')}</th>
                    <th class="has-text-right">{t(lang, 'cloud.th_actions')}</th>
                  </tr>
                </thead>
                <tbody>
                  {cloudSnaps.length === 0 && (
                    <tr>
                      <td colSpan={6} class="has-text-centered has-text-grey py-3">
                        {t(lang, 'cloud.empty')}
                      </td>
                    </tr>
                  )}
                  {cloudSnaps.map((s) => (
                    <tr key={s.id}>
                      <td data-label="ID" class="is-tabular">{s.id}</td>
                      <td data-label="Created" class="is-tabular">{s.created_at.slice(0, 19).replace('T', ' ')}</td>
                      <td data-label="Raw" class="is-tabular">{fmtBytes(s.total_raw_bytes)}</td>
                      <td data-label="Uploaded" class="is-tabular">{fmtBytes(s.uploaded_bytes)}</td>
                      <td data-label="Dedup" class="is-tabular">
                        <span class="tag is-success is-light">{s.dedup_pct.toFixed(1)}%</span>
                      </td>
                      <td data-label="Actions" class="has-text-right" style={{ whiteSpace: 'nowrap' }}>
                        <button
                          type="button"
                          disabled={busy}
                          class="button is-small is-light mr-1"
                          onClick={async () => {
                            setBusy(true);
                            try {
                              const res = await cloudBackupApi.verify(s.id);
                              setMsg(`Verified ${res.id}: ${res.chunks_verified} chunks (${fmtBytes(res.total_raw_bytes)}) OK.`);
                            } catch (e: any) {
                              setMsg(e?.message || String(e));
                            } finally {
                              setBusy(false);
                            }
                          }}
                        >
                          Verify
                        </button>
                        <a href={cloudBackupApi.downloadUrl(s.id)} class="button is-small is-link is-light mr-1">
                          Download .sql.gz
                        </a>
                        <button
                          type="button"
                          disabled={busy}
                          class="button is-small is-danger is-light"
                          onClick={async () => {
                            if (!confirm(`Delete cloud snapshot ${s.id}? (Run Prune afterwards to reclaim chunk storage.)`)) return;
                            setBusy(true);
                            try {
                              await cloudBackupApi.deleteSnapshot(s.id);
                              await refreshAdvanced();
                            } finally {
                              setBusy(false);
                            }
                          }}
                        >
                          Delete
                        </button>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </div>

          {/* 2. Generic Grafana Dashboard Engine Manager */}
          <div class="box">
            <div class="is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center mb-3" style={{ gap: '0.5rem' }}>
              <div>
                <h2 class="title is-5 mb-1">{t(lang, 'gf.engine_title')}</h2>
                <p class="is-size-7 has-text-grey">
                  {t(lang, 'gf.engine_sub', { n: gfList.length })}
                </p>
              </div>
              <button
                type="button"
                disabled={busy}
                class="button is-small is-link"
                onClick={async () => {
                  setBusy(true);
                  try {
                    const res = await grafanaApi.syncUpstream();
                    await refreshAdvanced();
                    await onUpdated();
                    setMsg(`Synced ${res.synced} official Grafana JSON dashboards from GitHub.`);
                  } catch (e: any) {
                    setMsg(e?.message || String(e));
                  } finally {
                    setBusy(false);
                  }
                }}
              >
                {t(lang, 'gf.sync_btn')}
              </button>
            </div>

            <div class="field has-addons mb-3">
              <div class="control is-expanded">
                <input
                  type="text"
                  class="input is-small is-tabular"
                  placeholder={t(lang, 'gf.import_ph')}
                  value={customJson}
                  onInput={(e) => setCustomJson((e.target as HTMLInputElement).value)}
                />
              </div>
              <div class="control">
                <button
                  type="button"
                  disabled={busy || !customJson.trim()}
                  class="button is-small is-link"
                  onClick={async () => {
                    setBusy(true);
                    try {
                      const raw = JSON.parse(customJson);
                      const added = await grafanaApi.importJson(raw);
                      setCustomJson('');
                      await refreshAdvanced();
                      setMsg(`Imported custom Grafana dashboard "${added.title}" (${added.uid}).`);
                    } catch (e: any) {
                      setMsg(e?.message || String(e));
                    } finally {
                      setBusy(false);
                    }
                  }}
                >
                  {t(lang, 'gf.import_btn')}
                </button>
              </div>
            </div>

            <div class="tags mb-0">
              {gfList.map((d) => (
                <span key={d.uid} class={`tag ${d.source === 'builtin' ? '' : 'is-link is-light'}`}>
                  {translateDashboardTitle(lang, d.title)} ({d.panel_count})
                  {d.source !== 'builtin' && (
                    <button
                      type="button"
                      class="delete is-small"
                      onClick={async () => {
                        await grafanaApi.deleteCustom(d.uid);
                        await refreshAdvanced();
                      }}
                    />
                  )}
                </span>
              ))}
            </div>
          </div>

          {/* 3. Local Snapshots & History Merge / Cleanup */}
          <DataManagementView
            carId={selectedCarId}
            cars={bootstrap.cars}
            lang={lang}
            onCarsChanged={onUpdated}
          />
        </div>
      )}
    </div>
  );
}
