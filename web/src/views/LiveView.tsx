import { useEffect, useState } from 'preact/hooks';
import {
  api,
  DayTimeline,
  fetchMonthlyReport,
  fetchTimeline,
  fmtLen,
  fmtPress,
  fmtTemp,
  GlobalSettings,
  localTzOffsetMins,
  MonthlyReport,
  VehicleSummary,
} from '../lib/api';

interface Props {
  carId: number;
  summary: VehicleSummary | null;
  settings: GlobalSettings;
  onRefresh: () => void;
}

const STATE_BADGE: Record<string, string> = {
  online: 'bg-sky-500/15 text-sky-300 border-sky-500/30',
  driving: 'bg-emerald-500/15 text-emerald-300 border-emerald-500/30',
  charging: 'bg-amber-500/15 text-amber-300 border-amber-500/30',
  asleep: 'bg-slate-700/40 text-slate-300 border-slate-600/40',
  offline: 'bg-rose-500/15 text-rose-300 border-rose-500/30',
  suspended: 'bg-indigo-500/15 text-indigo-300 border-indigo-500/30',
  updating: 'bg-purple-500/15 text-purple-300 border-purple-500/30',
};

const TIMELINE_META: Record<string, { label: string; bar: string; dot: string }> = {
  driving: { label: '行驶', bar: 'bg-emerald-500 hover:bg-emerald-400', dot: 'bg-emerald-400' },
  charging: { label: '充电', bar: 'bg-amber-400 hover:bg-amber-300', dot: 'bg-amber-400' },
  online: { label: '在线', bar: 'bg-sky-500 hover:bg-sky-400', dot: 'bg-sky-400' },
  asleep: { label: '休眠', bar: 'bg-slate-600 hover:bg-slate-500', dot: 'bg-slate-500' },
  offline: { label: '离线', bar: 'bg-rose-500/80 hover:bg-rose-400', dot: 'bg-rose-400' },
};

function localDateStr(d = new Date()): string {
  const y = d.getFullYear();
  const m = String(d.getMonth() + 1).padStart(2, '0');
  const day = String(d.getDate()).padStart(2, '0');
  return `${y}-${m}-${day}`;
}

function shiftDateStr(dateStr: string, deltaDays: number): string {
  const [y, m, d] = dateStr.split('-').map(Number);
  const dt = new Date(y, (m || 1) - 1, d || 1);
  dt.setDate(dt.getDate() + deltaDays);
  return localDateStr(dt);
}

function fmtMins(mins: number): string {
  const m = Math.max(0, Math.round(mins));
  const h = Math.floor(m / 60);
  const rem = m % 60;
  return h > 0 ? `${h}h ${rem}m` : `${rem}m`;
}

function fmtClock(minOfDay: number): string {
  const clamped = Math.max(0, Math.min(1440, Math.round(minOfDay)));
  const h = String(Math.floor(clamped / 60)).padStart(2, '0');
  const m = String(clamped % 60).padStart(2, '0');
  return `${h}:${m}`;
}

export function LiveView({ carId, summary, settings, onRefresh }: Props) {
  const [busy, setBusy] = useState(false);
  const [msg, setMsg] = useState<string | null>(null);

  const today = localDateStr();
  const currentMonth = today.slice(0, 7);
  const [tlDate, setTlDate] = useState(today);
  const [timeline, setTimeline] = useState<DayTimeline | null>(null);
  const [tlLoading, setTlLoading] = useState(false);
  const [selectedSegIdx, setSelectedSegIdx] = useState<number | null>(null);
  const [monthReport, setMonthReport] = useState<MonthlyReport | null>(null);

  useEffect(() => {
    let active = true;
    setTlLoading(true);
    setSelectedSegIdx(null);
    fetchTimeline(carId, tlDate, localTzOffsetMins())
      .then((res) => {
        if (active) setTimeline(res);
      })
      .catch(() => {
        if (active) setTimeline(null);
      })
      .finally(() => {
        if (active) setTlLoading(false);
      });
    return () => {
      active = false;
    };
  }, [carId, tlDate]);

  useEffect(() => {
    let active = true;
    fetchMonthlyReport(carId, currentMonth, localTzOffsetMins())
      .then((res) => {
        if (active) setMonthReport(res);
      })
      .catch(() => {
        if (active) setMonthReport(null);
      });
    return () => {
      active = false;
    };
  }, [carId, currentMonth]);

  async function toggleSleep() {
    setBusy(true);
    setMsg(null);
    try {
      if (summary?.state === 'suspended' || summary?.state === 'asleep' || summary?.state === 'offline') {
        await api.resumeCar(carId);
        setMsg('已唤醒轮询恢复记录');
      } else {
        await api.sleepCar(carId);
        setMsg('已触发尝试休眠（Suspended）');
      }
      onRefresh();
    } catch (e) {
      setMsg(e instanceof Error ? e.message : '操作失败');
    } finally {
      setBusy(false);
    }
  }

  const isMi = settings.unit_of_length === 'mi';
  const ov = monthReport?.overview;
  const effDisplay = ov
    ? Math.round(isMi ? ov.efficiency_wh_km * 1.60934 : ov.efficiency_wh_km)
    : null;
  const costPer100Display = ov
    ? (isMi ? ov.cost_per_100km * 1.60934 : ov.cost_per_100km)
    : null;

  const selectedSeg =
    timeline && selectedSegIdx != null ? timeline.segments[selectedSegIdx] ?? null : null;

  const renderLiveCards = () => {
    if (!summary) {
      return (
        <div class="rounded-xl border border-slate-800 bg-[#111622] p-6 text-slate-400 text-sm">
          等待车辆实时遥测数据… 请确认已在“围栏设置”中配置 Tesla Token。
        </div>
      );
    }

    const rangeKm =
      settings.preferred_range === 'ideal'
        ? summary.ideal_battery_range_km
        : summary.rated_battery_range_km;
    const soc = summary.battery_level ?? 0;
    const speed = summary.speed ?? 0;
    const power = summary.power ?? 0;
    const speedDisplay = isMi ? Math.round(speed / 1.60934) : speed;

    const badges: [string, boolean | null | undefined, string?][] = [
      ['锁车', summary.locked, summary.locked ? '已上锁' : '未上锁'],
      ['哨兵', summary.sentry_mode],
      ['空调', summary.is_climate_on],
      ['预热/冷', summary.is_preconditioning],
      ['人员在车', summary.is_user_present],
      ['车门开启', summary.doors_open],
      ['车窗开启', summary.windows_open],
      ['后备箱', summary.trunk_open],
      ['前备箱', summary.frunk_open],
      ['充电口', summary.charge_port_door_open],
      ['维修模式', summary.service_mode],
      ['OTA 可用', summary.update_available],
    ];

    const isSuspendedOrSleep =
      summary.state === 'suspended' || summary.state === 'asleep' || summary.state === 'offline';

    return (
      <>
        {/* Top Status Hero */}
        <div class="grid gap-4 md:grid-cols-3">
          <div class="rounded-xl border border-slate-800 bg-[#111622] p-4 flex flex-col justify-between">
            <div class="flex items-center justify-between gap-2">
              <div>
                <div class="text-xs text-slate-400">{summary.model ? `Model ${summary.model}` : 'Tesla'} · {summary.vin}</div>
                <h2 class="text-lg font-semibold text-white">{summary.display_name || '未命名车辆'}</h2>
              </div>
              <span class={`px-2.5 py-1 text-xs font-medium rounded-full border ${STATE_BADGE[summary.state] || STATE_BADGE.offline}`}>
                {summary.state.toUpperCase()}
              </span>
            </div>
            <div class="mt-4 flex items-center justify-between text-sm">
              <span class="text-slate-400">地理围栏</span>
              <span class="font-medium text-sky-300">{summary.geofence || '未知位置'}</span>
            </div>
            <div class="mt-2 flex items-center justify-between text-xs text-slate-400">
              <span>固件 {summary.version || '—'}</span>
              <span>总里程 {fmtLen(summary.odometer, settings.unit_of_length, 0)}</span>
            </div>
            <div class="mt-4 flex items-center gap-2">
              <button
                type="button"
                disabled={busy}
                onClick={toggleSleep}
                class="w-full rounded-lg bg-slate-800 hover:bg-slate-700 disabled:opacity-50 border border-slate-700 px-3 py-2 text-xs font-medium text-slate-100 transition-colors cursor-pointer"
              >
                {busy ? '处理中…' : isSuspendedOrSleep ? '恢复记录 / 唤醒轮询' : '尝试休眠 (Suspend)'}
              </button>
            </div>
            {msg && <p class="mt-2 text-xs text-sky-400">{msg}</p>}
          </div>

          {/* Speed & Power Gauge */}
          <div class="rounded-xl border border-slate-800 bg-[#111622] p-4 flex flex-col justify-between">
            <div class="flex justify-between items-baseline">
              <div>
                <div class="text-xs text-slate-400">实时车速</div>
                <div class="text-4xl font-bold tabular-nums text-white mt-1">
                  {speedDisplay} <span class="text-sm font-normal text-slate-400">{settings.unit_of_length}/h</span>
                </div>
              </div>
              <div class="text-right">
                <div class="text-xs text-slate-400">实时功率</div>
                <div class={`text-2xl font-bold tabular-nums mt-1 ${power < 0 ? 'text-emerald-400' : power > 0 ? 'text-amber-300' : 'text-slate-300'}`}>
                  {power} <span class="text-sm font-normal text-slate-400">kW</span>
                </div>
              </div>
            </div>
            <div class="mt-4">
              <div class="flex justify-between text-xs text-slate-400 mb-1">
                <span>档位: {summary.shift_state || 'P'}</span>
                <span>海拔: {summary.elevation != null ? `${summary.elevation} m` : '—'}</span>
              </div>
              <div class="h-2 rounded-full bg-slate-800 overflow-hidden">
                <div
                  class={`h-full transition-all ${power < 0 ? 'bg-emerald-400' : 'bg-sky-400'}`}
                  style={{ width: `${Math.min(100, Math.abs(power) / 2.5)}%` }}
                />
              </div>
            </div>
            <div class="mt-3 grid grid-cols-2 gap-2 text-xs">
              <div class="rounded-lg bg-slate-900/70 px-3 py-2 flex justify-between">
                <span class="text-slate-400">车外温度</span>
                <span class="tabular-nums text-slate-100">{fmtTemp(summary.outside_temp, settings.unit_of_temperature)}</span>
              </div>
              <div class="rounded-lg bg-slate-900/70 px-3 py-2 flex justify-between">
                <span class="text-slate-400">车内温度</span>
                <span class="tabular-nums text-slate-100">{fmtTemp(summary.inside_temp, settings.unit_of_temperature)}</span>
              </div>
            </div>
          </div>

          {/* Battery & Charging */}
          <div class="rounded-xl border border-slate-800 bg-[#111622] p-4 flex flex-col justify-between">
            <div class="flex items-baseline justify-between">
              <div>
                <div class="text-xs text-slate-400">电池电量 (SOC)</div>
                <div class="text-4xl font-bold tabular-nums text-emerald-400 mt-1">
                  {summary.battery_level ?? '—'}%
                </div>
              </div>
              <div class="text-right">
                <div class="text-xs text-slate-400">{settings.preferred_range === 'ideal' ? '表显理想续航' : '额定续航'}</div>
                <div class="text-xl font-semibold tabular-nums text-white mt-1">
                  {fmtLen(rangeKm, settings.unit_of_length, 0)}
                </div>
              </div>
            </div>
            <div class="mt-3">
              <div class="h-3 rounded-full bg-slate-800 overflow-hidden">
                <div
                  class={`h-full transition-all ${soc < 20 ? 'bg-rose-500' : 'bg-emerald-500'}`}
                  style={{ width: `${Math.min(100, Math.max(0, soc))}%` }}
                />
              </div>
              <div class="mt-1.5 flex justify-between text-xs text-slate-400">
                <span>可用 SOC: {summary.usable_battery_level ?? '—'}%</span>
                <span>上限: {summary.charge_limit_soc ?? '—'}%</span>
              </div>
            </div>
            <div class="mt-3 rounded-lg bg-slate-900/70 px-3 py-2 text-xs flex justify-between">
              <span class="text-slate-400">充电状态</span>
              <span class="text-amber-300">
                {summary.charging_state || 'Disconnected'}
                {summary.charger_power ? ` · ${summary.charger_power} kW (+${summary.charge_energy_added?.toFixed(1) ?? 0} kWh)` : ''}
              </span>
            </div>
          </div>
        </div>

        {/* TPMS + Vehicle Badges */}
        <div class="grid gap-4 md:grid-cols-2">
          <div class="rounded-xl border border-slate-800 bg-[#111622] p-4">
            <h3 class="text-sm font-medium text-slate-300 mb-3">四轮胎压监测 (TPMS)</h3>
            <div class="grid grid-cols-2 gap-3 text-sm">
              {[
                ['左前 FL', summary.tpms_pressure_fl],
                ['右前 FR', summary.tpms_pressure_fr],
                ['左后 RL', summary.tpms_pressure_rl],
                ['右后 RR', summary.tpms_pressure_rr],
              ].map(([label, val]) => (
                <div key={label} class="rounded-lg border border-slate-800 bg-slate-900/60 p-3 flex justify-between items-center">
                  <span class="text-xs text-slate-400">{label}</span>
                  <span class="font-semibold tabular-nums text-slate-100">
                    {fmtPress(val as number | null, settings.unit_of_pressure)}
                  </span>
                </div>
              ))}
            </div>
          </div>

          <div class="rounded-xl border border-slate-800 bg-[#111622] p-4">
            <h3 class="text-sm font-medium text-slate-300 mb-3">车辆状态徽章</h3>
            <div class="flex flex-wrap gap-2">
              {badges.map(([label, val, custom]) => {
                const active = label === '锁车' ? val === false : val === true;
                return (
                  <span
                    key={label}
                    class={`px-2.5 py-1 rounded-md text-xs border ${
                      active
                        ? 'bg-amber-500/15 text-amber-300 border-amber-500/30'
                        : 'bg-slate-900/80 text-slate-400 border-slate-800'
                    }`}
                  >
                    {custom || label}: {val == null ? '—' : val ? '开' : '关'}
                  </span>
                );
              })}
            </div>
          </div>
        </div>
      </>
    );
  };

  return (
    <div class="space-y-4">
      {renderLiveCards()}

      {/* Compact This Month Snapshot */}
      <section class="@container rounded-xl border border-slate-800 bg-[#111622] p-3.5" aria-label="本月快照">
        <div class="flex flex-wrap items-center justify-between gap-2 mb-2.5">
          <div class="flex items-center gap-2">
            <span class="text-xs font-semibold text-slate-200">本月快照 ({currentMonth})</span>
            {ov && (
              <span class="text-[11px] text-slate-400">
                {ov.drive_count} 次行程 · {ov.charge_count} 次充电
              </span>
            )}
          </div>
          {!ov && <span class="text-[11px] text-slate-500">暂无本月统计数据</span>}
        </div>
        <div class="grid grid-cols-2 @sm:grid-cols-3 @lg:grid-cols-5 gap-2.5 text-xs">
          <div class="rounded-lg bg-slate-900/70 border border-slate-800/80 px-3 py-2">
            <div class="text-slate-400">本月里程</div>
            <div class="text-sm font-semibold tabular-nums text-white mt-0.5">
              {ov ? fmtLen(ov.distance_km, settings.unit_of_length, 1) : '—'}
            </div>
          </div>
          <div class="rounded-lg bg-slate-900/70 border border-slate-800/80 px-3 py-2">
            <div class="text-slate-400">行驶耗电 / 充入</div>
            <div class="text-sm font-semibold tabular-nums text-emerald-400 mt-0.5">
              {ov ? `${ov.energy_used_kwh.toFixed(1)} / ${ov.energy_added_kwh.toFixed(1)} kWh` : '—'}
            </div>
          </div>
          <div class="rounded-lg bg-slate-900/70 border border-slate-800/80 px-3 py-2">
            <div class="text-slate-400">平均能耗</div>
            <div class="text-sm font-semibold tabular-nums text-sky-300 mt-0.5">
              {effDisplay != null ? `${effDisplay} Wh/${settings.unit_of_length}` : '—'}
            </div>
          </div>
          <div class="rounded-lg bg-slate-900/70 border border-slate-800/80 px-3 py-2">
            <div class="text-slate-400">本月电费</div>
            <div class="text-sm font-semibold tabular-nums text-amber-300 mt-0.5">
              {ov ? `¥${ov.total_cost.toFixed(2)}` : '—'}
            </div>
          </div>
          <div class="rounded-lg bg-slate-900/70 border border-slate-800/80 px-3 py-2">
            <div class="text-slate-400">每百{isMi ? '英里' : '公里'}电费</div>
            <div class="text-sm font-semibold tabular-nums text-slate-100 mt-0.5">
              {costPer100Display != null ? `¥${costPer100Display.toFixed(2)}` : '—'}
            </div>
          </div>
        </div>
      </section>

      {/* 24h Day Timeline Card */}
      <section class="@container rounded-xl border border-slate-800 bg-[#111622] p-4 space-y-3" aria-label="24小时状态时间轴">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="flex items-center gap-2.5">
            <h3 class="text-sm font-semibold text-slate-200">24h 状态时间轴</h3>
            <span class="px-2 py-0.5 rounded-full text-[11px] font-medium bg-indigo-500/15 text-indigo-300 border border-indigo-500/30 tabular-nums">
              Wake-ups: {timeline ? timeline.wakeup_count : '—'}
            </span>
          </div>
          <div class="flex items-center gap-1.5 text-xs">
            <button
              type="button"
              onClick={() => setTlDate((d) => shiftDateStr(d, -1))}
              class="rounded-md bg-slate-900 hover:bg-slate-800 border border-slate-700 px-2.5 py-1 text-slate-200 cursor-pointer"
            >
              ‹ Prev
            </button>
            <button
              type="button"
              onClick={() => setTlDate(today)}
              class={`rounded-md border px-2.5 py-1 cursor-pointer ${
                tlDate === today
                  ? 'bg-sky-500/20 text-sky-300 border-sky-500/40'
                  : 'bg-slate-900 hover:bg-slate-800 border-slate-700 text-slate-200'
              }`}
            >
              Today
            </button>
            <input
              type="date"
              aria-label="选择时间轴日期"
              max={today}
              value={tlDate}
              onInput={(e) => {
                if (e.currentTarget.value) setTlDate(e.currentTarget.value);
              }}
              class="rounded-md bg-slate-900 border border-slate-700 px-2 py-1 text-slate-100 tabular-nums"
            />
            <button
              type="button"
              disabled={tlDate >= today}
              onClick={() => setTlDate((d) => shiftDateStr(d, 1))}
              class="rounded-md bg-slate-900 hover:bg-slate-800 disabled:opacity-40 border border-slate-700 px-2.5 py-1 text-slate-200 cursor-pointer disabled:cursor-not-allowed"
            >
              Next ›
            </button>
          </div>
        </div>

        {/* Segmented 24h bar */}
        <div class="space-y-1">
          <div class="relative h-7 w-full rounded-lg bg-slate-900/90 border border-slate-800 overflow-hidden flex">
            {tlLoading && (
              <div class="w-full h-full flex items-center justify-center text-[11px] text-slate-500">
                加载时间轴…
              </div>
            )}
            {!tlLoading && timeline && timeline.segments.length > 0 && timeline.segments.map((seg, idx) => {
              const leftPct = Math.max(0, Math.min(100, (seg.start_min / 1440) * 100));
              const widthPct = Math.max(0.35, Math.min(100 - leftPct, ((seg.end_min - seg.start_min) / 1440) * 100));
              const meta = TIMELINE_META[seg.kind] || TIMELINE_META.offline;
              const isSelected = selectedSegIdx === idx;
              return (
                <button
                  key={`${seg.kind}-${seg.start_min}-${idx}`}
                  type="button"
                  title={`${meta.label} ${fmtClock(seg.start_min)}-${fmtClock(seg.end_min)} (${fmtMins(seg.duration_min)})${seg.detail ? ` · ${seg.detail}` : ''}`}
                  onClick={() => setSelectedSegIdx(isSelected ? null : idx)}
                  onMouseEnter={() => setSelectedSegIdx(idx)}
                  style={{ left: `${leftPct}%`, width: `${widthPct}%` }}
                  class={`absolute top-0 bottom-0 transition-opacity cursor-pointer ${meta.bar} ${
                    isSelected ? 'ring-2 ring-white/90 z-10' : 'opacity-90'
                  }`}
                />
              );
            })}
            {!tlLoading && (!timeline || timeline.segments.length === 0) && (
              <div class="w-full h-full flex items-center justify-center text-[11px] text-slate-500">
                当天暂无状态片段记录
              </div>
            )}
          </div>
          <div class="flex justify-between text-[10px] text-slate-500 tabular-nums px-0.5">
            <span>00:00</span>
            <span>06:00</span>
            <span>12:00</span>
            <span>18:00</span>
            <span>24:00</span>
          </div>
        </div>

        {/* Interactive selected-segment tooltip / summary */}
        {selectedSeg && (
          <div class="rounded-lg border border-slate-700/80 bg-slate-900/90 px-3 py-2 text-xs flex flex-wrap items-center justify-between gap-2">
            <div class="flex items-center gap-2">
              <span class={`inline-block h-2.5 w-2.5 rounded-full ${(TIMELINE_META[selectedSeg.kind] || TIMELINE_META.offline).dot}`} />
              <span class="font-medium text-white">
                {(TIMELINE_META[selectedSeg.kind] || { label: selectedSeg.kind }).label}
              </span>
              <span class="text-slate-300 tabular-nums">
                {fmtClock(selectedSeg.start_min)} → {fmtClock(selectedSeg.end_min)} ({fmtMins(selectedSeg.duration_min)})
              </span>
            </div>
            <div class="text-slate-400">
              {selectedSeg.detail || '无附加详情'}
              {selectedSeg.ref_id != null ? ` · #${selectedSeg.ref_id}` : ''}
            </div>
          </div>
        )}

        {/* Per-state durations */}
        <div class="grid grid-cols-2 @sm:grid-cols-5 gap-2 text-xs">
          {(['driving', 'charging', 'online', 'asleep', 'offline'] as const).map((k) => {
            const meta = TIMELINE_META[k];
            const mins = timeline ? timeline.totals_min[k] : 0;
            return (
              <div key={k} class="rounded-lg bg-slate-900/60 border border-slate-800/80 px-2.5 py-1.5 flex items-center justify-between">
                <span class="flex items-center gap-1.5 text-slate-400">
                  <span class={`inline-block h-2 w-2 rounded-full ${meta.dot}`} />
                  {meta.label}
                </span>
                <span class="font-medium tabular-nums text-slate-200">
                  {timeline ? fmtMins(mins) : '—'}
                </span>
              </div>
            );
          })}
        </div>
      </section>
    </div>
  );
}
