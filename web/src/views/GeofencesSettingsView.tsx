import { useEffect, useRef, useState } from 'preact/hooks';
import L from 'leaflet';
import {
  api,
  CarSettings,
  fetchImportStatus,
  Geofence,
  GlobalSettings,
  ImportStatusResponse,
  localTzOffsetMins,
  TokenStatus,
  triggerImport,
} from '../lib/api';
import { gcj02ToWgs84, wgs84ToGcj02 } from '../lib/coords';

interface Props {
  carId: number;
  carSettings: CarSettings | null;
  settings: GlobalSettings;
  geofences: Geofence[];
  tokenStatus: TokenStatus;
  onUpdated: () => void;
}

export function GeofencesSettingsView({
  carId,
  carSettings,
  settings,
  geofences,
  tokenStatus,
  onUpdated,
}: Props) {
  const [gcj02, setGcj02] = useState(false);
  const [editId, setEditId] = useState<number | null>(null);
  const [name, setName] = useState('');
  const [lat, setLat] = useState(31.230416);
  const [lon, setLon] = useState(121.473701);
  const [radius, setRadius] = useState(50);
  const [billingType, setBillingType] = useState<'per_kwh' | 'per_minute'>('per_kwh');
  const [costPerUnit, setCostPerUnit] = useState('');
  const [sessionFee, setSessionFee] = useState('');
  const [deleteTarget, setDeleteTarget] = useState<Geofence | null>(null);
  const [accessToken, setAccessToken] = useState('');
  const [refreshToken, setRefreshToken] = useState('');
  const [statusMsg, setStatusMsg] = useState<string | null>(null);
  const [usableKwhInput, setUsableKwhInput] = useState('');
  const [importStatus, setImportStatus] = useState<ImportStatusResponse | null>(null);
  const [importBusy, setImportBusy] = useState(false);
  const [importMsg, setImportMsg] = useState<string | null>(null);

  const mapHostRef = useRef<HTMLDivElement>(null);
  const mapRef = useRef<L.Map | null>(null);
  const previewRef = useRef<L.Circle | null>(null);
  const confirmDialogRef = useRef<HTMLDialogElement>(null);
  const tokenDialogRef = useRef<HTMLDialogElement>(null);

  useEffect(() => {
    setUsableKwhInput(
      carSettings?.usable_kwh_new != null ? String(carSettings.usable_kwh_new) : ''
    );
  }, [carId, carSettings?.usable_kwh_new]);

  function refreshImportStatus() {
    fetchImportStatus()
      .then((res) => {
        setImportStatus(res);
        setImportMsg(null);
      })
      .catch((e) => {
        setImportStatus(null);
        setImportMsg(e instanceof Error ? e.message : '导入服务未就绪');
      });
  }

  useEffect(() => {
    refreshImportStatus();
  }, []);

  async function runCsvImport() {
    setImportBusy(true);
    setImportMsg(null);
    try {
      const res = await triggerImport(localTzOffsetMins());
      setImportStatus(res);
      setImportMsg(res.message || `导入任务状态: ${res.status || '已触发'}`);
      onUpdated();
    } catch (e) {
      setImportMsg(e instanceof Error ? e.message : '触发导入失败');
    } finally {
      setImportBusy(false);
    }
  }

  // Build interactive geofence map
  useEffect(() => {
    const el = mapHostRef.current;
    if (!el) return;
    if (mapRef.current) {
      mapRef.current.remove();
    }

    const dispCenter: [number, number] = gcj02 ? wgs84ToGcj02(lat, lon) : [lat, lon];
    const map = L.map(el, { preferCanvas: true }).setView(dispCenter, 15);
    mapRef.current = map;

    const tileUrl = gcj02
      ? 'https://webrd0{s}.is.autonavi.com/appmaptile?lang=zh_cn&size=1&scale=1&style=8&x={x}&y={y}&z={z}'
      : 'https://{s}.basemaps.cartocdn.com/dark_all/{z}/{x}/{y}{r}.png';
    L.tileLayer(tileUrl, {
      subdomains: gcj02 ? ['1', '2', '3', '4'] : ['a', 'b', 'c', 'd'],
      maxZoom: 19,
    }).addTo(map);

    for (const g of geofences) {
      const c: [number, number] = gcj02
        ? wgs84ToGcj02(Number(g.latitude), Number(g.longitude))
        : [Number(g.latitude), Number(g.longitude)];
      L.circle(c, {
        radius: g.radius,
        color: '#94a3b8',
        fillColor: '#38bdf8',
        fillOpacity: 0.12,
        weight: 1.5,
      })
        .bindTooltip(g.name)
        .on('click', () => loadIntoForm(g))
        .addTo(map);
    }

    const preview = L.circle(dispCenter, {
      radius,
      color: '#38bdf8',
      fillColor: '#38bdf8',
      fillOpacity: 0.25,
      weight: 2,
    }).addTo(map);
    previewRef.current = preview;

    map.on('click', (ev: L.LeafletMouseEvent) => {
      const [wLat, wLon] = gcj02
        ? gcj02ToWgs84(ev.latlng.lat, ev.latlng.lng)
        : [ev.latlng.lat, ev.latlng.lng];
      setLat(Number(wLat.toFixed(6)));
      setLon(Number(wLon.toFixed(6)));
    });

    return () => {
      map.remove();
      mapRef.current = null;
      previewRef.current = null;
    };
  }, [geofences, gcj02]);

  useEffect(() => {
    if (previewRef.current) {
      const disp: [number, number] = gcj02 ? wgs84ToGcj02(lat, lon) : [lat, lon];
      previewRef.current.setLatLng(disp);
      previewRef.current.setRadius(radius);
    }
  }, [lat, lon, radius, gcj02]);

  function loadIntoForm(g: Geofence) {
    setEditId(g.id);
    setName(g.name);
    setLat(Number(g.latitude));
    setLon(Number(g.longitude));
    setRadius(g.radius);
    setBillingType(g.billing_type);
    setCostPerUnit(g.cost_per_unit != null ? String(g.cost_per_unit) : '');
    setSessionFee(g.session_fee != null ? String(g.session_fee) : '');
  }

  function resetForm() {
    setEditId(null);
    setName('');
    setRadius(50);
    setBillingType('per_kwh');
    setCostPerUnit('');
    setSessionFee('');
  }

  async function saveGeofence(e: Event) {
    e.preventDefault();
    const payload = {
      name: name.trim(),
      latitude: lat,
      longitude: lon,
      radius,
      billing_type: billingType,
      cost_per_unit: costPerUnit ? Number(costPerUnit) : null,
      session_fee: sessionFee ? Number(sessionFee) : null,
    };
    if (!payload.name) return;
    if (editId) {
      await api.updateGeofence(editId, payload);
    } else {
      await api.createGeofence(payload);
    }
    resetForm();
    onUpdated();
  }

  function askDelete(g: Geofence) {
    setDeleteTarget(g);
    confirmDialogRef.current?.showModal();
  }

  async function onConfirmDialogClose() {
    const dlg = confirmDialogRef.current;
    if (!dlg) return;
    const val = dlg.returnValue;
    dlg.returnValue = '';
    if (val === 'confirm' && deleteTarget) {
      await api.deleteGeofence(deleteTarget.id);
      if (editId === deleteTarget.id) resetForm();
      onUpdated();
    }
    setDeleteTarget(null);
  }

  async function submitTokens(e: Event) {
    e.preventDefault();
    setStatusMsg(null);
    try {
      await api.saveTokens(accessToken.trim(), refreshToken.trim());
      setAccessToken('');
      setRefreshToken('');
      tokenDialogRef.current?.close();
      setStatusMsg('Token 已加密保存至 private.tokens');
      onUpdated();
    } catch (err) {
      setStatusMsg(err instanceof Error ? err.message : '保存失败');
    }
  }

  return (
    <div class="space-y-4">
      {/* Geofence Map + Editor */}
      <div class="grid gap-4 lg:grid-cols-3">
        <div class="lg:col-span-2 rounded-xl border border-slate-800 bg-[#111622] p-3">
          <div class="flex justify-between items-center mb-2 text-xs">
            <span class="text-slate-300 font-medium">点击地图选点创建/编辑地理围栏</span>
            <button
              type="button"
              onClick={() => setGcj02((v) => !v)}
              class={`rounded border px-2 py-1 cursor-pointer ${
                gcj02 ? 'bg-sky-500/90 text-slate-950 border-sky-400 font-medium' : 'bg-slate-900 text-slate-300 border-slate-700'
              }`}
            >
              {gcj02 ? 'GCJ-02 纠偏开' : 'WGS-84 → GCJ-02'}
            </button>
          </div>
          <div ref={mapHostRef} class="h-80 rounded-lg overflow-hidden border border-slate-800" />
        </div>

        <form onSubmit={saveGeofence} class="rounded-xl border border-slate-800 bg-[#111622] p-4 space-y-3 text-xs">
          <div class="flex justify-between items-center">
            <h3 class="text-sm font-semibold text-white">{editId ? '编辑围栏' : '新建围栏'}</h3>
            {editId && (
              <button type="button" onClick={resetForm} class="text-sky-400 cursor-pointer">新建</button>
            )}
          </div>
          <label class="block text-slate-400">
            名称
            <input required value={name} onInput={(e) => setName(e.currentTarget.value)} placeholder="家 / 公司 / 超充" class="mt-1 w-full rounded bg-slate-900 border border-slate-700 px-2.5 py-1.5 text-slate-100" />
          </label>
          <div class="grid grid-cols-2 gap-2">
            <label class="block text-slate-400">
              纬度 (WGS-84)
              <input type="number" step="0.000001" value={lat} onInput={(e) => setLat(Number(e.currentTarget.value))} class="mt-1 w-full rounded bg-slate-900 border border-slate-700 px-2 py-1.5 text-slate-100 tabular-nums" />
            </label>
            <label class="block text-slate-400">
              经度 (WGS-84)
              <input type="number" step="0.000001" value={lon} onInput={(e) => setLon(Number(e.currentTarget.value))} class="mt-1 w-full rounded bg-slate-900 border border-slate-700 px-2 py-1.5 text-slate-100 tabular-nums" />
            </label>
          </div>
          <label class="block text-slate-400">
            半径: <span class="text-sky-300 tabular-nums">{radius} m</span>
            <input type="range" min={10} max={1000} step={5} value={radius} onInput={(e) => setRadius(Number(e.currentTarget.value))} class="mt-1 w-full" />
          </label>
          <div class="grid grid-cols-3 gap-2">
            <label class="block text-slate-400">
              计费
              <select value={billingType} onChange={(e) => setBillingType(e.currentTarget.value as 'per_kwh' | 'per_minute')} class="mt-1 w-full rounded bg-slate-900 border border-slate-700 px-1.5 py-1.5 text-slate-100">
                <option value="per_kwh">按度</option>
                <option value="per_minute">按分</option>
              </select>
            </label>
            <label class="block text-slate-400">
              单价
              <input type="number" step="0.0001" value={costPerUnit} onInput={(e) => setCostPerUnit(e.currentTarget.value)} class="mt-1 w-full rounded bg-slate-900 border border-slate-700 px-2 py-1.5 text-slate-100 tabular-nums" />
            </label>
            <label class="block text-slate-400">
              服务费
              <input type="number" step="0.01" value={sessionFee} onInput={(e) => setSessionFee(e.currentTarget.value)} class="mt-1 w-full rounded bg-slate-900 border border-slate-700 px-2 py-1.5 text-slate-100 tabular-nums" />
            </label>
          </div>
          <button type="submit" class="w-full rounded-lg bg-sky-500 hover:bg-sky-400 text-slate-950 font-semibold py-2 cursor-pointer">
            {editId ? '更新围栏' : '保存围栏'}
          </button>

          <div class="pt-2 border-t border-slate-800 space-y-1.5 max-h-36 overflow-auto">
            {geofences.map((g) => (
              <div key={g.id} class="flex justify-between items-center text-xs py-1">
                <button type="button" onClick={() => loadIntoForm(g)} class="text-left text-slate-200 hover:text-sky-300 cursor-pointer">
                  {g.name} ({g.radius}m)
                </button>
                <button type="button" onClick={() => askDelete(g)} class="text-rose-400 hover:text-rose-300 cursor-pointer">
                  删除
                </button>
              </div>
            ))}
          </div>
        </form>
      </div>

      {/* Token + Global Units + Vehicle Sleep Settings + CSV Import */}
      <div class="@container grid gap-4 md:grid-cols-2 lg:grid-cols-4 text-xs">
        <div class="rounded-xl border border-slate-800 bg-[#111622] p-4 space-y-3">
          <h3 class="text-sm font-semibold text-white">Tesla OAuth 凭证 (Cloak Vault)</h3>
          <div class="space-y-1 text-slate-300">
            <div>凭证状态: {tokenStatus.has_tokens ? <span class="text-emerald-400">已存储 (AES.GCM.V1)</span> : <span class="text-rose-400">未登录</span>}</div>
            <div>密钥状态: {tokenStatus.encryption_configured ? 'ENCRYPTION_KEY 已配置' : '未配置密钥'}</div>
            {tokenStatus.access_expires_unix && (
              <div>过期时间: {new Date(tokenStatus.access_expires_unix * 1000).toLocaleString()}</div>
            )}
          </div>
          <div class="flex flex-wrap gap-2">
            <button type="button" onClick={() => tokenDialogRef.current?.showModal()} class="rounded bg-sky-500 text-slate-950 font-medium px-3 py-1.5 cursor-pointer">
              填入 Token
            </button>
            {tokenStatus.has_tokens && (
              <>
                <button
                  type="button"
                  onClick={async () => {
                    try {
                      await api.refreshTokens();
                      setStatusMsg('Token 刷新成功');
                      onUpdated();
                    } catch (e) {
                      setStatusMsg(e instanceof Error ? e.message : '刷新失败');
                    }
                  }}
                  class="rounded bg-slate-800 border border-slate-700 text-slate-200 px-3 py-1.5 cursor-pointer"
                >
                  立即刷新
                </button>
                <button
                  type="button"
                  onClick={async () => {
                    await api.clearTokens();
                    onUpdated();
                  }}
                  class="rounded bg-rose-500/20 border border-rose-500/40 text-rose-300 px-3 py-1.5 cursor-pointer"
                >
                  清除
                </button>
              </>
            )}
          </div>
          {statusMsg && <div class="text-sky-400">{statusMsg}</div>}
        </div>

        <div class="rounded-xl border border-slate-800 bg-[#111622] p-4 space-y-2.5">
          <h3 class="text-sm font-semibold text-white">全局显示单位</h3>
          <div class="grid grid-cols-2 gap-2">
            <label class="text-slate-400">
              距离单位
              <select
                value={settings.unit_of_length}
                onChange={(e) => api.updateSettings({ unit_of_length: e.currentTarget.value as 'km' | 'mi' }).then(onUpdated)}
                class="mt-1 w-full rounded bg-slate-900 border border-slate-700 px-2 py-1.5 text-slate-100"
              >
                <option value="km">公里 (km)</option>
                <option value="mi">英里 (mi)</option>
              </select>
            </label>
            <label class="text-slate-400">
              温度单位
              <select
                value={settings.unit_of_temperature}
                onChange={(e) => api.updateSettings({ unit_of_temperature: e.currentTarget.value as 'C' | 'F' }).then(onUpdated)}
                class="mt-1 w-full rounded bg-slate-900 border border-slate-700 px-2 py-1.5 text-slate-100"
              >
                <option value="C">摄氏度 (°C)</option>
                <option value="F">华氏度 (°F)</option>
              </select>
            </label>
            <label class="text-slate-400">
              胎压单位
              <select
                value={settings.unit_of_pressure}
                onChange={(e) => api.updateSettings({ unit_of_pressure: e.currentTarget.value as 'bar' | 'psi' }).then(onUpdated)}
                class="mt-1 w-full rounded bg-slate-900 border border-slate-700 px-2 py-1.5 text-slate-100"
              >
                <option value="bar">Bar</option>
                <option value="psi">PSI</option>
              </select>
            </label>
            <label class="text-slate-400">
              续航基准
              <select
                value={settings.preferred_range}
                onChange={(e) => api.updateSettings({ preferred_range: e.currentTarget.value as 'ideal' | 'rated' }).then(onUpdated)}
                class="mt-1 w-full rounded bg-slate-900 border border-slate-700 px-2 py-1.5 text-slate-100"
              >
                <option value="rated">Rated</option>
                <option value="ideal">Ideal</option>
              </select>
            </label>
          </div>
        </div>

        <div class="rounded-xl border border-slate-800 bg-[#111622] p-4 space-y-2.5">
          <h3 class="text-sm font-semibold text-white">防吸血休眠策略</h3>
          {carSettings ? (
            <div class="space-y-2">
              <div class="grid grid-cols-2 gap-2">
                <label class="text-slate-400">
                  空闲后等待 (分)
                  <input
                    type="number"
                    min={1}
                    max={60}
                    value={carSettings.suspend_after_idle_min}
                    onChange={(e) => api.updateCarSettings(carId, { suspend_after_idle_min: Number(e.currentTarget.value) }).then(onUpdated)}
                    class="mt-1 w-full rounded bg-slate-900 border border-slate-700 px-2 py-1 text-slate-100 tabular-nums"
                  />
                </label>
                <label class="text-slate-400">
                  休眠窗时长 (分)
                  <input
                    type="number"
                    min={1}
                    max={90}
                    value={carSettings.suspend_min}
                    onChange={(e) => api.updateCarSettings(carId, { suspend_min: Number(e.currentTarget.value) }).then(onUpdated)}
                    class="mt-1 w-full rounded bg-slate-900 border border-slate-700 px-2 py-1 text-slate-100 tabular-nums"
                  />
                </label>
              </div>
              <label class="flex items-center gap-2 text-slate-300">
                <input type="checkbox" checked={carSettings.req_not_unlocked} onChange={(e) => api.updateCarSettings(carId, { req_not_unlocked: e.currentTarget.checked }).then(onUpdated)} />
                仅已锁车时允许休眠
              </label>
              <label class="flex items-center gap-2 text-slate-300">
                <input type="checkbox" checked={carSettings.use_streaming_api} onChange={(e) => api.updateCarSettings(carId, { use_streaming_api: e.currentTarget.checked }).then(onUpdated)} />
                启用 Streaming API 探测假唤醒
              </label>
              <label class="flex items-center gap-2 text-slate-300">
                <input type="checkbox" checked={carSettings.free_supercharging} onChange={(e) => api.updateCarSettings(carId, { free_supercharging: e.currentTarget.checked }).then(onUpdated)} />
                免费超充 (Supercharger 计 0 元)
              </label>
              <form
                onSubmit={(e) => {
                  e.preventDefault();
                  const trimmed = usableKwhInput.trim();
                  const val = trimmed ? Number(trimmed) : null;
                  if (val != null && (Number.isNaN(val) || val <= 0)) return;
                  api.updateCarSettings(carId, { usable_kwh_new: val }).then(onUpdated);
                }}
                class="pt-2 border-t border-slate-800/80 space-y-1"
              >
                <label class="block text-slate-400">
                  新车标称可用容量 (kWh，留空自动)
                  <div class="mt-1 flex gap-1.5">
                    <input
                      type="number"
                      step="0.1"
                      min="10"
                      max="250"
                      placeholder="自动估算"
                      value={usableKwhInput}
                      onInput={(e) => setUsableKwhInput(e.currentTarget.value)}
                      class="w-full rounded bg-slate-900 border border-slate-700 px-2 py-1 text-slate-100 tabular-nums"
                    />
                    <button
                      type="submit"
                      class="shrink-0 rounded bg-sky-500/20 border border-sky-500/40 text-sky-300 px-2.5 py-1 cursor-pointer"
                    >
                      保存
                    </button>
                  </div>
                </label>
              </form>
            </div>
          ) : (
            <div class="text-slate-500">未选择车辆</div>
          )}
        </div>

        {/* Compact CSV Import Card */}
        <div class="rounded-xl border border-slate-800 bg-[#111622] p-4 space-y-2.5">
          <div class="flex items-center justify-between">
            <h3 class="text-sm font-semibold text-white">CSV 历史数据导入</h3>
            <button
              type="button"
              onClick={refreshImportStatus}
              class="text-sky-400 hover:text-sky-300 cursor-pointer"
            >
              刷新
            </button>
          </div>
          {importStatus ? (
            <div class="space-y-1 text-slate-300 tabular-nums">
              <div>
                当前状态:{' '}
                <span class={importStatus.running ? 'text-amber-300 font-medium' : 'text-emerald-400 font-medium'}>
                  {importStatus.status || importStatus.latest_run?.status || (importStatus.running ? 'running' : 'idle')}
                </span>
              </div>
              {importStatus.import_dir && (
                <div class="text-slate-400 truncate" title={importStatus.import_dir}>
                  目录: {importStatus.import_dir}
                </div>
              )}
              {importStatus.available_files != null && (
                <div class="text-slate-400">
                  文件: {importStatus.completed_files ?? 0}/{importStatus.available_files} 已完成
                  {importStatus.pending_files != null ? ` (待处理 ${importStatus.pending_files})` : ''}
                </div>
              )}
              {(importStatus.imported_rows != null || importStatus.rejected_rows != null) && (
                <div class="text-slate-400">
                  已导入 {importStatus.imported_rows ?? 0} 行 · 拒绝 {importStatus.rejected_rows ?? 0} 行
                </div>
              )}
            </div>
          ) : (
            <div class="text-slate-500">暂未获取到导入状态</div>
          )}
          <button
            type="button"
            disabled={importBusy || importStatus?.running}
            onClick={runCsvImport}
            class="w-full rounded-lg bg-sky-500 hover:bg-sky-400 disabled:opacity-50 text-slate-950 font-semibold py-1.5 cursor-pointer"
          >
            {importBusy || importStatus?.running ? '导入处理中…' : '立即扫描并导入 CSV'}
          </button>
          {importMsg && <div class="text-sky-400">{importMsg}</div>}
        </div>
      </div>

      {/* Native <dialog> Delete Confirmation */}
      <dialog ref={confirmDialogRef} aria-labelledby="del-gf-title" onClose={onConfirmDialogClose}>
        <h2 id="del-gf-title" class="text-base font-semibold">删除地理围栏？</h2>
        <p class="mt-2 text-xs text-slate-300">确认删除围栏「{deleteTarget?.name}」吗？历史行程关联将置空。</p>
        <form method="dialog" class="mt-4 flex justify-end gap-2 text-xs">
          <button value="cancel" autofocus class="rounded bg-slate-800 px-3 py-1.5 text-slate-200 cursor-pointer">取消</button>
          <button value="confirm" class="rounded bg-rose-600 px-3 py-1.5 text-white font-medium cursor-pointer">确认删除</button>
        </form>
      </dialog>

      {/* Native <dialog> Token Entry */}
      <dialog ref={tokenDialogRef} aria-labelledby="tok-dlg-title">
        <h2 id="tok-dlg-title" class="text-base font-semibold">写入 Tesla OAuth Token</h2>
        <form onSubmit={submitTokens} class="mt-3 space-y-3 text-xs">
          <label class="block text-slate-400">
            Access Token
            <textarea required rows={3} value={accessToken} onInput={(e) => setAccessToken(e.currentTarget.value)} class="mt-1 w-full rounded bg-slate-900 border border-slate-700 p-2 text-slate-100" />
          </label>
          <label class="block text-slate-400">
            Refresh Token
            <textarea required rows={3} value={refreshToken} onInput={(e) => setRefreshToken(e.currentTarget.value)} class="mt-1 w-full rounded bg-slate-900 border border-slate-700 p-2 text-slate-100" />
          </label>
          <div class="flex justify-end gap-2">
            <button type="button" onClick={() => tokenDialogRef.current?.close()} class="rounded bg-slate-800 px-3 py-1.5 text-slate-200 cursor-pointer">取消</button>
            <button type="submit" class="rounded bg-sky-500 px-3 py-1.5 text-slate-950 font-semibold cursor-pointer">加密保存</button>
          </div>
        </form>
      </dialog>
    </div>
  );
}
