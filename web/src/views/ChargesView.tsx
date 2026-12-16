import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import uPlot from 'uplot';
import {
  api,
  ChargeListRow,
  ChargesSummary,
  ColumnarChargeTelemetry,
  dataApi,
  GlobalSettings,
} from '../lib/api';
import { UPlotChart } from '../components/UPlotChart';

interface Props {
  carId: number;
  settings: GlobalSettings;
}

export function ChargesView({ carId }: Props) {
  const [items, setItems] = useState<ChargeListRow[]>([]);
  const [summary, setSummary] = useState<ChargesSummary | null>(null);
  const [selected, setSelected] = useState<ChargeListRow | null>(null);
  const [curve, setCurve] = useState<ColumnarChargeTelemetry | null>(null);
  const [costMode, setCostMode] = useState<'total' | 'unit'>('total');
  const [costInput, setCostInput] = useState('');
  const [saving, setSaving] = useState(false);
  const [manageMode, setManageMode] = useState(false);
  const [checkedIds, setCheckedIds] = useState<number[]>([]);
  const [batchMsg, setBatchMsg] = useState<string | null>(null);
  const [confirmOp, setConfirmOp] = useState<'merge' | 'delete' | null>(null);
  const dlgRef = useRef<HTMLDialogElement>(null);

  async function load() {
    const res = await api.charges(carId);
    setItems(res.items);
    setSummary(res.summary);
    if (res.items.length > 0 && !selected) {
      selectCharge(res.items[0]);
    }
  }

  function selectCharge(c: ChargeListRow) {
    setSelected(c);
    setCostInput(c.cost != null ? String(c.cost) : '');
    setCostMode('total');
    api.chargeCurve(c.id).then(setCurve).catch(() => setCurve(null));
  }

  useEffect(() => {
    setSelected(null);
    setCurve(null);
    setCheckedIds([]);
    setBatchMsg(null);
    load();
  }, [carId]);

  function toggleChecked(id: number) {
    setCheckedIds((prev) => (prev.includes(id) ? prev.filter((x) => x !== id) : [...prev, id]));
  }

  async function runBatchOp() {
    if (!confirmOp) return;
    dlgRef.current?.close();
    const ids = [...checkedIds];
    setConfirmOp(null);
    try {
      if (confirmOp === 'merge') {
        const res = await dataApi.mergeCharges(ids);
        setBatchMsg(`已合并 ${res.merged_count} 次充电 → #${res.kept_charge_id}`);
      } else {
        const res = await dataApi.deleteCharges(ids);
        setBatchMsg(`已删除 ${res.deleted} 条充电记录`);
      }
      setCheckedIds([]);
      setSelected(null);
      await load();
    } catch (e) {
      setBatchMsg(`操作失败: ${(e as Error).message}`);
    }
  }

  async function saveCost(e: Event) {
    e.preventDefault();
    if (!selected) return;
    const num = Number(costInput);
    if (Number.isNaN(num) || num < 0) return;
    setSaving(true);
    try {
      const payload = costMode === 'total' ? { cost: num } : { cost_per_kwh: num };
      const res = await api.patchChargeCost(selected.id, payload);
      setItems((prev) => prev.map((it) => (it.id === selected.id ? { ...it, cost: res.cost } : it)));
      setSelected({ ...selected, cost: res.cost });
      const fresh = await api.charges(carId);
      setSummary(fresh.summary);
    } finally {
      setSaving(false);
    }
  }

  const curveData = useMemo<uPlot.AlignedData>(() => {
    if (!curve) return [[], [], [], [], []];
    return [
      curve.ts.map((ms) => ms / 1000),
      curve.power,
      curve.voltage,
      curve.current,
      curve.soc,
    ];
  }, [curve]);

  const curveOpts = useMemo<Omit<uPlot.Options, 'width' | 'height'>>(
    () => ({
      scales: {
        x: { time: true },
        p: { auto: true },
        v: { auto: true },
        a: { auto: true },
        soc: { range: [0, 100] },
      },
      axes: [
        { stroke: '#94a3b8', grid: { stroke: '#1e293b' } },
        { scale: 'p', stroke: '#f59e0b', label: 'kW', grid: { stroke: '#1e293b' } },
        { scale: 'v', side: 1, stroke: '#38bdf8', label: 'V', grid: { show: false } },
        { scale: 'a', show: false },
        { scale: 'soc', show: false },
      ],
      series: [
        {},
        { label: '功率(kW)', scale: 'p', stroke: '#f59e0b', width: 2 },
        { label: '电压(V)', scale: 'v', stroke: '#38bdf8', width: 1.5 },
        { label: '电流(A)', scale: 'a', stroke: '#c084fc', width: 1.2 },
        { label: 'SOC(%)', scale: 'soc', stroke: '#34d399', width: 1.5 },
      ],
    }),
    []
  );

  return (
    <div class="space-y-4">
      {summary && (
        <div class="grid grid-cols-2 md:grid-cols-4 gap-3">
          {[
            ['累计充入', `${summary.total_added_kwh.toFixed(1)} kWh`, `总花费 ¥${summary.total_cost.toFixed(2)}`],
            ['家充/围栏', `${summary.home_kwh.toFixed(1)} kWh`, 'AC 围栏'],
            ['Tesla 超充', `${summary.supercharger_kwh.toFixed(1)} kWh`, 'Supercharger'],
            ['第三方直流/交流', `${(summary.dc_other_kwh + summary.ac_other_kwh).toFixed(1)} kWh`, '外部桩'],
          ].map(([t, v, sub]) => (
            <div key={t} class="rounded-xl border border-slate-800 bg-[#111622] p-3">
              <div class="text-xs text-slate-400">{t}</div>
              <div class="text-xl font-bold tabular-nums text-white mt-1">{v}</div>
              <div class="text-xs text-slate-500 mt-0.5">{sub}</div>
            </div>
          ))}
        </div>
      )}

      {/* Monthly Mini Bars */}
      {summary && summary.monthly.length > 0 && (
        <div class="rounded-xl border border-slate-800 bg-[#111622] p-4">
          <h3 class="text-sm font-medium text-slate-300 mb-3">月度充电量与电费</h3>
          <div class="flex items-end gap-2 h-28 overflow-x-auto pb-1">
            {(() => {
              const maxE = Math.max(...summary.monthly.map((m) => m.energy_kwh), 1);
              return summary.monthly.map((m) => (
                <div key={m.month} class="flex-1 min-w-[44px] flex flex-col items-center gap-1">
                  <div class="text-[10px] text-slate-400 tabular-nums">{m.energy_kwh.toFixed(0)}</div>
                  <div
                    class="w-full max-w-[28px] rounded-t bg-amber-400/80"
                    style={{ height: `${Math.max(4, (m.energy_kwh / maxE) * 64)}px` }}
                    title={`${m.month}: ${m.energy_kwh.toFixed(1)} kWh / ¥${m.cost.toFixed(2)}`}
                  />
                  <div class="text-[10px] text-slate-500">{m.month.slice(2)}</div>
                </div>
              ));
            })()}
          </div>
        </div>
      )}

      {/* Selected Charge Detail + Inline Cost Editor */}
      {selected && (
        <div class="rounded-xl border border-slate-800 bg-[#111622] p-4 space-y-3">
          <div class="flex flex-wrap justify-between items-center gap-3">
            <div>
              <div class="text-xs text-slate-400">{selected.location || '未知充电点'} · {selected.charger_type}</div>
              <div class="text-sm font-semibold text-white mt-0.5">
                {selected.start_date.slice(0, 16).replace('T', ' ')} · {selected.start_battery_level ?? '—'}% → {selected.end_battery_level ?? '—'}%
                （+{selected.charge_energy_added ?? 0} kWh）
              </div>
            </div>
            <form onSubmit={saveCost} class="flex flex-wrap items-center gap-2 text-xs">
              <select
                value={costMode}
                onChange={(e) => setCostMode(e.currentTarget.value as 'total' | 'unit')}
                class="rounded bg-slate-900 border border-slate-700 px-2 py-1.5 text-slate-200"
              >
                <option value="total">总费用</option>
                <option value="unit">每度电单价</option>
              </select>
              <input
                type="number"
                step="0.0001"
                min="0"
                value={costInput}
                onInput={(e) => setCostInput(e.currentTarget.value)}
                placeholder={costMode === 'total' ? '输入总费用' : '输入元/kWh'}
                class="w-28 rounded bg-slate-900 border border-slate-700 px-2 py-1.5 text-slate-100 tabular-nums"
              />
              <button
                type="submit"
                disabled={saving}
                class="rounded bg-amber-500 hover:bg-amber-400 text-slate-950 font-medium px-3 py-1.5 cursor-pointer"
              >
                {saving ? '保存…' : '保存电费'}
              </button>
            </form>
          </div>
          {curve && curve.ts.length > 0 && <UPlotChart options={curveOpts} data={curveData} height={220} />}
        </div>
      )}

      {/* Charges Batch Toolbar */}
      <div class="flex flex-wrap items-center justify-between gap-2 text-xs">
        <div class="flex items-center gap-2">
          <button
            type="button"
            onClick={() => {
              setManageMode((v) => !v);
              setCheckedIds([]);
            }}
            class={`rounded-lg border px-3 py-1.5 cursor-pointer ${
              manageMode
                ? 'border-amber-500/50 bg-amber-500/15 text-amber-300'
                : 'border-slate-700 bg-slate-900 text-slate-300'
            }`}
          >
            {manageMode ? '退出批量管理' : '批量管理 / 合并充电'}
          </button>
          {batchMsg && <span class="text-amber-300">{batchMsg}</span>}
        </div>
        {manageMode && (
          <div class="flex items-center gap-2">
            <span class="text-slate-400">已选 {checkedIds.length} 条</span>
            <button
              type="button"
              disabled={checkedIds.length < 2}
              onClick={() => {
                setConfirmOp('merge');
                dlgRef.current?.showModal();
              }}
              class="rounded bg-amber-500 disabled:bg-slate-700 disabled:text-slate-400 text-slate-950 font-medium px-2.5 py-1 cursor-pointer"
            >
              合并所选充电
            </button>
            <button
              type="button"
              disabled={checkedIds.length === 0}
              onClick={() => {
                setConfirmOp('delete');
                dlgRef.current?.showModal();
              }}
              class="rounded bg-rose-500 disabled:bg-slate-700 disabled:text-slate-400 text-white px-2.5 py-1 cursor-pointer"
            >
              删除所选
            </button>
          </div>
        )}
      </div>

      {/* Charges Table */}
      <div class="table-wrap rounded-xl border border-slate-800 bg-[#111622]" tabindex={0} role="region" aria-label="充电记录">
        <table class="tm-resp-table w-full text-left text-xs">
          <thead class="bg-slate-900/90 text-slate-400">
            <tr>
              {manageMode && <th class="p-3 w-8">选</th>}
              <th class="p-3">开始时间</th>
              <th class="p-3">地点</th>
              <th class="p-3">类型</th>
              <th class="p-3">充入 / 耗电 (kWh)</th>
              <th class="p-3">SOC</th>
              <th class="p-3">时长</th>
              <th class="p-3">费用</th>
            </tr>
          </thead>
          <tbody class="divide-y divide-slate-800/70">
            {items.map((c) => (
              <tr
                key={c.id}
                onClick={() => (manageMode ? toggleChecked(c.id) : selectCharge(c))}
                class={`cursor-pointer hover:bg-slate-800/40 ${selected?.id === c.id ? 'bg-amber-500/10' : ''}`}
              >
                {manageMode && (
                  <td class="p-3" onClick={(e) => e.stopPropagation()}>
                    <input
                      type="checkbox"
                      checked={checkedIds.includes(c.id)}
                      onChange={() => toggleChecked(c.id)}
                    />
                  </td>
                )}
                <td data-label="时间" class="p-3 whitespace-nowrap tabular-nums">{c.start_date.slice(0, 16).replace('T', ' ')}</td>
                <td data-label="地点" class="p-3">{c.location || '—'}</td>
                <td data-label="类型" class="p-3">{c.charger_type}</td>
                <td data-label="电量" class="p-3 tabular-nums">{c.charge_energy_added ?? '—'} / {c.charge_energy_used ?? '—'}</td>
                <td data-label="SOC" class="p-3 tabular-nums">{c.start_battery_level ?? '—'}% → {c.end_battery_level ?? '—'}%</td>
                <td data-label="时长" class="p-3 tabular-nums">{c.duration_min ?? 0} min</td>
                <td data-label="费用" class="p-3 tabular-nums">{c.cost != null ? Number(c.cost).toFixed(2) : '—'}</td>
              </tr>
            ))}
            {items.length === 0 && (
              <tr><td colSpan={manageMode ? 8 : 7} class="p-6 text-center text-slate-400">暂无充电记录</td></tr>
            )}
          </tbody>
        </table>
      </div>

      <dialog ref={dlgRef} class="rounded-xl border border-slate-700 bg-[#111622] text-slate-100 p-5 max-w-md w-[90vw] backdrop:bg-black/70 m-auto">
        <div class="space-y-3">
          <h3 class="text-sm font-semibold text-white">
            {confirmOp === 'merge' ? '合并所选充电记录' : '删除所选充电记录'}
          </h3>
          <p class="text-xs text-slate-300">
            {confirmOp === 'merge'
              ? `确认将选中的 ${checkedIds.length} 次充电拼接合并，自动连续累加电量与总费用并重算能效？`
              : `确认永久删除选中的 ${checkedIds.length} 次充电记录及其充电采样曲线？`}
          </p>
          <div class="flex justify-end gap-2 text-xs pt-1">
            <button type="button" onClick={() => dlgRef.current?.close()} class="rounded border border-slate-700 px-3 py-1.5 text-slate-300 cursor-pointer">
              取消
            </button>
            <button type="button" onClick={runBatchOp} class="rounded bg-amber-500 text-slate-950 font-medium px-3 py-1.5 cursor-pointer">
              确认
            </button>
          </div>
        </div>
      </dialog>
    </div>
  );
}
