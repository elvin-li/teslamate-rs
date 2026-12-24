import { useEffect, useRef, useState } from 'preact/hooks';
import {
  accountsApi,
  api,
  BootstrapData,
  CarSettings,
  cloudBackupApi,
  CloudBackupProgress,
  CloudProvider,
  CloudSnapshotManifest,
  DEFAULT_FEATURE_PREFS,
  FeaturePrefs,
  fetchImportStatus,
  GlobalSettings,
  grafanaApi,
  GrafanaDashboardListItem,
  ImportStatusResponse,
  MaskedCloudBackupConfig,
  triggerImport,
} from '../lib/api';
import { DataManagementView } from './DataManagementView';
import { FeatureSettingsTab } from './FeatureSettingsTab';
import { THEME_SWATCHES } from '../App';
import { Lang, t, translateDashboardTitle } from '../lib/i18n';

interface Props {
  bootstrap: BootstrapData;
  selectedCarId: number;
  resolvedTheme?: 'light' | 'dark';
  styleTheme: string;
  density: 'comfortable' | 'compact' | 'large';
  navLayout: 'sidebar' | 'classic';
  defaultGcj: boolean;
  lang: Lang;
  onChangeLang: (lang: Lang) => Promise<void>;
  onChangeStyleTheme: (style: string) => void;
  onChangeDensity: (d: 'comfortable' | 'compact' | 'large') => void;
  onChangeNavLayout: (l: 'sidebar' | 'classic') => void;
  onChangeDefaultGcj: (gcj: boolean) => void;
  onSelectCarId: (carId: number) => void;
  onOpenDrive?: (carId: number, driveId: number) => void;
  onNavigateHome: () => void;
  onUpdated: () => Promise<void>;
}

type SettingsTab = 'general' | 'account' | 'features' | 'advanced';

function CollapsibleBox({
  id,
  title,
  defaultOpen = true,
  children,
}: {
  id: string;
  title: string;
  defaultOpen?: boolean;
  children: any;
}) {
  const key = `tm-settings-fold:${id}`;
  const [open, setOpen] = useState<boolean>(() => {
    try {
      const saved = localStorage.getItem(key);
      if (saved === '0') return false;
      if (saved === '1') return true;
    } catch {
      // ignore storage errors
    }
    return defaultOpen;
  });
  function toggle() {
    const next = !open;
    setOpen(next);
    try {
      localStorage.setItem(key, next ? '1' : '0');
    } catch {
      // ignore storage errors
    }
  }
  return (
    <div class="box mb-3">
      <button
        type="button"
        class="tm-collapsible-head"
        aria-expanded={open}
        onClick={toggle}
      >
        <span class="title is-5 mb-0">{title}</span>
        <span class="is-size-7 has-text-grey">{open ? '▾' : '▸'}</span>
      </button>
      {open && <div class="mt-3">{children}</div>}
    </div>
  );
}

function fmtBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

export function SettingsView({
  bootstrap,
  selectedCarId,
  resolvedTheme = 'light',
  styleTheme,
  density,
  navLayout,
  defaultGcj,
  lang,
  onChangeLang,
  onChangeStyleTheme,
  onChangeDensity,
  onChangeNavLayout,
  onChangeDefaultGcj,
  onSelectCarId,
  onOpenDrive,
  onNavigateHome,
  onUpdated,
}: Props) {
  const [tab, setTab] = useState<SettingsTab>('general');
  const [gs, setGs] = useState<GlobalSettings>(bootstrap.settings);
  const [featurePrefs, setFeaturePrefs] = useState<FeaturePrefs>(
    bootstrap.feature_prefs || DEFAULT_FEATURE_PREFS
  );
  useEffect(() => {
    if (bootstrap.feature_prefs) setFeaturePrefs(bootstrap.feature_prefs);
  }, [bootstrap.feature_prefs]);
  const currentCar = bootstrap.cars.find((c) => c.car.id === selectedCarId) || bootstrap.cars[0];
  const [cs, setCs] = useState<CarSettings | null>(currentCar?.settings || null);

  // Multi-account & Import
  const accounts = bootstrap.accounts || [];
  const [showAddAcc, setShowAddAcc] = useState(() => (bootstrap.accounts?.length ?? 0) === 0);
  const [newAccLabel, setNewAccLabel] = useState('');
  const [newAccRegion, setNewAccRegion] = useState<'auto' | 'cn' | 'global'>('auto');
  const [newAccAccess, setNewAccAccess] = useState('');
  const [newAccRefresh, setNewAccRefresh] = useState('');
  const [newAccPrimary, setNewAccPrimary] = useState(() => (bootstrap.accounts?.length ?? 0) === 0);
  const [editingAccId, setEditingAccId] = useState<number | null>(null);
  const [editAccAccess, setEditAccAccess] = useState('');
  const [editAccRefresh, setEditAccRefresh] = useState('');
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

  const aliveRef = useRef(true);
  useEffect(() => {
    aliveRef.current = true;
    return () => {
      aliveRef.current = false;
    };
  }, []);

  async function refreshAdvanced() {
    const [gl, cc, csStatus] = await Promise.all([
      grafanaApi.list().catch(() => []),
      cloudBackupApi.getConfig().catch(() => null),
      cloudBackupApi.status().catch(() => null),
    ]);
    if (!aliveRef.current) return;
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
    cloudBackupApi.snapshots().then((s) => {
      if (aliveRef.current) setCloudSnaps(s);
    }).catch(() => {});
  }

  useEffect(() => {
    if (tab === 'advanced') {
      refreshAdvanced();
    }
  }, [tab]);

  useEffect(() => {
    if (!cloudProg?.running) return;
    let alive = true;
    const t = window.setInterval(() => {
      cloudBackupApi
        .status()
        .then((st) => {
          if (!alive) return;
          setCloudProg(st);
          if (!st.running) {
            cloudBackupApi.snapshots().then((s) => {
              if (alive) setCloudSnaps(s);
            }).catch(() => {});
          }
        })
        .catch(() => {});
    }, 1500);
    return () => {
      alive = false;
      clearInterval(t);
    };
  }, [cloudProg?.running]);

  async function saveGlobal(patch: Partial<GlobalSettings>) {
    const prev = gs;
    setGs((cur) => ({ ...cur, ...patch }));
    setMsg(null);
    try {
      await api.updateSettings(patch);
      await onUpdated();
      if (aliveRef.current) setMsg('Settings updated.');
    } catch (e: any) {
      if (aliveRef.current) {
        setGs((cur) => ({ ...cur, ...prev }));
        setMsg(e?.message || String(e));
      }
    }
  }

  async function saveCar(patch: Partial<CarSettings>) {
    if (!currentCar || !cs) return;
    const targetCarId = currentCar.car.id;
    const prev = cs;
    setCs({ ...cs, ...patch });
    setMsg(null);
    try {
      await api.updateCarSettings(targetCarId, patch);
      await onUpdated();
      setMsg('Vehicle settings updated.');
    } catch (e: any) {
      setCs((cur) => (cur && cur.id === prev.id ? prev : cur));
      setMsg(e?.message || String(e));
    }
  }

  async function submitNewAccount(e: Event) {
    e.preventDefault();
    setBusy(true);
    setMsg(null);
    try {
      await accountsApi.create({
        label: newAccLabel.trim() || undefined,
        region: newAccRegion,
        access_token: newAccAccess.trim(),
        refresh_token: newAccRefresh.trim(),
        is_primary: newAccPrimary,
      });
      setNewAccLabel('');
      setNewAccRegion('auto');
      setNewAccAccess('');
      setNewAccRefresh('');
      setShowAddAcc(false);
      await onUpdated();
      setMsg(t(lang, 'acc.added'));
    } catch (er: any) {
      setMsg(er?.message || String(er));
    } finally {
      setBusy(false);
    }
  }

  async function submitEditAccountTokens(e: Event, accId: number) {
    e.preventDefault();
    setBusy(true);
    setMsg(null);
    try {
      await accountsApi.update(accId, {
        access_token: editAccAccess.trim() || undefined,
        refresh_token: editAccRefresh.trim(),
      });
      setEditingAccId(null);
      setEditAccAccess('');
      setEditAccRefresh('');
      await onUpdated();
      setMsg(t(lang, 'acc.tokens_updated'));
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
          <li class={tab === 'features' ? 'is-active' : ''}>
            <a role="tab" aria-selected={tab === 'features'} onClick={() => setTab('features')}>
              {t(lang, 'set.tab_features')}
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
            <CollapsibleBox id="gen-sleep" title={t(lang, 'set.col_sleep')}>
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
                  <div class="field is-flex is-flex-wrap-wrap" style={{ gap: '0.45rem 1rem' }}>
                    <label class="checkbox">
                      <input
                        type="checkbox"
                        checked={cs.req_not_unlocked}
                        onChange={(e) => saveCar({ req_not_unlocked: (e.target as HTMLInputElement).checked })}
                      />
                      {t(lang, 'set.req_locked')}
                    </label>
                    <label class="checkbox">
                      <input
                        type="checkbox"
                        checked={cs.free_supercharging}
                        onChange={(e) => saveCar({ free_supercharging: (e.target as HTMLInputElement).checked })}
                      />
                      {t(lang, 'set.req_free_suc')}
                    </label>
                    <label class="checkbox">
                      <input
                        type="checkbox"
                        checked={cs.use_streaming_api}
                        onChange={(e) => saveCar({ use_streaming_api: (e.target as HTMLInputElement).checked })}
                      />
                      {t(lang, 'set.req_stream')}
                    </label>
                    <label class="checkbox">
                      <input
                        type="checkbox"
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
                        const prevVal = cs.usable_kwh_new ?? null;
                        if (raw === '') {
                          if (prevVal !== null) saveCar({ usable_kwh_new: null });
                          return;
                        }
                        const parsed = Number(raw);
                        if (!Number.isFinite(parsed) || parsed <= 0 || parsed > 500) {
                          setMsg(
                            lang === 'zh'
                              ? '新车可用容量必须为大于 0 的有效数字'
                              : 'Usable battery capacity must be a positive number'
                          );
                          (e.target as HTMLInputElement).value = prevVal == null ? '' : String(prevVal);
                          return;
                        }
                        if (parsed !== prevVal) {
                          saveCar({ usable_kwh_new: parsed });
                        }
                      }}
                    />
                  </div>
                </div>
              </div>
            </CollapsibleBox>
          )}

          <CollapsibleBox id="gen-global" title={t(lang, 'set.general')}>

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
                        <option value="en">English</option>
                        <option value="zh">简体中文</option>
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
                </div>
              </div>
            </div>

            <div class="field is-horizontal">
              <div class="field-label is-normal">
                <label class="label">{t(lang, 'set.palette')}</label>
              </div>
              <div class="field-body">
                <div class="tm-theme-grid" style={{ width: '100%' }}>
                  {THEME_SWATCHES.map((sw) => {
                    const isActive = styleTheme === sw.id;
                    const bgCol = resolvedTheme === 'light' ? sw.bgLight : sw.bgDark;
                    const surfCol = resolvedTheme === 'light' ? sw.surfaceLight : sw.surfaceDark;
                    const accCol = resolvedTheme === 'light' ? sw.color : sw.accentDark;
                    return (
                      <button
                        key={sw.id}
                        type="button"
                        aria-pressed={isActive}
                        class={`tm-theme-card ${isActive ? 'is-active' : ''}`}
                        onClick={() => onChangeStyleTheme(sw.id)}
                      >
                        <span class="tm-theme-preview" aria-hidden="true">
                          <span style={{ backgroundColor: bgCol }} />
                          <span style={{ backgroundColor: surfCol }} />
                          <span style={{ backgroundColor: accCol }} />
                        </span>
                        <span class="tm-theme-name">{t(lang, sw.labelKey)}</span>
                        {isActive && <span class="tm-theme-check" aria-hidden="true">✓</span>}
                      </button>
                    );
                  })}
                </div>
              </div>
            </div>

            <div class="field is-horizontal center-vertically">
              <div class="field-label is-normal">
                <label class="label">{t(lang, 'set.nav_layout')}</label>
              </div>
              <div class="field-body">
                <div class="tm-segmented" role="group" aria-label={t(lang, 'set.nav_layout')}>
                  <button
                    type="button"
                    aria-pressed={navLayout === 'sidebar'}
                    class={`tm-segmented-btn ${navLayout === 'sidebar' ? 'is-active' : ''}`}
                    onClick={() => onChangeNavLayout('sidebar')}
                  >
                    {t(lang, 'set.layout_sidebar')}
                  </button>
                  <button
                    type="button"
                    aria-pressed={navLayout === 'classic'}
                    class={`tm-segmented-btn ${navLayout === 'classic' ? 'is-active' : ''}`}
                    onClick={() => onChangeNavLayout('classic')}
                  >
                    {t(lang, 'set.layout_classic')}
                  </button>
                </div>
              </div>
            </div>

            <div class="field is-horizontal center-vertically">
              <div class="field-label is-normal">
                <label class="label">{t(lang, 'set.density')}</label>
              </div>
              <div class="field-body">
                <div class="tm-segmented" role="group" aria-label={t(lang, 'set.density')}>
                  <button
                    type="button"
                    aria-pressed={density === 'comfortable'}
                    class={`tm-segmented-btn ${density === 'comfortable' ? 'is-active' : ''}`}
                    onClick={() => onChangeDensity('comfortable')}
                  >
                    {t(lang, 'set.density_comfortable')}
                  </button>
                  <button
                    type="button"
                    aria-pressed={density === 'compact'}
                    class={`tm-segmented-btn ${density === 'compact' ? 'is-active' : ''}`}
                    onClick={() => onChangeDensity('compact')}
                  >
                    {t(lang, 'set.density_compact')}
                  </button>
                  <button
                    type="button"
                    aria-pressed={density === 'large'}
                    class={`tm-segmented-btn ${density === 'large' ? 'is-active' : ''}`}
                    onClick={() => onChangeDensity('large')}
                  >
                    {t(lang, 'set.density_large')}
                  </button>
                </div>
              </div>
            </div>

            <div class="field is-horizontal center-vertically">
              <div class="field-label is-normal">
                <label class="label">{t(lang, 'set.map_coord')}</label>
              </div>
              <div class="field-body">
                <div class="tm-segmented" role="group" aria-label={t(lang, 'set.map_coord')}>
                  <button
                    type="button"
                    aria-pressed={!defaultGcj}
                    class={`tm-segmented-btn ${!defaultGcj ? 'is-active' : ''}`}
                    onClick={() => onChangeDefaultGcj(false)}
                  >
                    {t(lang, 'set.map_wgs')}
                  </button>
                  <button
                    type="button"
                    aria-pressed={defaultGcj}
                    class={`tm-segmented-btn ${defaultGcj ? 'is-active' : ''}`}
                    onClick={() => onChangeDefaultGcj(true)}
                  >
                    {t(lang, 'set.map_gcj')}
                  </button>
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
                <label class="label">{t(lang, 'set.base_url_label')}</label>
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
          </CollapsibleBox>

          {bootstrap.mqtt_status && (
            <CollapsibleBox id="gen-mqtt" title={t(lang, 'mqtt.title')}>
              <div class="is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center mb-2" style={{ gap: '0.5rem' }}>
                <span
                  class={`tag is-small ${
                    !bootstrap.mqtt_status.enabled
                      ? ''
                      : bootstrap.mqtt_status.connected
                      ? 'is-success is-light'
                      : 'is-warning is-light'
                  }`}
                >
                  <span
                    class={`ws-dot mr-1 ${bootstrap.mqtt_status.connected ? 'is-online' : 'is-offline'}`}
                    style={!bootstrap.mqtt_status.enabled ? { background: 'var(--tm-muted)' } : undefined}
                  />
                  {!bootstrap.mqtt_status.enabled
                    ? t(lang, 'mqtt.disabled')
                    : bootstrap.mqtt_status.connected
                    ? t(lang, 'mqtt.connected')
                    : t(lang, 'mqtt.disconnected')}
                </span>
              </div>
              <div class="is-flex is-flex-wrap-wrap is-size-7 has-text-grey" style={{ gap: '1.25rem' }}>
                <span>
                  {t(lang, 'mqtt.broker')}: <strong class="is-tabular">{bootstrap.mqtt_status.host}:{bootstrap.mqtt_status.port}</strong>
                </span>
                <span>
                  {bootstrap.mqtt_status.discovery_enabled ? t(lang, 'mqtt.ha_on') : t(lang, 'mqtt.ha_off')}
                </span>
                <span>
                  {t(lang, 'mqtt.last_pub')}:{' '}
                  <strong class="is-tabular">
                    {bootstrap.mqtt_status.last_publish_unix
                      ? new Date(bootstrap.mqtt_status.last_publish_unix * 1000).toLocaleString()
                      : t(lang, 'mqtt.never')}
                  </strong>
                </span>
              </div>
              {bootstrap.mqtt_status.last_error && (
                <p class="is-size-7 has-text-danger mt-2">
                  {t(lang, 'mqtt.err')}: {bootstrap.mqtt_status.last_error}
                </p>
              )}
            </CollapsibleBox>
          )}
        </div>
      )}

      {tab === 'account' && (
        <div class="columns">
          <div class="column is-7">
            <div class="box">
              <div class="is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center mb-3" style={{ gap: '0.5rem' }}>
                <div>
                  <h2 class="title is-5 mb-1">{t(lang, 'acc.title')}</h2>
                  <p class="is-size-7 has-text-grey">
                    {t(lang, 'auth.vault_status')}:{' '}
                    <strong class={bootstrap.token_status.encryption_configured ? 'has-text-success' : 'has-text-warning'}>
                      {bootstrap.token_status.encryption_configured ? t(lang, 'auth.encrypted') : t(lang, 'auth.unconfigured')}
                    </strong>{' '}
                    · {t(lang, 'acc.count', { n: accounts.length })}
                  </p>
                </div>
                <button
                  type="button"
                  class="button is-small is-link"
                  onClick={() => setShowAddAcc((v) => !v)}
                >
                  {showAddAcc ? t(lang, 'common.cancel') : t(lang, 'acc.add_btn')}
                </button>
              </div>

              {showAddAcc && (
                <form class="box py-3 px-3 mb-3" onSubmit={submitNewAccount}>
                  <h3 class="title is-6 mb-2">{t(lang, 'acc.add_title')}</h3>
                  <div class="columns is-mobile mb-2">
                    <div class="column is-7 py-1">
                      <input
                        type="text"
                        class="input is-small"
                        placeholder={t(lang, 'acc.label_ph')}
                        value={newAccLabel}
                        onInput={(e) => setNewAccLabel((e.target as HTMLInputElement).value)}
                      />
                    </div>
                    <div class="column is-5 py-1">
                      <div class="select is-small is-fullwidth">
                        <select
                          value={newAccRegion}
                          onChange={(e) => setNewAccRegion((e.target as HTMLSelectElement).value as any)}
                        >
                          <option value="auto">{t(lang, 'acc.region_auto')}</option>
                          <option value="cn">{t(lang, 'acc.region_cn')}</option>
                          <option value="global">{t(lang, 'acc.region_global')}</option>
                        </select>
                      </div>
                    </div>
                  </div>
                  <div class="field mb-2">
                    <input
                      type="password"
                      class="input is-small is-tabular"
                      placeholder={t(lang, 'auth.paste_access')}
                      value={newAccAccess}
                      onInput={(e) => setNewAccAccess((e.target as HTMLInputElement).value)}
                    />
                  </div>
                  <div class="field mb-2">
                    <input
                      type="password"
                      required
                      class="input is-small is-tabular"
                      placeholder={t(lang, 'auth.paste_refresh')}
                      value={newAccRefresh}
                      onInput={(e) => setNewAccRefresh((e.target as HTMLInputElement).value)}
                    />
                  </div>
                  <div class="is-flex is-justify-content-space-between is-align-items-center">
                    <label class="checkbox is-size-7">
                      <input
                        type="checkbox"
                        class="mr-1"
                        checked={newAccPrimary}
                        onChange={(e) => setNewAccPrimary((e.target as HTMLInputElement).checked)}
                      />
                      {t(lang, 'acc.set_primary_opt')}
                    </label>
                    <button type="submit" disabled={busy} class="button is-small is-link">
                      {t(lang, 'auth.save_btn')}
                    </button>
                  </div>
                </form>
              )}

              {accounts.length === 0 ? (
                <div class="notification is-warning is-light is-size-7 py-2 mb-0">
                  {t(lang, 'auth.not_signed_in')}
                </div>
              ) : (
                <div style={{ display: 'flex', flexDirection: 'column', gap: '0.65rem' }}>
                  {accounts.map((acc) => {
                    const expStr = acc.access_expires_unix
                      ? new Date(acc.access_expires_unix * 1000).toLocaleString()
                      : '—';
                    const isExpired =
                      acc.access_expires_unix != null && acc.access_expires_unix * 1000 < Date.now();
                    return (
                      <div key={acc.id} class="box py-3 px-3 mb-0">
                        <div class="is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center mb-2" style={{ gap: '0.4rem' }}>
                          <div class="is-flex is-flex-wrap-wrap is-align-items-center" style={{ gap: '0.4rem' }}>
                            <strong>{acc.label}</strong>
                            <span class={`tag is-light ${acc.region === 'cn' ? 'is-info' : 'is-link'}`}>
                              {acc.region === 'cn' ? t(lang, 'acc.badge_cn') : t(lang, 'acc.badge_global')}
                            </span>
                            {acc.is_primary && (
                              <span class="tag is-success is-light">{t(lang, 'acc.primary')}</span>
                            )}
                            <span class={`tag is-light ${acc.enabled ? 'is-success' : 'is-warning'}`}>
                              {acc.enabled ? t(lang, 'acc.enabled') : t(lang, 'common.disabled')}
                            </span>
                          </div>
                          <div class="buttons are-small mb-0">
                            <button
                              type="button"
                              disabled={busy}
                              class="button is-small mb-0"
                              onClick={async () => {
                                setBusy(true);
                                setMsg(null);
                                try {
                                  await accountsApi.refresh(acc.id);
                                  await onUpdated();
                                  setMsg(t(lang, 'acc.refreshed'));
                                } catch (e: any) {
                                  setMsg(e?.message || String(e));
                                } finally {
                                  setBusy(false);
                                }
                              }}
                            >
                              {t(lang, 'auth.refresh_now')}
                            </button>
                            <button
                              type="button"
                              disabled={busy || !acc.enabled}
                              class="button is-small is-link is-light mb-0"
                              onClick={async () => {
                                setBusy(true);
                                setMsg(null);
                                try {
                                  const res = await accountsApi.sync(acc.id);
                                  await onUpdated();
                                  setMsg(t(lang, 'acc.synced', { n: res.synced_cars }));
                                } catch (e: any) {
                                  setMsg(e?.message || String(e));
                                } finally {
                                  setBusy(false);
                                }
                              }}
                            >
                              {t(lang, 'acc.sync_cars')}
                            </button>
                            {!acc.is_primary && (
                              <button
                                type="button"
                                disabled={busy}
                                class="button is-small mb-0"
                                onClick={async () => {
                                  setBusy(true);
                                  try {
                                    await accountsApi.update(acc.id, { is_primary: true });
                                    await onUpdated();
                                  } catch (e: any) {
                                    setMsg(e?.message || String(e));
                                  } finally {
                                    setBusy(false);
                                  }
                                }}
                              >
                                {t(lang, 'acc.make_primary')}
                              </button>
                            )}
                            <button
                              type="button"
                              disabled={busy}
                              class="button is-small mb-0"
                              onClick={async () => {
                                setBusy(true);
                                try {
                                  await accountsApi.update(acc.id, { enabled: !acc.enabled });
                                  await onUpdated();
                                } catch (e: any) {
                                  setMsg(e?.message || String(e));
                                } finally {
                                  setBusy(false);
                                }
                              }}
                            >
                              {acc.enabled ? t(lang, 'acc.disable') : t(lang, 'acc.enable')}
                            </button>
                            <button
                              type="button"
                              class="button is-small mb-0"
                              onClick={() => {
                                setEditingAccId((cur) => (cur === acc.id ? null : acc.id));
                                setEditAccAccess('');
                                setEditAccRefresh('');
                              }}
                            >
                              {t(lang, 'common.edit')}
                            </button>
                            <button
                              type="button"
                              disabled={busy}
                              class="button is-small is-danger is-light mb-0"
                              onClick={async () => {
                                if (!confirm(t(lang, 'acc.delete_confirm', { name: acc.label }))) return;
                                setBusy(true);
                                try {
                                  await accountsApi.delete(acc.id);
                                  await onUpdated();
                                  setMsg(t(lang, 'acc.deleted'));
                                } catch (e: any) {
                                  setMsg(e?.message || String(e));
                                } finally {
                                  setBusy(false);
                                }
                              }}
                            >
                              {t(lang, 'common.delete')}
                            </button>
                          </div>
                        </div>

                        <div class="is-size-7 has-text-grey is-tabular mb-1">
                          {t(lang, 'acc.expires')}:{' '}
                          <span class={isExpired ? 'has-text-warning' : ''}>{expStr}</span>
                          {acc.last_synced_at && (
                            <>
                              {' '}
                              · {t(lang, 'acc.last_sync')}: {new Date(acc.last_synced_at).toLocaleString()}
                            </>
                          )}
                        </div>
                        {acc.last_error && (
                          <div class="is-size-7 has-text-danger mb-1">{acc.last_error}</div>
                        )}

                        {acc.cars.length > 0 && (
                          <div class="tags mb-0 mt-1">
                            {acc.cars.map((c) => (
                              <span
                                key={c.car_id}
                                class={`tag is-light ${c.active ? 'is-info' : ''}`}
                                title={c.vin || undefined}
                              >
                                {c.car_name || c.vin || `#${c.car_id}`}
                                {c.manual_override ? ` (${t(lang, 'acc.pinned')})` : c.active ? ` ✓` : ''}
                              </span>
                            ))}
                          </div>
                        )}

                        {editingAccId === acc.id && (
                          <form class="mt-2 pt-2" style={{ borderTop: '1px solid var(--tm-border)' }} onSubmit={(e) => submitEditAccountTokens(e, acc.id)}>
                            <div class="field mb-2">
                              <input
                                type="password"
                                class="input is-small is-tabular"
                                placeholder={t(lang, 'auth.paste_access')}
                                value={editAccAccess}
                                onInput={(e) => setEditAccAccess((e.target as HTMLInputElement).value)}
                              />
                            </div>
                            <div class="field has-addons mb-0">
                              <div class="control is-expanded">
                                <input
                                  type="password"
                                  required
                                  class="input is-small is-tabular"
                                  placeholder={t(lang, 'auth.paste_refresh')}
                                  value={editAccRefresh}
                                  onInput={(e) => setEditAccRefresh((e.target as HTMLInputElement).value)}
                                />
                              </div>
                              <div class="control">
                                <button type="submit" disabled={busy} class="button is-small is-link">
                                  {t(lang, 'common.save')}
                                </button>
                              </div>
                            </div>
                          </form>
                        )}
                      </div>
                    );
                  })}
                </div>
              )}

              {accounts.length > 1 && bootstrap.cars.length > 0 && (
                <div class="mt-4 pt-3" style={{ borderTop: '1px solid var(--tm-border)' }}>
                  <h3 class="title is-6 mb-2">{t(lang, 'acc.car_routing_title')}</h3>
                  <div style={{ display: 'flex', flexDirection: 'column', gap: '0.4rem' }}>
                    {bootstrap.cars.map((c) => {
                      const overrideLink = accounts
                        .flatMap((a) => a.cars.map((l) => ({ acc: a, link: l })))
                        .find((x) => x.link.car_id === c.car.id && x.link.manual_override);
                      return (
                        <div key={c.car.id} class="is-flex is-justify-content-space-between is-align-items-center is-size-7">
                          <span>
                            <strong>{c.car.name || c.car.vin}</strong>{' '}
                            <span class="has-text-grey">({c.car.vin.slice(-6)})</span>
                          </span>
                          <div class="select is-small">
                            <select
                              value={overrideLink ? String(overrideLink.acc.id) : ''}
                              onChange={async (e) => {
                                const raw = (e.target as HTMLSelectElement).value;
                                setBusy(true);
                                try {
                                  await accountsApi.assignCarAccount(c.car.id, raw ? Number(raw) : null);
                                  await onUpdated();
                                } catch (e: any) {
                                  setMsg(e?.message || String(e));
                                } finally {
                                  setBusy(false);
                                }
                              }}
                            >
                              <option value="">{t(lang, 'acc.route_auto')}</option>
                              {accounts.map((a) => (
                                <option key={a.id} value={String(a.id)}>
                                  {a.label} ({a.region === 'cn' ? 'CN' : 'Global'})
                                </option>
                              ))}
                            </select>
                          </div>
                        </div>
                      );
                    })}
                  </div>
                </div>
              )}
            </div>
          </div>

          <div class="column is-5">
            <div class="box">
              <h2 class="title is-5 mb-2">{t(lang, 'auth.import_title')}</h2>
              {!imp ? (
                <p class="is-size-7 has-text-grey">{t(lang, 'auth.import_checking')}</p>
              ) : (
                <div>
                  <p class="is-size-7 mb-2">
                    {t(lang, 'auth.import_dir')}：<code>{imp.import_dir || t(lang, 'auth.import_disabled')}</code>
                  </p>
                  <p class="is-size-7 has-text-grey mb-3">
                    {t(lang, 'auth.import_status', {
                      status: imp.status || 'idle',
                      avail: imp.available_files ?? 0,
                      done: imp.completed_files ?? 0,
                      pending: imp.pending_files ?? 0,
                    })}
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
                    {imp.running ? t(lang, 'auth.import_running') : t(lang, 'auth.import_btn')}
                  </button>
                </div>
              )}
            </div>
          </div>
        </div>
      )}

      {tab === 'features' && (
        <FeatureSettingsTab
          prefs={featurePrefs}
          lang={lang}
          CollapsibleBox={CollapsibleBox}
          onPrefsChanged={(next) => {
            setFeaturePrefs(next);
            onUpdated();
          }}
        />
      )}

      {tab === 'advanced' && (
        <div>
          {/* 1. Incremental Cloud Backup (GCS / Google Drive / S3 / WebDAV) */}
          <CollapsibleBox id="adv-cloud" title={t(lang, 'cloud.title')}>
            <div class="is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center mb-3" style={{ gap: '0.5rem' }}>
              <div>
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
                    {t(lang, 'cloud.chunks_stat', {
                      total: cloudProg.chunks_total,
                      reused: cloudProg.chunks_reused,
                      up: cloudProg.chunks_uploaded,
                      dedup: cloudProg.dedup_pct.toFixed(1),
                      bytes: fmtBytes(cloudProg.bytes_uploaded),
                    })}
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
                    <label class="checkbox is-size-7" style={{ minHeight: '30px' }}>
                      <input
                        type="checkbox"
                        checked={!!cloudForm.encrypt}
                        onChange={(e) => setCloudForm({ ...cloudForm, encrypt: (e.target as HTMLInputElement).checked })}
                      />
                      {t(lang, 'cloud.encrypt')}
                    </label>
                  </div>

                  {cloudForm.provider === 'gcs' && (
                    <>
                      <div class="column is-4">
                        <label class="label is-small">{t(lang, 'cloud.bucket')}</label>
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
                          {cloudCfg.has_gcs_service_account_json && <span class="tag is-success is-light">{t(lang, 'cloud.saved')}</span>}
                        </label>
                        <textarea
                          rows={2}
                          class="textarea is-small is-tabular"
                          placeholder={
                            cloudCfg.has_gcs_service_account_json
                              ? t(lang, 'cloud.kept')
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
                        <label class="label is-small">{t(lang, 'cloud.oauth_client')}</label>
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
                          {t(lang, 'cloud.client_secret')}{' '}
                          {cloudCfg.has_gdrive_client_secret && <span class="tag is-success is-light">{t(lang, 'cloud.saved')}</span>}
                        </label>
                        <input
                          type="password"
                          class="input is-small"
                          placeholder={cloudCfg.has_gdrive_client_secret ? t(lang, 'cloud.kept') : ''}
                          value={cloudForm.gdrive_client_secret || ''}
                          onInput={(e) =>
                            setCloudForm({ ...cloudForm, gdrive_client_secret: (e.target as HTMLInputElement).value })
                          }
                        />
                      </div>
                      <div class="column is-3">
                        <label class="label is-small">
                          {t(lang, 'cloud.refresh_tok')}{' '}
                          {cloudCfg.has_gdrive_refresh_token && <span class="tag is-success is-light">{t(lang, 'cloud.saved')}</span>}
                        </label>
                        <input
                          type="password"
                          class="input is-small"
                          placeholder={cloudCfg.has_gdrive_refresh_token ? t(lang, 'cloud.kept') : ''}
                          value={cloudForm.gdrive_refresh_token || ''}
                          onInput={(e) =>
                            setCloudForm({ ...cloudForm, gdrive_refresh_token: (e.target as HTMLInputElement).value })
                          }
                        />
                      </div>
                      <div class="column is-3">
                        <label class="label is-small">{t(lang, 'cloud.folder_id')}</label>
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
                        <label class="label is-small">{t(lang, 'cloud.endpoint')}</label>
                        <input
                          type="url"
                          class="input is-small"
                          placeholder="https://<account>.r2.cloudflarestorage.com"
                          value={cloudForm.s3_endpoint || ''}
                          onInput={(e) => setCloudForm({ ...cloudForm, s3_endpoint: (e.target as HTMLInputElement).value })}
                        />
                      </div>
                      <div class="column is-2">
                        <label class="label is-small">{t(lang, 'cloud.region')}</label>
                        <input
                          type="text"
                          class="input is-small"
                          value={cloudForm.s3_region || 'auto'}
                          onInput={(e) => setCloudForm({ ...cloudForm, s3_region: (e.target as HTMLInputElement).value })}
                        />
                      </div>
                      <div class="column is-2">
                        <label class="label is-small">{t(lang, 'cloud.bucket')}</label>
                        <input
                          type="text"
                          class="input is-small"
                          value={cloudForm.s3_bucket || ''}
                          onInput={(e) => setCloudForm({ ...cloudForm, s3_bucket: (e.target as HTMLInputElement).value })}
                        />
                      </div>
                      <div class="column is-2">
                        <label class="label is-small">{t(lang, 'cloud.access_key')}</label>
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
                          {t(lang, 'cloud.secret_key')}{' '}
                          {cloudCfg.has_s3_secret_access_key && <span class="tag is-success is-light">{t(lang, 'cloud.saved')}</span>}
                        </label>
                        <input
                          type="password"
                          class="input is-small"
                          placeholder={cloudCfg.has_s3_secret_access_key ? t(lang, 'cloud.kept') : ''}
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
                        <label class="label is-small">{t(lang, 'cloud.webdav_url')}</label>
                        <input
                          type="url"
                          class="input is-small"
                          placeholder="https://nas.example.com/remote.php/dav/files/user/teslamate"
                          value={cloudForm.webdav_url || ''}
                          onInput={(e) => setCloudForm({ ...cloudForm, webdav_url: (e.target as HTMLInputElement).value })}
                        />
                      </div>
                      <div class="column is-3">
                        <label class="label is-small">{t(lang, 'cloud.username')}</label>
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
                          {t(lang, 'cloud.password')}{' '}
                          {cloudCfg.has_webdav_password && <span class="tag is-success is-light">{t(lang, 'cloud.saved')}</span>}
                        </label>
                        <input
                          type="password"
                          class="input is-small"
                          placeholder={cloudCfg.has_webdav_password ? t(lang, 'cloud.kept') : ''}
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
                    {t(lang, 'cloud.save_cfg')}
                  </button>
                  <button
                    type="button"
                    disabled={busy}
                    class="button is-small is-warning is-light"
                    onClick={async () => {
                      setBusy(true);
                      try {
                        const res = await cloudBackupApi.prune();
                        setMsg(
                          lang === 'zh'
                            ? `清理完成：已移除 ${res.deleted_chunks} 个未引用分片（保留 ${res.kept_chunks} 个有效分片）。`
                            : `GC complete: pruned ${res.deleted_chunks} unreferenced chunks (${res.kept_chunks} active kept).`
                        );
                      } catch (e: any) {
                        setMsg(e?.message || String(e));
                      } finally {
                        setBusy(false);
                      }
                    }}
                  >
                    {t(lang, 'cloud.prune')}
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
                      <td data-label={t(lang, 'cloud.th_id')} class="is-tabular">{s.id}</td>
                      <td data-label={t(lang, 'cloud.th_created')} class="is-tabular">{s.created_at.slice(0, 19).replace('T', ' ')}</td>
                      <td data-label={t(lang, 'cloud.th_raw')} class="is-tabular">{fmtBytes(s.total_raw_bytes)}</td>
                      <td data-label={t(lang, 'cloud.th_delta')} class="is-tabular">{fmtBytes(s.uploaded_bytes)}</td>
                      <td data-label={t(lang, 'cloud.th_dedup')} class="is-tabular">
                        <span class="tag is-success is-light">{s.dedup_pct.toFixed(1)}%</span>
                      </td>
                      <td data-label={t(lang, 'cloud.th_actions')} class="has-text-right" style={{ whiteSpace: 'nowrap' }}>
                        <button
                          type="button"
                          disabled={busy}
                          class="button is-small is-light mr-1"
                          onClick={async () => {
                            setBusy(true);
                            try {
                              const res = await cloudBackupApi.verify(s.id);
                              setMsg(
                                lang === 'zh'
                                  ? `校验通过 ${res.id}：${res.chunks_verified} 个分片（${fmtBytes(res.total_raw_bytes)}）完整。`
                                  : `Verified ${res.id}: ${res.chunks_verified} chunks (${fmtBytes(res.total_raw_bytes)}) OK.`
                              );
                            } catch (e: any) {
                              setMsg(e?.message || String(e));
                            } finally {
                              setBusy(false);
                            }
                          }}
                        >
                          {t(lang, 'cloud.verify')}
                        </button>
                        <a href={cloudBackupApi.downloadUrl(s.id)} class="button is-small is-link is-light mr-1">
                          {t(lang, 'cloud.download')}
                        </a>
                        <button
                          type="button"
                          disabled={busy}
                          class="button is-small is-danger is-light"
                          onClick={async () => {
                            if (!confirm(lang === 'zh' ? `确认删除云端快照 ${s.id}？` : `Delete cloud snapshot ${s.id}? (Run Prune afterwards to reclaim chunk storage.)`)) return;
                            setBusy(true);
                            try {
                              await cloudBackupApi.deleteSnapshot(s.id);
                              await refreshAdvanced();
                            } catch (e: any) {
                              setMsg(e?.message || String(e));
                            } finally {
                              setBusy(false);
                            }
                          }}
                        >
                          {t(lang, 'cloud.delete')}
                        </button>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </CollapsibleBox>

          {/* 2. Generic Grafana Dashboard Engine Manager */}
          <CollapsibleBox id="adv-grafana" title={t(lang, 'gf.engine_title')}>
            <div class="is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center mb-3" style={{ gap: '0.5rem' }}>
              <div>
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
                      await onUpdated();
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
                        setBusy(true);
                        try {
                          await grafanaApi.deleteCustom(d.uid);
                          await refreshAdvanced();
                          await onUpdated();
                        } catch (e: any) {
                          setMsg(e?.message || String(e));
                        } finally {
                          setBusy(false);
                        }
                      }}
                    />
                  )}
                </span>
              ))}
            </div>
          </CollapsibleBox>

          {/* 3. Local Snapshots & History Merge / Cleanup */}
          <DataManagementView
            carId={selectedCarId}
            cars={bootstrap.cars}
            settings={bootstrap.settings}
            prefs={featurePrefs}
            lang={lang}
            onCarsChanged={onUpdated}
            onOpenDrive={(did) => onOpenDrive?.(selectedCarId, did)}
          />
        </div>
      )}
    </div>
  );
}
